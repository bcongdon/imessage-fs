use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, btree_map::Entry};
use std::path::Path;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use imessage_database::{
    error::table::TableError,
    message_types::variants::{Tapback, TapbackAction, Variant},
    tables::{
        attachment::{Attachment, MediaType},
        chat::Chat,
        chat_handle::ChatToHandle,
        handle::Handle,
        messages::Message,
        table::{Cacheable, Table, get_connection},
    },
    util::{dates::get_offset, dirs::default_db_path},
};

use crate::{
    config::{Config, ConversationSpec},
    export::slugify,
    model::{Conversation, ConversationKind, MessageText, Participant, Reaction, RenderedMessage},
    names::NameResolver,
};

pub struct Store {
    pub db_path: std::path::PathBuf,
}

impl Store {
    pub fn open(db_path: Option<&Path>) -> Result<Self> {
        let path = db_path
            .map(|p| p.to_path_buf())
            .unwrap_or_else(default_db_path);
        Ok(Self { db_path: path })
    }

    /// Collect all allowlisted conversations from the database.
    /// Returns (conversations, guid_text_map) where the map is used for reply snippets.
    pub fn collect(
        &self,
        config: &Config,
        names: &NameResolver,
        since: Option<NaiveDate>,
    ) -> Result<(Vec<Conversation>, HashMap<String, String>)> {
        let db = get_connection(&self.db_path)
            .with_context(|| format!("cannot open {}", self.db_path.display()))?;
        let offset = get_offset();

        // Build caches
        let handle_map: HashMap<i32, String> =
            Handle::cache(&db).context("failed to cache handles")?;
        let chat_handle_map: HashMap<i32, BTreeSet<i32>> =
            ChatToHandle::cache(&db).context("failed to cache chat→handle")?;
        let chat_map: HashMap<i32, Chat> = Chat::cache(&db).context("failed to cache chats")?;
        let chat_styles = load_chat_styles(&db);

        // Determine which chats are allowlisted and build ConversationSpec index
        // chat_id -> (spec, participant handles, conversation name, kind, service)
        let mut allowed: HashMap<
            i32,
            (
                &ConversationSpec,
                Vec<String>,
                String,
                ConversationKind,
                String,
            ),
        > = HashMap::new();

        for (chat_id, chat) in &chat_map {
            let participant_handle_ids: Vec<i32> = chat_handle_map
                .get(chat_id)
                .map(|s| s.iter().copied().collect())
                .unwrap_or_default();

            let participant_handles: Vec<String> = participant_handle_ids
                .iter()
                .filter_map(|hid| handle_map.get(hid).cloned())
                .collect();

            let is_direct = is_direct_chat(
                *chat_id,
                &chat.chat_identifier,
                &participant_handles,
                &chat_styles,
            );
            let spec = config.match_chat(
                &chat.chat_identifier,
                chat.display_name(),
                &participant_handles,
                is_direct,
            );

            if let Some(spec) = spec {
                let kind = if is_direct {
                    ConversationKind::Direct
                } else {
                    ConversationKind::Group
                };
                let service = chat
                    .service_name
                    .clone()
                    .unwrap_or_else(|| "iMessage".to_string());
                let conv_name = spec.name.clone().unwrap_or_else(|| {
                    // For DMs, resolve the first non-"me" participant
                    participant_handles
                        .iter()
                        .find(|h| *h != "Me")
                        .map(|h| names.resolve(h))
                        .unwrap_or_else(|| chat.name().to_string())
                });
                allowed.insert(
                    *chat_id,
                    (spec, participant_handles, conv_name, kind, service),
                );
            }
        }

        if allowed.is_empty() {
            return Ok((Vec::new(), HashMap::new()));
        }

        // First pass: collect raw messages + tapbacks per chat
        struct RawMsg {
            guid: String,
            timestamp: chrono::DateTime<chrono::Local>,
            sender_handle: String,
            text: MessageText,
            reply_to_guid: Option<String>,
            image_attachment_count: u32,
            other_attachment_count: u32,
        }

        let mut chat_msgs: HashMap<i32, Vec<RawMsg>> = HashMap::new();
        // tapbacks: target_guid -> Vec<(reactor_handle, tapback_emoji, action)>
        let mut tapbacks: HashMap<String, Vec<(String, String, TapbackAction)>> = HashMap::new();
        // guid -> text snippet (for reply preview)
        let mut guid_text: HashMap<String, String> = HashMap::new();

        Message::stream(&db, |msg_result: Result<Message, TableError>| {
            let mut msg = msg_result.map_err(|e| anyhow::anyhow!("{e:?}"))?;

            let chat_id = match msg.chat_id {
                Some(id) => id,
                None => return Ok(()),
            };

            let Some((spec, _, _, _, _)) = allowed.get(&chat_id) else {
                return Ok(());
            };

            // Get timestamp
            let ts = match msg.date(offset) {
                Ok(t) => t,
                Err(_) => return Ok(()),
            };

            // Apply since filter: CLI `--since`, top-level config `since`, per-conversation `since`;
            // the latest of any set bounds wins.
            let since_date = [since, config.since, spec.since]
                .into_iter()
                .flatten()
                .max();
            if let Some(since_date) = since_date {
                if ts.date_naive() < since_date {
                    return Ok(());
                }
            }

            // Resolve sender
            let sender_handle = if msg.is_from_me {
                "me".to_string()
            } else {
                msg.handle_id
                    .and_then(|hid| handle_map.get(&hid).cloned())
                    .unwrap_or_else(|| "unknown".to_string())
            };

            // Handle tapbacks first (before parse_body, we only need the associated guid)
            match msg.variant() {
                Variant::Tapback(_, action, ref tapback) => {
                    if let Some(assoc_guid) = &msg.associated_message_guid {
                        let target_guid = clean_tapback_guid(assoc_guid);
                        let emoji = tapback_emoji(tapback);
                        match action {
                            TapbackAction::Added => {
                                tapbacks.entry(target_guid).or_default().push((
                                    sender_handle,
                                    emoji,
                                    TapbackAction::Added,
                                ));
                            }
                            TapbackAction::Removed => {
                                // Remove any existing tapback from same reactor
                                if let Some(v) = tapbacks.get_mut(&target_guid) {
                                    v.retain(|(reactor, _, _)| *reactor != sender_handle);
                                }
                            }
                        }
                    }
                    return Ok(());
                }
                _ => {}
            }

            // Parse body to get text
            let text = if msg.is_fully_unsent() {
                MessageText::Unsent
            } else {
                // Try parse_body; fall back to generate_text_legacy
                let _ = msg.parse_body(&db).map(|body| msg.apply_body(body));
                match &msg.text {
                    Some(t) if !t.is_empty() => {
                        let s = t.clone();
                        guid_text.insert(msg.guid.clone(), s.chars().take(200).collect());
                        MessageText::Text(s)
                    }
                    _ => {
                        // Could be an attachment-only message
                        if msg.num_attachments > 0 {
                            MessageText::Attachment
                        } else {
                            MessageText::Empty
                        }
                    }
                }
            };

            let (image_attachment_count, other_attachment_count) = attachment_counts(&db, &msg);

            let reply_to_guid = msg.thread_originator_guid.clone();

            chat_msgs.entry(chat_id).or_default().push(RawMsg {
                guid: msg.guid.clone(),
                timestamp: ts,
                sender_handle,
                text,
                reply_to_guid,
                image_attachment_count,
                other_attachment_count,
            });

            Ok(())
        })
        .map_err(|e: anyhow::Error| e)?;

        // Second pass: build Conversation structs
        let mut conversations = Vec::new();

        // Fixed chat order, so repeated exports of the same data are identical.
        let mut allowed: Vec<_> = allowed.into_iter().collect();
        allowed.sort_by_key(|(chat_id, _)| *chat_id);

        for (chat_id, (spec, participant_handles, conv_name, kind, service)) in &allowed {
            let mut msgs = chat_msgs.remove(chat_id).unwrap_or_default();
            msgs.sort_by_key(|m| m.timestamp);

            // Build participants list
            let me_name = config.me.clone().unwrap_or_else(|| "Me".to_string());

            let mut participants: Vec<Participant> = participant_handles
                .iter()
                .map(|h| {
                    // Check per-conversation member overrides first
                    let name = spec
                        .members
                        .get(h)
                        .cloned()
                        .unwrap_or_else(|| names.resolve(h));
                    Participant {
                        name,
                        handle: h.clone(),
                    }
                })
                .collect();

            // Add "me" participant
            participants.push(Participant {
                name: me_name.clone(),
                handle: "me".to_string(),
            });

            // Render messages
            let rendered: Vec<RenderedMessage> = msgs
                .into_iter()
                .map(|raw| {
                    let sender = if raw.sender_handle == "me" {
                        me_name.clone()
                    } else {
                        // Check per-conversation member overrides
                        spec.members
                            .get(&raw.sender_handle)
                            .cloned()
                            .unwrap_or_else(|| names.resolve(&raw.sender_handle))
                    };

                    let reactions: Vec<Reaction> = tapbacks
                        .get(&raw.guid)
                        .map(|v| {
                            v.iter()
                                .filter(|(_, _, action)| matches!(action, TapbackAction::Added))
                                .map(|(reactor_handle, emoji, _)| Reaction {
                                    reactor: if reactor_handle == "me" {
                                        me_name.clone()
                                    } else {
                                        spec.members
                                            .get(reactor_handle)
                                            .cloned()
                                            .unwrap_or_else(|| names.resolve(reactor_handle))
                                    },
                                    emoji: emoji.clone(),
                                })
                                .collect()
                        })
                        .unwrap_or_default();

                    // Resolve reply snippet from guid_text
                    let reply_to_guid = raw.reply_to_guid.clone();

                    RenderedMessage {
                        guid: raw.guid,
                        timestamp: raw.timestamp,
                        sender,
                        text: raw.text,
                        reply_to_guid,
                        reactions,
                        image_attachment_count: raw.image_attachment_count,
                        other_attachment_count: raw.other_attachment_count,
                    }
                })
                .collect();

            conversations.push(Conversation {
                name: conv_name.clone(),
                kind: *kind,
                service: service.clone(),
                participants,
                messages: rendered,
            });
        }

        Ok((merge_by_output_dir(conversations), guid_text))
    }
}

