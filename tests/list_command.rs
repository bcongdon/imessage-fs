//! Integration test: `imessage-fs list` against a minimal synthetic chat.db.

use std::process::Command;

use chrono::{Local, NaiveDate};
use imessage_database::util::dates::{get_offset, TIMESTAMP_FACTOR};
use rusqlite::Connection;

fn apple_ts(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap();
    let local = naive.and_local_timezone(Local).unwrap();
    let unix = local.timestamp();
    (unix - get_offset()) * TIMESTAMP_FACTOR
}

fn seed_minimal_chat_db(db_path: &std::path::Path) {
    let c = Connection::open(db_path).unwrap();
    c.execute_batch(
        r#"
            CREATE TABLE handle (rowid INTEGER PRIMARY KEY, id TEXT NOT NULL, person_centric_id TEXT);
            CREATE TABLE chat (rowid INTEGER PRIMARY KEY, chat_identifier TEXT NOT NULL, service_name TEXT, display_name TEXT);
            CREATE TABLE chat_handle_join (chat_id INTEGER, handle_id INTEGER);
            CREATE TABLE chat_message_join (chat_id INTEGER, message_id INTEGER);
            CREATE TABLE message (ROWID INTEGER PRIMARY KEY AUTOINCREMENT, date INTEGER);
            INSERT INTO handle (rowid, id) VALUES (1, '+15550001111');
            INSERT INTO handle (rowid, id) VALUES (2, '+15550002222');
            INSERT INTO chat (rowid, chat_identifier, service_name, display_name) VALUES (1, '+15550001111', 'iMessage', NULL);
            INSERT INTO chat (rowid, chat_identifier, service_name, display_name) VALUES (2, 'chat999', 'iMessage', 'Z Group');
            INSERT INTO chat_handle_join (chat_id, handle_id) VALUES (1, 1);
            INSERT INTO chat_handle_join (chat_id, handle_id) VALUES (2, 1);
            INSERT INTO chat_handle_join (chat_id, handle_id) VALUES (2, 2);
        "#,
    )
    .unwrap();

    let older = apple_ts(2020, 1, 2, 10, 0);
    let newer = apple_ts(2024, 6, 1, 15, 0);
    c.execute("INSERT INTO message (date) VALUES (?1)", [older])
        .unwrap();
    let mid_old = c.last_insert_rowid() as i32;
    c.execute("INSERT INTO message (date) VALUES (?1)", [newer])
        .unwrap();
    let mid_new = c.last_insert_rowid() as i32;
    c.execute(
        "INSERT INTO chat_message_join (chat_id, message_id) VALUES (2, ?1)",
        [mid_old],
    )
    .unwrap();
    c.execute(
        "INSERT INTO chat_message_join (chat_id, message_id) VALUES (1, ?1)",
        [mid_new],
    )
    .unwrap();
}

#[test]
fn list_recent_orders_newest_first_and_emits_toml() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chat.db");
    seed_minimal_chat_db(&db_path);

    let out = Command::new(env!("CARGO_BIN_EXE_imessage-fs"))
        .args([
            "list",
            "--db",
            db_path.to_str().unwrap(),
            "--format",
            "toml",
            "--limit",
            "10",
        ])
        .output()
        .expect("spawn imessage-fs list");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("[[conversation]]"));
    // Chat 1 has the newer message → should appear before chat 2 in output.
    let pos_dm = s
        .find("chat_identifiers = [\"+15550001111\"]")
        .expect("dm snippet");
    let pos_group = s
        .find("chat_identifiers = [\"chat999\"]")
        .expect("group snippet");
    assert!(
        pos_dm < pos_group,
        "expected recent-first order, got:\n{s}"
    );
}
