use std::collections::HashMap;

use anyhow::{Context, Result};
use chrono::{Duration, Local, NaiveDate};
use imessage_database::{
    error::table::TableError,
    tables::{
        chat::Chat,
        chat_handle::ChatToHandle,
        handle::Handle,
        table::{CHAT_MESSAGE_JOIN, Cacheable, MESSAGE, get_connection},
    },
    util::dates::{TIMESTAMP_FACTOR, get_local_time, get_offset},
};
use rusqlite::params;
use serde::Serialize;

use crate::cli::{ListArgs, ListFormat, ListScope};
use crate::names::NameResolver;
use crate::store::{is_direct_chat, load_chat_styles};

#[derive(Debug, Serialize)]
struct ListJsonRow {
    chat_rowid: i32,
    kind: String,
    chat_identifier: String,
    display_name: Option<String>,
    service: Option<String>,
    last_message_local: String,
    participant_handles: Vec<String>,
    suggested_name: String,
}

/// Run the `list` subcommand: print chats ranked by last message time.
pub fn run_list(args: ListArgs) -> Result<()> {
    let db_path = args
        .db
        .clone()
        .unwrap_or_else(imessage_database::util::dirs::default_db_path);

    let offset = get_offset();
    let since_raw = args
        .since
        .map(|d| local_date_start_to_apple_raw(d, offset))
        .transpose()
        .context("invalid --since date for local timezone")?;

    let active_cutoff_raw = if args.scope == ListScope::Active {
        let cutoff = Local::now() - Duration::days(args.within_days as i64);
        Some(datetime_to_apple_raw(&cutoff, offset))
    } else {
        None
    };

    let limit = args.limit.unwrap_or_else(|| args.scope.default_limit()) as i64;
    let sql_limit = if args.scope == ListScope::All {
        limit.saturating_add(1)
    } else {
        limit
    };

    let conn = get_connection(&db_path)
        .map_err(|e| anyhow::anyhow!("open {}: {e:?}", db_path.display()))?;

    let mut rows = query_last_activity(&conn, since_raw, active_cutoff_raw, sql_limit)
        .context("query last activity per chat")?;

    let truncated = args.scope == ListScope::All && rows.len() > limit as usize;
    if truncated {
        eprintln!(
            "Warning: output capped at {} rows (--scope all); pass a higher --limit if needed.",
            limit
        );
        rows.truncate(limit as usize);
    }

    let handle_map: HashMap<i32, String> = Handle::cache(&conn)
        .map_err(table_err)
        .context("cache handles")?;
    let chat_handle_map: std::collections::HashMap<i32, std::collections::BTreeSet<i32>> =
        ChatToHandle::cache(&conn)
            .map_err(table_err)
            .context("cache chat_handle_join")?;
    let chat_map: HashMap<i32, Chat> = Chat::cache(&conn)
        .map_err(table_err)
        .context("cache chats")?;
    let chat_styles = load_chat_styles(&conn);

    let empty = HashMap::new();
    let names = NameResolver::build(args.address_book.as_deref(), &empty);

    let mut out: Vec<EnrichedRow> = Vec::with_capacity(rows.len());
    for (chat_id, max_date_raw) in rows {
        let Some(chat) = chat_map.get(&chat_id) else {
            continue;
        };
        let participant_ids: Vec<i32> = chat_handle_map
            .get(&chat_id)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let participant_handles: Vec<String> = participant_ids
            .iter()
            .filter_map(|hid| handle_map.get(hid).cloned())
            .collect();

        let kind = if is_direct_chat(
            chat_id,
            &chat.chat_identifier,
            &participant_handles,
            &chat_styles,
        ) {
            "direct"
        } else {
            "group"
        };

        let last_local = get_local_time(max_date_raw, offset)
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|_| format!("raw({max_date_raw})"));

        let suggested = suggested_name(chat, &participant_handles, &names);

        out.push(EnrichedRow {
            chat_id,
            kind: kind.to_string(),
            chat_identifier: chat.chat_identifier.clone(),
            display_name: chat.display_name().map(str::to_string),
            service: chat.service_name.clone(),
            last_message_local: last_local,
            participant_handles,
            suggested_name: suggested,
        });
    }

    match args.format {
        ListFormat::Table => print_table(&out),
        ListFormat::Toml => print_toml(&out)?,
        ListFormat::Json => print_json(&out)?,
    }

    eprintln!("Listed {} chat(s) (--scope {}).", out.len(), args.scope);

    Ok(())
}

fn table_err(e: TableError) -> anyhow::Error {
    anyhow::anyhow!("{e:?}")
}

struct EnrichedRow {
    chat_id: i32,
    kind: String,
    chat_identifier: String,
    display_name: Option<String>,
    service: Option<String>,
    last_message_local: String,
    participant_handles: Vec<String>,
    suggested_name: String,
}

