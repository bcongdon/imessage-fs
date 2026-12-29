use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use serde::Serialize;
use tempfile::TempDir;

use crate::file_times::set_first_last_times;
use crate::model::{Conversation, ConversationKind, MessageText, Reaction, RenderedMessage};

/// Maximum characters shown in `↳ re: "…"` so reply context fits a single readable line.
const REPLY_SNIPPET_DISPLAY_MAX: usize = 60;

fn truncate_reply_snippet_for_display(snippet: &str) -> String {
    let len = snippet.chars().count();
    if len <= REPLY_SNIPPET_DISPLAY_MAX {
        snippet.to_string()
    } else {
        let mut s: String = snippet.chars().take(REPLY_SNIPPET_DISPLAY_MAX).collect();
        s.push('…');
        s
    }
}

/// Bracketed hints such as `[image]` or `[2 images, attachment]` (media files are not exported).
fn format_attachment_inline_note(images: u32, other: u32) -> Option<String> {
    if images == 0 && other == 0 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    match images {
        0 => {}
        1 => parts.push("image".to_string()),
        n => parts.push(format!("{n} images")),
    }
    match other {
        0 => {}
        1 => parts.push("attachment".to_string()),
        n => parts.push(format!("{n} attachments")),
    }
    Some(format!("[{}]", parts.join(", ")))
}

pub struct Exporter {
    output_root: PathBuf,
}

impl Exporter {
    pub fn new(output_root: PathBuf) -> Self {
        Self { output_root }
    }

    pub fn export(
        &self,
        conversations: &[Conversation],
        guid_text: &HashMap<String, String>,
    ) -> Result<()> {
        let staging = self.make_staging_dir()?;
        let root = staging.path();
        let mut time_updates: Vec<(PathBuf, DateTime<Local>, DateTime<Local>)> = Vec::new();

        for conv in conversations {
            export_conversation(root, conv, guid_text, &mut time_updates)?;
        }

        write_readme(root, conversations, &mut time_updates)?;

        replace_directory(staging, &self.output_root)?;

        for (rel, first, last) in time_updates {
            let path = self.output_root.join(rel);
            set_first_last_times(&path, first, last).with_context(|| {
                format!("failed to set message timestamps on {}", path.display())
            })?;
        }

        Ok(())
    }

    fn make_staging_dir(&self) -> Result<TempDir> {
        let conv_parent = self.output_root.join("conversations");
        let parent = conv_parent
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.output_root.clone());
        let staging_parent = parent
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        fs::create_dir_all(&staging_parent)
            .with_context(|| format!("failed to create {}", staging_parent.display()))?;

        tempfile::tempdir_in(staging_parent).context("failed to create staging directory")
    }
}

fn export_conversation(
    root: &Path,
    conv: &Conversation,
    guid_text: &HashMap<String, String>,
    time_updates: &mut Vec<(PathBuf, DateTime<Local>, DateTime<Local>)>,
) -> Result<()> {
    let conv_dir = root.join("conversations").join(slugify(&conv.name));

    // Group messages by YYYY-MM
    let mut by_month: HashMap<String, Vec<&RenderedMessage>> = HashMap::new();
    for msg in &conv.messages {
        let key = msg.timestamp.format("%Y-%m").to_string();
        by_month.entry(key).or_default().push(msg);
    }

    if by_month.is_empty() {
        return Ok(());
    }

    fs::create_dir_all(&conv_dir)
        .with_context(|| format!("failed to create {}", conv_dir.display()))?;

    let mut months: Vec<String> = by_month.keys().cloned().collect();
    months.sort();

    for month_key in &months {
        let msgs = &by_month[month_key];
        let content = render_monthly_file(conv, month_key, msgs, guid_text)?;
        let dest = conv_dir.join(format!("{month_key}.md"));
        let rel = PathBuf::from("conversations")
            .join(slugify(&conv.name))
            .join(format!("{month_key}.md"));
        fs::write(&dest, content).with_context(|| format!("failed to write {}", dest.display()))?;
        if let Some((first, last)) = message_timestamp_bounds(msgs.as_slice()) {
            time_updates.push((rel, first, last));
        }
    }

    Ok(())
}

/// Min/max message time in `msgs` (not assumed sorted).
fn message_timestamp_bounds(
    msgs: &[&RenderedMessage],
) -> Option<(DateTime<Local>, DateTime<Local>)> {
    let mut it = msgs.iter().map(|m| m.timestamp);
    let first = it.next()?;
    let mut min_ts = first;
    let mut max_ts = first;
    for t in it {
        if t < min_ts {
            min_ts = t;
        }
        if t > max_ts {
            max_ts = t;
        }
    }
    Some((min_ts, max_ts))
}

fn all_conversations_message_timestamp_bounds(
    conversations: &[Conversation],
) -> Option<(DateTime<Local>, DateTime<Local>)> {
    let mut it = conversations
        .iter()
        .flat_map(|c| c.messages.iter().map(|m| m.timestamp));
    let first = it.next()?;
    let mut min_ts = first;
    let mut max_ts = first;
    for t in it {
        if t < min_ts {
            min_ts = t;
        }
        if t > max_ts {
            max_ts = t;
        }
    }
    Some((min_ts, max_ts))
}

