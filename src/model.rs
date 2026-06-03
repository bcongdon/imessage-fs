use chrono::DateTime;
use chrono::Local;

/// A single conversation to be exported.
#[derive(Debug)]
pub struct Conversation {
    /// Display label (from config or resolved).
    pub name: String,
    pub kind: ConversationKind,
    /// Service name (iMessage, SMS, …)
    pub service: String,
    pub participants: Vec<Participant>,
    pub messages: Vec<RenderedMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationKind {
    Direct,
    Group,
}

impl ConversationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Group => "group",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Participant {
    pub name: String,
    /// Raw handle string, or "me" for the owner.
    pub handle: String,
}

#[derive(Debug)]
pub struct RenderedMessage {
    pub guid: String,
    pub timestamp: DateTime<Local>,
    /// Resolved sender name.
    pub sender: String,
    pub text: MessageText,
    /// guid of the thread originator, if this is a reply.
    pub reply_to_guid: Option<String>,
    /// Reactions attached to this message (collected in second pass).
    pub reactions: Vec<Reaction>,
    /// Attachments with `image/*` MIME type (not exported, but noted inline in markdown).
    pub image_attachment_count: u32,
    /// Non-image attachments (video, audio, files, unknown MIME, …).
    pub other_attachment_count: u32,
}

#[derive(Debug)]
pub enum MessageText {
    Text(String),
    Unsent,
    Attachment,
    Empty,
}

#[derive(Debug)]
pub struct Reaction {
    pub reactor: String,
    pub emoji: String,
}