fn suggested_name(chat: &Chat, participant_handles: &[String], names: &NameResolver) -> String {
    if let Some(dn) = chat.display_name() {
        let s = dn.trim();
        if !s.is_empty() {
            return sanitize_toml_label(s);
        }
    }
    for h in participant_handles {
        if h == "Me" {
            continue;
        }
        let n = names.resolve(h);
        if n != *h {
            return sanitize_toml_label(&n);
        }
    }
    for h in participant_handles {
        if h != "Me" {
            return sanitize_toml_label(h);
        }
    }
    sanitize_toml_label(&chat.chat_identifier)
}

fn sanitize_toml_label(s: &str) -> String {
    s.chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn local_date_start_to_apple_raw(date: NaiveDate, offset_secs: i64) -> Result<i64> {
    let naive = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| anyhow::anyhow!("invalid date"))?;
    let local = naive
        .and_local_timezone(Local)
        .single()
        .ok_or_else(|| anyhow::anyhow!("ambiguous or invalid local time for --since"))?;
    Ok(datetime_to_apple_raw(&local, offset_secs))
}

fn datetime_to_apple_raw(dt: &chrono::DateTime<Local>, offset_secs: i64) -> i64 {
    let unix = dt.timestamp();
    let sec_since_2001 = unix - offset_secs;
    sec_since_2001 * TIMESTAMP_FACTOR
}

fn query_last_activity(
    conn: &rusqlite::Connection,
    since_raw: Option<i64>,
    active_cutoff_raw: Option<i64>,
    limit: i64,
) -> Result<Vec<(i32, i64)>> {
    let sql = format!(
        "SELECT j.chat_id, MAX(m.date) AS max_date \
         FROM {CHAT_MESSAGE_JOIN} j \
         INNER JOIN {MESSAGE} m ON m.ROWID = j.message_id \
         WHERE CASE WHEN ?1 IS NULL THEN 1 ELSE m.date >= ?1 END \
         GROUP BY j.chat_id \
         HAVING CASE WHEN ?2 IS NULL THEN 1 ELSE MAX(m.date) >= ?2 END \
         ORDER BY max_date DESC \
         LIMIT ?3"
    );

    let mut stmt = conn.prepare(&sql)?;
    let mapped = stmt.query_map(
        params![since_raw, active_cutoff_raw, limit],
        |row| -> rusqlite::Result<(i32, i64)> { Ok((row.get(0)?, row.get(1)?)) },
    )?;

    let mut v = Vec::new();
    for r in mapped {
        v.push(r?);
    }
    Ok(v)
}

fn print_table(rows: &[EnrichedRow]) {
    println!(
        "{:<6} {:<8} {:<36} {:<20} {:<24} suggested_name",
        "chat#", "kind", "chat_identifier", "display_name", "last_message"
    );
    for r in rows {
        let dn = r.display_name.as_deref().unwrap_or("");
        let dn_short: String = dn.chars().take(20).collect();
        let id_short: String = r.chat_identifier.chars().take(36).collect();
        println!(
            "{:<6} {:<8} {:<36} {:<20} {:<24} {}",
            r.chat_id, r.kind, id_short, dn_short, r.last_message_local, r.suggested_name
        );
    }
}

#[derive(serde::Serialize)]
struct TomlSnippet {
    name: String,
    chat_identifiers: Vec<String>,
}

fn print_toml(rows: &[EnrichedRow]) -> Result<()> {
    use std::fmt::Write;

    let mut buf = String::new();
    for r in rows {
        let handles_csv = r.participant_handles.join(", ");
        writeln!(buf, "# participants: {handles_csv}")?;
        if let Some(ref svc) = r.service {
            writeln!(buf, "# service: {svc}")?;
        }
        writeln!(buf, "# last_message: {}", r.last_message_local)?;
        let snippet = TomlSnippet {
            name: r.suggested_name.clone(),
            chat_identifiers: vec![r.chat_identifier.clone()],
        };
        writeln!(buf, "[[conversation]]")?;
        write!(buf, "{}", toml::to_string(&snippet)?)?;
        writeln!(buf)?;
    }
    print!("{buf}");
    Ok(())
}

fn print_json(rows: &[EnrichedRow]) -> Result<()> {
    let json_rows: Vec<ListJsonRow> = rows
        .iter()
        .map(|r| ListJsonRow {
            chat_rowid: r.chat_id,
            kind: r.kind.clone(),
            chat_identifier: r.chat_identifier.clone(),
            display_name: r.display_name.clone(),
            service: r.service.clone(),
            last_message_local: r.last_message_local.clone(),
            participant_handles: r.participant_handles.clone(),
            suggested_name: r.suggested_name.clone(),
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&json_rows)?);
    Ok(())
}