fn render_monthly_file(
    conv: &Conversation,
    month_key: &str,
    msgs: &[&RenderedMessage],
    guid_text: &HashMap<String, String>,
) -> Result<String> {
    // Frontmatter
    let (first_date, last_date) = {
        let first = msgs
            .first()
            .map(|m| m.timestamp.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let last = msgs
            .last()
            .map(|m| m.timestamp.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        (first, last)
    };

    let participants_fm: Vec<ParticipantFm> = conv
        .participants
        .iter()
        .map(|p| ParticipantFm {
            name: p.name.clone(),
            handle: p.handle.clone(),
        })
        .collect();

    let fm = Frontmatter {
        conversation: &conv.name,
        kind: conv.kind.as_str(),
        service: &conv.service,
        month: month_key,
        participants: participants_fm,
        message_count: msgs.len(),
        date_range: format!("{first_date} .. {last_date}"),
    };

    let yaml = serde_yaml::to_string(&fm).context("failed to serialize frontmatter")?;

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&yaml);
    out.push_str("---\n\n");

    // Group messages by day
    let mut current_day = String::new();
    for msg in msgs {
        let day = msg.timestamp.format("%Y-%m-%d").to_string();
        if day != current_day {
            if !current_day.is_empty() {
                out.push('\n');
            }
            let weekday = msg.timestamp.format("%a").to_string();
            out.push_str(&format!("## {day} ({weekday})\n\n"));
            current_day = day;
        }

        out.push_str(&render_message(msg, guid_text));
    }

    Ok(out)
}

/// One `↳ react:` line per distinct emoji; reactors who used the same emoji are comma-separated.
fn render_reaction_sublines(reactions: &[Reaction]) -> String {
    use std::collections::HashMap;

    let mut emoji_order: Vec<String> = Vec::new();
    let mut by_emoji: HashMap<String, Vec<String>> = HashMap::new();

    for r in reactions {
        if let Some(names) = by_emoji.get_mut(&r.emoji) {
            names.push(r.reactor.clone());
        } else {
            emoji_order.push(r.emoji.clone());
            by_emoji.insert(r.emoji.clone(), vec![r.reactor.clone()]);
        }
    }

    let mut out = String::new();
    for emoji in emoji_order {
        let names = by_emoji[&emoji].join(", ");
        out.push_str(&format!("  ↳ react: {names} {emoji}\n"));
    }
    out
}

fn render_message(msg: &RenderedMessage, guid_text: &HashMap<String, String>) -> String {
    let time = msg.timestamp.format("%H:%M").to_string();

    let attachment_note =
        format_attachment_inline_note(msg.image_attachment_count, msg.other_attachment_count);

    let body = match &msg.text {
        MessageText::Text(t) => {
            let mut s = t.clone();
            if let Some(ref note) = attachment_note {
                if !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(note);
            }
            s
        }
        MessageText::Unsent => {
            let mut s = "[unsent]".to_string();
            if let Some(ref note) = attachment_note {
                s.push(' ');
                s.push_str(note);
            }
            s
        }
        MessageText::Attachment => attachment_note.unwrap_or_else(|| "[attachment]".to_string()),
        MessageText::Empty => attachment_note.unwrap_or_default(),
    };

    // First line
    let mut line = format!("[{time}] {}: {}\n", msg.sender, body);

    // Tapbacks / reactions (same indent style as reply preview)
    line.push_str(&render_reaction_sublines(&msg.reactions));

    // Reply reference
    if let Some(ref reply_guid) = msg.reply_to_guid {
        let snippet = guid_text.get(reply_guid).map(|s| s.as_str()).unwrap_or("…");
        let snippet = truncate_reply_snippet_for_display(snippet);
        line.push_str(&format!("  ↳ re: \"{snippet}\"\n"));
    }

    line
}

fn write_readme(
    root: &Path,
    conversations: &[Conversation],
    time_updates: &mut Vec<(PathBuf, DateTime<Local>, DateTime<Local>)>,
) -> Result<()> {
    let mut lines = vec![
        "# iMessage Export".to_string(),
        String::new(),
        "This directory is generated by `imessage-fs`. Treat as read-only.".to_string(),
        String::new(),
        "## Conversations".to_string(),
        String::new(),
    ];

    for conv in conversations {
        let kind_label = match conv.kind {
            ConversationKind::Direct => "DM",
            ConversationKind::Group => "Group",
        };
        lines.push(format!("- **{}** ({})", conv.name, kind_label));
    }

    lines.push(String::new());

    let readme_path = root.join("README.md");
    fs::write(&readme_path, lines.join("\n")).context("failed to write README.md")?;

    if let Some((first, last)) = all_conversations_message_timestamp_bounds(conversations) {
        time_updates.push((PathBuf::from("README.md"), first, last));
    }

    Ok(())
}

fn replace_directory(staging: TempDir, output_root: &Path) -> Result<()> {
    if output_root.exists() {
        fs::remove_dir_all(output_root)
            .with_context(|| format!("failed to remove {}", output_root.display()))?;
    }

    let staged_path = staging.keep();
    fs::rename(&staged_path, output_root).with_context(|| {
        format!(
            "failed to move staged export {} to {}",
            staged_path.display(),
            output_root.display()
        )
    })?;

    Ok(())
}

pub fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            slug.push('-');
            last_was_dash = true;
        }
    }

    slug.trim_matches('-').to_string()
}

