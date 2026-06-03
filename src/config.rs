use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Deserialize;

#[derive(Debug, Deserialize, Default)]
pub struct Config {
    /// Display name for the database owner.
    #[serde(default)]
    pub me: Option<String>,

    /// Default lower bound on message date for every exported conversation (local day).
    /// Per-conversation `since` and `export --since` can tighten further; the latest date wins.
    #[serde(default)]
    pub since: Option<NaiveDate>,

    #[serde(default, rename = "conversation")]
    pub conversations: Vec<ConversationSpec>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct ConversationSpec {
    /// The label used for the directory and sender name.
    pub name: Option<String>,

    /// Handles (phone numbers / emails) matched against DM participants.
    #[serde(default)]
    pub handles: Vec<String>,

    /// chat_identifier / guid / display_name values for group chats.
    #[serde(default)]
    pub chat_identifiers: Vec<String>,

    /// Per-member name overrides: handle → name. Beats AddressBook.
    #[serde(default)]
    pub members: HashMap<String, String>,

    /// Only include messages on or after this date (local calendar day).
    /// Stacks with top-level `since` and `export --since`; the latest of any set bounds wins.
    #[serde(default)]
    pub since: Option<NaiveDate>,
}

impl Config {
    pub fn from_file(path: &std::path::Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    /// Return the ConversationSpec that matches this chat, if any.
    /// `is_direct` should be true for 1:1 DMs (chat.style == 45); false for groups.
    pub fn match_chat(
        &self,
        chat_identifier: &str,
        display_name: Option<&str>,
        participant_handles: &[String],
        is_direct: bool,
    ) -> Option<&ConversationSpec> {
        for spec in &self.conversations {
            // Handle-based match only applies to 1:1 DMs — group chats that happen to
            // include an allowlisted contact must not be absorbed into that DM spec.
            if is_direct && !spec.handles.is_empty() {
                for handle in participant_handles {
                    if spec
                        .handles
                        .iter()
                        .any(|h| handles_match(h, handle))
                    {
                        return Some(spec);
                    }
                }
            }
            // Identifier / display_name match (group chats)
            if !spec.chat_identifiers.is_empty() {
                let dn = display_name.unwrap_or("");
                if spec.chat_identifiers.iter().any(|id| {
                    id == chat_identifier || (!dn.is_empty() && id == dn)
                }) {
                    return Some(spec);
                }
            }
        }
        None
    }
}

/// Two handles match when they are equal (case-insensitive) or share the same
/// last 10 digits (phone-number normalization).
pub fn handles_match(a: &str, b: &str) -> bool {
    let a_norm = normalize_handle(a);
    let b_norm = normalize_handle(b);
    if a_norm.eq_ignore_ascii_case(&b_norm) {
        return true;
    }
    // Last-10-digit phone comparison
    let a_digits = digits_only(&a_norm);
    let b_digits = digits_only(&b_norm);
    if a_digits.len() >= 10 && b_digits.len() >= 10 {
        return last_n(&a_digits, 10) == last_n(&b_digits, 10);
    }
    false
}

pub fn normalize_handle(h: &str) -> String {
    // Strip spaces, dashes, parens, dots
    h.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '.'))
        .collect()
}

fn digits_only(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn last_n(s: &str, n: usize) -> &str {
    if s.len() <= n {
        s
    } else {
        &s[s.len() - n..]
    }
}