/// Combine conversations that export to the same directory. One allowlist entry can match
/// several chats (a phone-number and an email thread with the same person, or several
/// `chat_identifiers`), and the exporter writes one file per directory and month, so left
/// separate, each chat would overwrite the previous one's messages.
fn merge_by_output_dir(conversations: Vec<Conversation>) -> Vec<Conversation> {
    let mut merged: BTreeMap<String, Conversation> = BTreeMap::new();

    for conv in conversations {
        match merged.entry(slugify(&conv.name)) {
            Entry::Vacant(slot) => {
                slot.insert(conv);
            }
            Entry::Occupied(mut slot) => {
                let target = slot.get_mut();
                if conv.kind == ConversationKind::Group {
                    target.kind = ConversationKind::Group;
                }
                if !target.service.split(", ").any(|s| s == conv.service) {
                    target.service = format!("{}, {}", target.service, conv.service);
                }
                // "me" is last in each list; keep it last in the combined one.
                let me = target.participants.pop();
                for p in conv.participants {
                    if p.handle != "me" && !target.participants.iter().any(|t| t.handle == p.handle)
                    {
                        target.participants.push(p);
                    }
                }
                target.participants.extend(me);
                target.messages.extend(conv.messages);
            }
        }
    }

    let mut out: Vec<Conversation> = merged.into_values().collect();
    for conv in &mut out {
        // Messages can link one message to more than one chat.
        let mut seen = HashSet::new();
        conv.messages.retain(|m| seen.insert(m.guid.clone()));
        conv.messages.sort_by_key(|m| m.timestamp);
    }
    out
}

