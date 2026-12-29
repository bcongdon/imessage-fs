pub mod cli;
pub mod config;
pub mod export;
pub(crate) mod file_times;
pub mod list;
pub mod model;
pub mod names;
pub mod store;

use std::path::PathBuf;

use anyhow::{Context, Result};
use cli::ExportArgs;

use export::Exporter;

pub fn run_export(args: ExportArgs) -> Result<()> {
    // Locate config
    let config_path = args
        .config
        .clone()
        .or_else(|| {
            args.output
                .parent()
                .map(|p| p.join("imessage-fs.toml"))
                .filter(|p| p.exists())
        })
        .or_else(|| {
            let local = PathBuf::from("imessage-fs.toml");
            if local.exists() { Some(local) } else { None }
        });

    let config = match config_path {
        Some(ref path) => config::Config::from_file(path)
            .with_context(|| format!("failed to load config from {}", path.display()))?,
        None => {
            anyhow::bail!(
                "no config found; pass --config or place imessage-fs.toml alongside --output"
            )
        }
    };

    // Build name resolver with all per-conversation member overrides merged in
    let mut all_overrides = std::collections::HashMap::new();
    for spec in &config.conversations {
        for (handle, name) in &spec.members {
            all_overrides.insert(handle.clone(), name.clone());
        }
    }
    let names = names::NameResolver::build(args.address_book.as_deref(), &all_overrides);

    // Collect conversations and guid→snippet map (single streaming pass)
    let db_store = store::Store::open(args.db.as_deref())?;
    let (conversations, guid_text) = db_store
        .collect(&config, &names, args.since)
        .context("failed to collect conversations")?;

    if conversations.is_empty() {
        eprintln!("Warning: no conversations matched the allowlist; output will be empty.");
    }

    // Export atomically
    let exporter = Exporter::new(args.output);
    exporter
        .export(&conversations, &guid_text)
        .context("failed to export conversations")?;

    eprintln!("Exported {} conversation(s).", conversations.len());

    Ok(())
}

pub fn run_list(args: cli::ListArgs) -> Result<()> {
    list::run_list(args)
}