#[derive(Debug, Serialize)]
struct Frontmatter<'a> {
    conversation: &'a str,
    kind: &'a str,
    service: &'a str,
    month: &'a str,
    participants: Vec<ParticipantFm>,
    message_count: usize,
    date_range: String,
}

#[derive(Debug, Serialize)]
struct ParticipantFm {
    name: String,
    handle: String,
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::Local;

    use super::{
        REPLY_SNIPPET_DISPLAY_MAX, format_attachment_inline_note, render_message, slugify,
        truncate_reply_snippet_for_display,
    };
    use crate::model::{MessageText, Reaction, RenderedMessage};

    #[test]
    fn format_attachment_notes() {
        assert_eq!(
            format_attachment_inline_note(1, 0).as_deref(),
            Some("[image]")
        );
        assert_eq!(
            format_attachment_inline_note(2, 0).as_deref(),
            Some("[2 images]")
        );
        assert_eq!(
            format_attachment_inline_note(0, 1).as_deref(),
            Some("[attachment]")
        );
        assert_eq!(
            format_attachment_inline_note(0, 3).as_deref(),
            Some("[3 attachments]")
        );
        assert_eq!(
            format_attachment_inline_note(1, 1).as_deref(),
            Some("[image, attachment]")
        );
        assert_eq!(format_attachment_inline_note(0, 0), None);
    }

    #[test]
    fn render_consolidates_same_emoji_reactions() {
        let msg = RenderedMessage {
            guid: "g".into(),
            timestamp: Local::now(),
            sender: "Alex".into(),
            text: MessageText::Text("Hi.".into()),
            reply_to_guid: None,
            reactions: vec![
                Reaction {
                    reactor: "Sam".into(),
                    emoji: "❤️".into(),
                },
                Reaction {
                    reactor: "Riley".into(),
                    emoji: "❤️".into(),
                },
            ],
            image_attachment_count: 0,
            other_attachment_count: 0,
        };
        let out = render_message(&msg, &HashMap::new());
        assert!(
            out.contains("  ↳ react: Sam, Riley ❤️\n"),
            "expected consolidated line: {out:?}"
        );
        assert_eq!(
            out.matches("↳ react:").count(),
            1,
            "expected single react line: {out:?}"
        );
    }

    #[test]
    fn render_reactions_on_indented_lines() {
        let msg = RenderedMessage {
            guid: "g".into(),
            timestamp: Local::now(),
            sender: "Alex".into(),
            text: MessageText::Text("Sounds good.".into()),
            reply_to_guid: None,
            reactions: vec![
                Reaction {
                    reactor: "Sam".into(),
                    emoji: "👍".into(),
                },
                Reaction {
                    reactor: "Riley".into(),
                    emoji: "❤️".into(),
                },
            ],
            image_attachment_count: 0,
            other_attachment_count: 0,
        };
        let out = render_message(&msg, &HashMap::new());
        assert!(
            out.contains("  ↳ react: Sam 👍\n"),
            "expected indented react line: {out:?}"
        );
        assert!(out.contains("  ↳ react: Riley ❤️\n"));
        assert!(
            !out.contains(" — "),
            "reactions should not be inline: {out:?}"
        );
    }

    #[test]
    fn render_appends_image_hint_after_text() {
        let msg = RenderedMessage {
            guid: "g".into(),
            timestamp: Local::now(),
            sender: "Sam".into(),
            text: MessageText::Text("see this".into()),
            reply_to_guid: None,
            reactions: vec![],
            image_attachment_count: 1,
            other_attachment_count: 0,
        };
        let out = render_message(&msg, &HashMap::new());
        assert!(out.contains("Sam: see this [image]"), "{out}");
    }

    #[test]
    fn truncates_long_reply_snippets() {
        let long = "a".repeat(REPLY_SNIPPET_DISPLAY_MAX + 40);
        let out = truncate_reply_snippet_for_display(&long);
        assert_eq!(out.chars().count(), REPLY_SNIPPET_DISPLAY_MAX + 1);
        assert!(out.ends_with('…'));
        assert!(out.starts_with(&"a".repeat(REPLY_SNIPPET_DISPLAY_MAX)));

        assert_eq!(truncate_reply_snippet_for_display("short"), "short");
    }

    #[test]
    fn slugifies_names() {
        assert_eq!(slugify("Sam"), "sam");
        assert_eq!(slugify("Family Group"), "family-group");
        assert_eq!(slugify("  Bits & Bobs  "), "bits-bobs");
    }
}