/// Load `chat.ROWID -> chat.style` from `chat.db` (45 = 1:1 DM, 43 = group).
/// Returns an empty map if the `style` column is absent (e.g. minimal test schemas).
pub(crate) fn load_chat_styles(db: &rusqlite::Connection) -> HashMap<i32, i32> {
    let mut styles = HashMap::new();
    let Ok(mut stmt) = db.prepare("SELECT ROWID, style FROM chat WHERE style IS NOT NULL") else {
        return styles;
    };
    let Ok(rows) = stmt.query_map([], |row| Ok((row.get::<_, i32>(0)?, row.get::<_, i32>(1)?)))
    else {
        return styles;
    };
    for row in rows.flatten() {
        styles.insert(row.0, row.1);
    }
    styles
}

/// True when a chat is a 1:1 DM. Uses Apple's `chat.style` (45 = DM, 43 = group) when available,
/// falling back to identifier prefix + single participant for synthetic DBs. Newer macOS/iOS
/// group chats use 32-char hex GUIDs rather than `chat…`, so prefix matching alone misclassifies
/// them as DMs and can overwrite a contact's real 1:1 export.
pub(crate) fn is_direct_chat(
    chat_id: i32,
    chat_identifier: &str,
    participant_handles: &[String],
    chat_styles: &HashMap<i32, i32>,
) -> bool {
    if let Some(&style) = chat_styles.get(&chat_id) {
        return style == 45;
    }
    !chat_identifier.starts_with("chat") && participant_handles.len() <= 1
}

/// Classify attachments by MIME (`image/*` vs everything else). Used only for export hints.
fn attachment_counts(db: &rusqlite::Connection, msg: &Message) -> (u32, u32) {
    if msg.num_attachments <= 0 {
        return (0, 0);
    }
    let Ok(list) = Attachment::from_message(db, msg) else {
        return (0, msg.num_attachments as u32);
    };
    let mut images = 0u32;
    let mut others = 0u32;
    for a in list {
        match a.mime_type() {
            MediaType::Image(_) => images += 1,
            _ => others += 1,
        }
    }
    if images == 0 && others == 0 {
        (0, msg.num_attachments as u32)
    } else {
        (images, others)
    }
}

fn clean_tapback_guid(raw: &str) -> String {
    // Strip "p:<int>/" prefix or "bp:" prefix
    if let Some(rest) = raw.strip_prefix("bp:") {
        return rest.to_string();
    }
    if let Some(rest) = raw.strip_prefix("p:") {
        // "p:0/GUID" -> "GUID"
        if let Some(slash) = rest.find('/') {
            return rest[slash + 1..].to_string();
        }
    }
    raw.to_string()
}

fn tapback_emoji(tapback: &Tapback<'_>) -> String {
    match tapback {
        Tapback::Loved => "❤️".to_string(),
        Tapback::Liked => "👍".to_string(),
        Tapback::Disliked => "👎".to_string(),
        Tapback::Laughed => "😂".to_string(),
        Tapback::Emphasized => "‼️".to_string(),
        Tapback::Questioned => "❓".to_string(),
        Tapback::Emoji(Some(e)) => e.to_string(),
        Tapback::Emoji(None) => "🔵".to_string(),
        Tapback::Sticker => "[sticker]".to_string(),
    }
}
