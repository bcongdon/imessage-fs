use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(name = "imessage-fs")]
#[command(about = "Materialize a local macOS iMessage store as agent-consumable Markdown files")]
pub struct Root {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Export allowlisted conversations to Markdown under --output.
    Export(ExportArgs),
    /// List chats from chat.db to help build imessage-fs.toml allowlists.
    List(ListArgs),
}

#[derive(Debug, Parser)]
pub struct ExportArgs {
    /// Destination directory (rebuilt atomically on each run).
    #[arg(long)]
    pub output: PathBuf,

    /// Allowlist TOML config (default: alongside --output or ./imessage-fs.toml).
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// Override the default chat.db path.
    #[arg(long)]
    pub db: Option<PathBuf>,

    /// Override the AddressBook Sources directory.
    #[arg(long = "address-book")]
    pub address_book: Option<PathBuf>,

    /// Only export messages on or after this date (YYYY-MM-DD). Top-level and
    /// per-conversation `since` in the config may also apply; the latest date wins.
    #[arg(long)]
    pub since: Option<chrono::NaiveDate>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum ListScope {
    /// Chats with the most recent message activity, ordered by recency.
    Recent,
    /// Every chat that has at least one message in chat_message_join.
    All,
    /// Chats whose last message is within --within-days (see --within-days).
    Active,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
pub enum ListFormat {
    /// Human-readable columns.
    Table,
    /// Copy-paste `[[conversation]]` TOML snippets.
    Toml,
    /// JSON array for scripts.
    Json,
}

#[derive(Debug, Parser)]
pub struct ListArgs {
    /// Override the default chat.db path.
    #[arg(long)]
    pub db: Option<PathBuf>,

    #[arg(long, value_enum, default_value_t = ListScope::Recent)]
    pub scope: ListScope,

    /// For `recent` / `active`: max chats (default 50). For `all`: safety cap (default 10000).
    #[arg(long)]
    pub limit: Option<u32>,

    /// With `--scope active`: only chats whose last message is within this many days.
    #[arg(long, default_value_t = 7)]
    pub within_days: u32,

    #[arg(long, value_enum, default_value_t = ListFormat::Table)]
    pub format: ListFormat,

    /// Override the AddressBook Sources directory (for resolved names in output).
    #[arg(long = "address-book")]
    pub address_book: Option<PathBuf>,

    /// Only use messages on or after this date when computing each chat's last activity.
    #[arg(long)]
    pub since: Option<chrono::NaiveDate>,
}

impl ListScope {
    pub fn default_limit(self) -> u32 {
        match self {
            ListScope::Recent | ListScope::Active => 50,
            ListScope::All => 10_000,
        }
    }
}

impl std::fmt::Display for ListScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ListScope::Recent => write!(f, "recent"),
            ListScope::All => write!(f, "all"),
            ListScope::Active => write!(f, "active"),
        }
    }
}
