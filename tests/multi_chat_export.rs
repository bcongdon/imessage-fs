//! Regression: one `[[conversation]]` that matches several chats (say, a phone-number thread
//! and an email thread with the same person) must export every chat's messages. Each chat used
//! to write its own `<slug>/<YYYY-MM>.md`, so the last one written replaced the others.

use std::{fs, path::Path, process::Command};

use chrono::{Local, NaiveDate};
use imessage_database::util::dates::{TIMESTAMP_FACTOR, get_offset};
use rusqlite::{Connection, params};

fn apple_ts(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap();
    let local = naive.and_local_timezone(Local).unwrap();
    (local.timestamp() - get_offset()) * TIMESTAMP_FACTOR
}

fn seed_chat_db(db_path: &Path) {
    let c = Connection::open(db_path).unwrap();
    c.execute_batch(
        r#"
            CREATE TABLE handle (rowid INTEGER PRIMARY KEY, id TEXT NOT NULL, person_centric_id TEXT);
            CREATE TABLE chat (rowid INTEGER PRIMARY KEY, chat_identifier TEXT NOT NULL, service_name TEXT, display_name TEXT, style INTEGER);
            CREATE TABLE chat_handle_join (chat_id INTEGER, handle_id INTEGER);
            CREATE TABLE chat_message_join (chat_id INTEGER, message_id INTEGER);
            CREATE TABLE chat_recoverable_message_join (chat_id INTEGER, message_id INTEGER);
            CREATE TABLE message_attachment_join (message_id INTEGER, attachment_id INTEGER);
            CREATE TABLE message (
                ROWID INTEGER PRIMARY KEY, guid TEXT, text TEXT, service TEXT, handle_id INTEGER,
                destination_caller_id TEXT, subject TEXT, date INTEGER, date_read INTEGER DEFAULT 0,
                date_delivered INTEGER DEFAULT 0, is_from_me INTEGER DEFAULT 0, is_read INTEGER DEFAULT 0,
                item_type INTEGER DEFAULT 0, other_handle INTEGER, share_status INTEGER DEFAULT 0,
                share_direction INTEGER, group_title TEXT, group_action_type INTEGER DEFAULT 0,
                associated_message_guid TEXT, associated_message_type INTEGER DEFAULT 0,
                balloon_bundle_id TEXT, expressive_send_style_id TEXT, thread_originator_guid TEXT,
                thread_originator_part TEXT, date_edited INTEGER DEFAULT 0,
                associated_message_emoji TEXT, attributedBody BLOB, message_summary_info BLOB,
                payload_data BLOB
            );
            INSERT INTO handle (rowid, id) VALUES (1, '+15555550100'), (2, 'sam@example.com');
            INSERT INTO chat (rowid, chat_identifier, service_name, style) VALUES
                (1, '+15555550100', 'iMessage', 45),
                (2, 'sam@example.com', 'SMS', 45);
            INSERT INTO chat_handle_join VALUES (1, 1), (2, 2);
        "#,
    )
    .unwrap();

    // (chat, handle, guid, text, date). Months: both chats, phone only, email only.
    let rows = [
        (1, 1, "g1", "phone first", apple_ts(2023, 8, 2, 9, 0)),
        (2, 2, "g2", "email middle", apple_ts(2023, 8, 2, 10, 0)),
        (1, 1, "g3", "phone last", apple_ts(2023, 8, 2, 11, 0)),
        (1, 1, "g4", "phone only month", apple_ts(2023, 9, 1, 9, 0)),
        (2, 2, "g5", "email only month", apple_ts(2023, 10, 1, 9, 0)),
    ];
    for (i, (chat, handle, guid, text, date)) in rows.into_iter().enumerate() {
        let rowid = i as i64 + 1;
        c.execute(
            "INSERT INTO message (ROWID, guid, text, service, handle_id, date) VALUES (?1, ?2, ?3, 'iMessage', ?4, ?5)",
            params![rowid, guid, text, handle, date],
        )
        .unwrap();
        c.execute(
            "INSERT INTO chat_message_join VALUES (?1, ?2)",
            params![chat, rowid],
        )
        .unwrap();
    }
    // Messages can link one message to two chats; it should still be exported once.
    c.execute("INSERT INTO chat_message_join VALUES (2, 1)", [])
        .unwrap();
}

#[test]
fn chats_sharing_a_conversation_are_merged() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chat.db");
    seed_chat_db(&db_path);
    let config = dir.path().join("imessage-fs.toml");
    fs::write(
        &config,
        "me = \"Alex\"\n\n[[conversation]]\nname = \"Sam\"\nhandles = [\"+15555550100\", \"sam@example.com\"]\n\
         [conversation.members]\n\"+15555550100\" = \"Sam\"\n\"sam@example.com\" = \"Sam\"\n",
    )
    .unwrap();
    let address_book = dir.path().join("no-address-book");
    fs::create_dir(&address_book).unwrap();
    let output = dir.path().join("out");

    let out = Command::new(env!("CARGO_BIN_EXE_imessage-fs"))
        .arg("export")
        .args(["--db".as_ref(), db_path.as_os_str()])
        .args(["--config".as_ref(), config.as_os_str()])
        .args(["--address-book".as_ref(), address_book.as_os_str()])
        .args(["--output".as_ref(), output.as_os_str()])
        .output()
        .expect("spawn imessage-fs export");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}");
    assert!(
        stderr.contains("Exported 1 conversation(s)"),
        "stderr={stderr}"
    );

    let read = |month: &str| {
        fs::read_to_string(output.join(format!("conversations/sam/{month}.md"))).unwrap()
    };

    // Shared month: every message from both chats, once each, in time order.
    let aug = read("2023-08");
    assert!(aug.contains("message_count: 3"), "{aug}");
    assert!(
        aug.contains(
            "[09:00] Sam: phone first\n[10:00] Sam: email middle\n[11:00] Sam: phone last\n"
        ),
        "{aug}"
    );
    // Frontmatter describes both chats.
    assert!(aug.contains("service: iMessage, SMS"), "{aug}");
    assert!(aug.contains("handle: '+15555550100'"), "{aug}");
    assert!(aug.contains("handle: sam@example.com"), "{aug}");
    assert_eq!(aug.matches("handle: me").count(), 1, "{aug}");

    assert!(read("2023-09").contains("phone only month"));
    assert!(read("2023-10").contains("email only month"));
}
