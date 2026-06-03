use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::config::normalize_handle;

/// Build a handle→name map from AddressBook + config overrides.
pub struct NameResolver {
    map: HashMap<String, String>,
}

impl NameResolver {
    pub fn build(
        address_book_dir: Option<&Path>,
        extra_overrides: &HashMap<String, String>,
    ) -> Self {
        let dir = address_book_dir
            .map(|p| p.to_path_buf())
            .unwrap_or_else(default_address_book_dir);

        let mut map = load_address_book(&dir).unwrap_or_else(|e| {
            eprintln!("Warning: could not read AddressBook ({e}); using raw handles");
            HashMap::new()
        });

        // Config overrides win
        for (handle, name) in extra_overrides {
            map.insert(normalize_handle(handle), name.clone());
        }

        Self { map }
    }

    /// Resolve a handle string to a display name.
    pub fn resolve(&self, handle: &str) -> String {
        let norm = normalize_handle(handle);
        if let Some(name) = self.map.get(&norm) {
            return name.clone();
        }
        // Last-10-digit phone fallback
        let digits: String = norm.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 10 {
            let last10 = &digits[digits.len() - 10..];
            for (key, val) in &self.map {
                let kd: String = key.chars().filter(|c| c.is_ascii_digit()).collect();
                if kd.len() >= 10 && &kd[kd.len() - 10..] == last10 {
                    return val.clone();
                }
            }
        }
        handle.to_string()
    }
}

fn default_address_book_dir() -> PathBuf {
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/AddressBook/Sources")
}

fn load_address_book(sources_dir: &Path) -> anyhow::Result<HashMap<String, String>> {
    let mut map: HashMap<String, String> = HashMap::new();

    let read_dir = match std::fs::read_dir(sources_dir) {
        Ok(rd) => rd,
        Err(e) => return Err(e.into()),
    };

    for entry in read_dir.flatten() {
        let db_path = entry.path().join("AddressBook-v22.abcddb");
        if !db_path.exists() {
            continue;
        }
        // Open read-only immutable (the file is live/WAL)
        let uri = format!(
            "file:{}?immutable=1",
            db_path.to_string_lossy()
        );
        let conn = match Connection::open_with_flags(
            &uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Warning: could not open {}: {e}", db_path.display());
                continue;
            }
        };
        let _ = conn.busy_timeout(std::time::Duration::from_millis(500));

        if let Err(e) = load_from_conn(&conn, &mut map) {
            eprintln!("Warning: error reading {}: {e}", db_path.display());
        }
    }

    Ok(map)
}

fn load_from_conn(
    conn: &Connection,
    map: &mut HashMap<String, String>,
) -> anyhow::Result<()> {
    // Build record_pk → name
    let mut names: HashMap<i64, String> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT Z_PK, ZFIRSTNAME, ZLASTNAME, ZORGANIZATION FROM ZABCDRECORD",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let pk: i64 = row.get(0)?;
            let first: Option<String> = row.get(1)?;
            let last: Option<String> = row.get(2)?;
            let org: Option<String> = row.get(3)?;
            let name = build_name(first.as_deref(), last.as_deref(), org.as_deref());
            if let Some(n) = name {
                names.insert(pk, n);
            }
        }
    }

    // Phone numbers
    {
        let mut stmt =
            conn.prepare("SELECT ZFULLNUMBER, ZOWNER FROM ZABCDPHONENUMBER WHERE ZFULLNUMBER IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let full: String = row.get(0)?;
            let owner: i64 = row.get(1)?;
            if let Some(name) = names.get(&owner) {
                map.insert(normalize_handle(&full), name.clone());
            }
        }
    }

    // Email addresses
    {
        let mut stmt =
            conn.prepare("SELECT ZADDRESS, ZOWNER FROM ZABCDEMAILADDRESS WHERE ZADDRESS IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let addr: String = row.get(0)?;
            let owner: i64 = row.get(1)?;
            if let Some(name) = names.get(&owner) {
                map.insert(normalize_handle(&addr), name.clone());
            }
        }
    }

    Ok(())
}

fn build_name(first: Option<&str>, last: Option<&str>, org: Option<&str>) -> Option<String> {
    match (first, last) {
        (Some(f), Some(l)) if !f.is_empty() && !l.is_empty() => {
            Some(format!("{f} {l}"))
        }
        (Some(f), _) if !f.is_empty() => Some(f.to_string()),
        (_, Some(l)) if !l.is_empty() => Some(l.to_string()),
        _ => org.filter(|o| !o.is_empty()).map(|o| o.to_string()),
    }
}
