use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;
use tempfile::TempDir;

use crate::model::{Conversation, ConversationKind, MessageText, RenderedMessage};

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

        for conv in conversations {
            export_conversation(staging.path(), conv, guid_text)?;
        }

        write_readme(staging.path(), conversations)?;

        replace_directory(staging, &self.output_root)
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
) -> Result<()> {
    let conv_dir = root
        .join("conversations")
        .join(slugify(&conv.name));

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
        fs::write(&dest, content)
            .with_context(|| format!("failed to write {}", dest.display()))?;
    }

    Ok(())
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
            let weekday = msg
                .timestamp
                .format("%a")
                .to_string();
            out.push_str(&format!("## {day} ({weekday})\n\n"));
            current_day = day;
        }

        out.push_str(&render_message(msg, guid_text));
    }

    Ok(out)
}

fn render_message(msg: &RenderedMessage, guid_text: &HashMap<String, String>) -> String {
    let time = msg.timestamp.format("%H:%M").to_string();

    let text_str = match &msg.text {
        MessageText::Text(t) => t.as_str(),
        MessageText::Unsent => "[unsent]",
        MessageText::Attachment => "[attachment]",
        MessageText::Empty => "",
    };

    // First line
    let mut line = format!("[{time}] {}: {}", msg.sender, text_str);

    // Edited marker
    // (We'd need to track this separately; omit for now since we don't carry the flag)

    // Reactions
    if !msg.reactions.is_empty() {
        let reaction_str: Vec<String> = msg
            .reactions
            .iter()
            .map(|r| format!("{} {}", r.emoji, r.reactor))
            .collect();
        line.push_str(&format!(" — {}", reaction_str.join(", ")));
    }

    line.push('\n');

    // Reply reference
    if let Some(ref reply_guid) = msg.reply_to_guid {
        let snippet = guid_text
            .get(reply_guid)
            .map(|s| s.as_str())
            .unwrap_or("…");
        line.push_str(&format!("  ↳ re: \"{snippet}\"\n"));
    }

    line
}

fn write_readme(root: &Path, conversations: &[Conversation]) -> Result<()> {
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

    fs::write(root.join("README.md"), lines.join("\n"))
        .context("failed to write README.md")?;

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
    use super::slugify;

    #[test]
    fn slugifies_names() {
        assert_eq!(slugify("Sam"), "sam");
        assert_eq!(slugify("Family Group"), "family-group");
        assert_eq!(slugify("  Bits & Bobs  "), "bits-bobs");
    }
}
