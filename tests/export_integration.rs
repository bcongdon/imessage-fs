use std::collections::HashMap;
use std::fs;
use std::time::UNIX_EPOCH;

use chrono::{Local, TimeZone};
use imessage_fs::{
    export::Exporter,
    model::{Conversation, ConversationKind, MessageText, Participant, Reaction, RenderedMessage},
};

fn make_ts(year: i32, month: u32, day: u32, hour: u32, min: u32) -> chrono::DateTime<Local> {
    Local
        .with_ymd_and_hms(year, month, day, hour, min, 0)
        .unwrap()
}

fn sample_conversation() -> Conversation {
    Conversation {
        name: "Sam".to_string(),
        kind: ConversationKind::Direct,
        service: "iMessage".to_string(),
        participants: vec![
            Participant {
                name: "Sam".to_string(),
                handle: "+15555550100".to_string(),
            },
            Participant {
                name: "Alex".to_string(),
                handle: "me".to_string(),
            },
        ],
        messages: vec![
            RenderedMessage {
                guid: "msg-001".to_string(),
                timestamp: make_ts(2023, 8, 2, 9, 14),
                sender: "Sam".to_string(),
                text: MessageText::Text("Can you review the draft spreadsheet by 3pm?".to_string()),
                reply_to_guid: None,
                reactions: vec![],
                image_attachment_count: 0,
                other_attachment_count: 0,
            },
            RenderedMessage {
                guid: "msg-002".to_string(),
                timestamp: make_ts(2023, 8, 2, 9, 20),
                sender: "Alex".to_string(),
                text: MessageText::Text("Yes — I'll send notes before then.".to_string()),
                reply_to_guid: None,
                reactions: vec![Reaction {
                    reactor: "Sam".to_string(),
                    emoji: "👍".to_string(),
                }],
                image_attachment_count: 0,
                other_attachment_count: 0,
            },
            RenderedMessage {
                guid: "msg-003".to_string(),
                timestamp: make_ts(2023, 8, 2, 9, 21),
                sender: "Sam".to_string(),
                text: MessageText::Text("Perfect, thanks.".to_string()),
                reply_to_guid: Some("msg-002".to_string()),
                reactions: vec![],
                image_attachment_count: 0,
                other_attachment_count: 0,
            },
            RenderedMessage {
                guid: "msg-004".to_string(),
                timestamp: make_ts(2023, 8, 2, 18, 55),
                sender: "Alex".to_string(),
                text: MessageText::Unsent,
                reply_to_guid: None,
                reactions: vec![],
                image_attachment_count: 0,
                other_attachment_count: 0,
            },
            // A message in a different month
            RenderedMessage {
                guid: "msg-005".to_string(),
                timestamp: make_ts(2023, 9, 1, 10, 0),
                sender: "Sam".to_string(),
                text: MessageText::Text("Hello September".to_string()),
                reply_to_guid: None,
                reactions: vec![],
                image_attachment_count: 0,
                other_attachment_count: 0,
            },
        ],
    }
}

#[test]
fn exports_monthly_files() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("out");

    let conversations = vec![sample_conversation()];
    let mut guid_text: HashMap<String, String> = HashMap::new();
    guid_text.insert(
        "msg-002".to_string(),
        "Yes — I'll send notes before then.".to_string(),
    );

    let exporter = Exporter::new(output.clone());
    exporter.export(&conversations, &guid_text).unwrap();

    // Should have two monthly files
    let aug = output.join("conversations/sam/2023-08.md");
    let sep = output.join("conversations/sam/2023-09.md");
    assert!(aug.exists(), "expected 2023-08.md");
    assert!(sep.exists(), "expected 2023-09.md");

    // Stat before reading file contents — on macOS a read can refresh atime.
    let aug_first = make_ts(2023, 8, 2, 9, 14);
    let aug_last = make_ts(2023, 8, 2, 18, 55);
    let aug_meta = fs::metadata(&aug).unwrap();
    assert_eq!(
        aug_meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        aug_last.timestamp() as u64,
    );
    assert_eq!(
        aug_meta
            .accessed()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        aug_first.timestamp() as u64,
    );

    let sep_meta = fs::metadata(&sep).unwrap();
    let sep_only = make_ts(2023, 9, 1, 10, 0);
    assert_eq!(
        sep_meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        sep_only.timestamp() as u64,
    );
    assert_eq!(
        sep_meta
            .accessed()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        sep_only.timestamp() as u64,
    );

    let readme_meta = fs::metadata(output.join("README.md")).unwrap();
    let all_first = aug_first;
    let all_last = sep_only;
    assert_eq!(
        readme_meta
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        all_last.timestamp() as u64,
    );
    assert_eq!(
        readme_meta
            .accessed()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        all_first.timestamp() as u64,
    );

    let aug_content = fs::read_to_string(&aug).unwrap();

    // Frontmatter
    assert!(aug_content.contains("conversation: Sam"));
    assert!(aug_content.contains("kind: direct"));
    assert!(aug_content.contains("service: iMessage"));
    assert!(aug_content.contains("month: 2023-08"));
    assert!(aug_content.contains("message_count: 4"));

    // Day header
    assert!(aug_content.contains("## 2023-08-02"));

    // Basic message
    assert!(aug_content.contains("Sam: Can you review the draft spreadsheet by 3pm?"));

    // Reaction (tapback) on the line below the message, like reply previews
    assert!(aug_content.contains("↳ react: Sam 👍"));

    // Reply
    assert!(aug_content.contains("↳ re: \"Yes — I'll send notes before then.\""));

    // Unsent
    assert!(aug_content.contains("[unsent]"));

    let sep_content = fs::read_to_string(&sep).unwrap();
    assert!(sep_content.contains("Hello September"));
}

#[test]
fn readme_is_generated() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("out");

    let conversations = vec![sample_conversation()];
    let exporter = Exporter::new(output.clone());
    exporter.export(&conversations, &HashMap::new()).unwrap();

    let readme = output.join("README.md");
    assert!(readme.exists());
    let content = fs::read_to_string(&readme).unwrap();
    assert!(content.contains("Sam"));
}

#[test]
fn atomic_rebuild_removes_stale_files() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("out");

    // First export with two convos
    let mut conv2 = sample_conversation();
    conv2.name = "Riley".to_string();
    let exporter = Exporter::new(output.clone());
    exporter
        .export(&[sample_conversation(), conv2], &HashMap::new())
        .unwrap();

    assert!(output.join("conversations/riley").exists());

    // Second export with only Sam
    let exporter2 = Exporter::new(output.clone());
    exporter2
        .export(&[sample_conversation()], &HashMap::new())
        .unwrap();

    // Stale "riley" dir should be gone
    assert!(!output.join("conversations/riley").exists());
    // Sam should still be there
    assert!(output.join("conversations/sam/2023-08.md").exists());
}

#[test]
fn group_conversation_kind_in_frontmatter() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("out");

    let mut conv = sample_conversation();
    conv.name = "Book Club".to_string();
    conv.kind = ConversationKind::Group;

    let exporter = Exporter::new(output.clone());
    exporter.export(&[conv], &HashMap::new()).unwrap();

    let content = fs::read_to_string(output.join("conversations/book-club/2023-08.md")).unwrap();
    assert!(content.contains("kind: group"));
}
