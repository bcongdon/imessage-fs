<p align="center">
  <img src="docs/drawer.webp" width="160" alt="A file drawer with a speech bubble filed among the cards">
</p>

<h1 align="center">imessage-fs</h1>

<p align="center"><b>iMessage as a folder of Markdown.</b></p>

A local Rust CLI that exports **allowlisted** macOS iMessage and SMS conversations into monthly Markdown files with YAML frontmatter.

Designed for coding agents, local search (`rg`), and private archives. It reads macOS Messages (`chat.db`) and Contacts (`AddressBook`) **read-only**, never talks to any network service, and only exports conversations explicitly listed in your config.

## What it does

- **Opt-in allowlist:** Nothing is exported unless matched by a `[[conversation]]` entry in `imessage-fs.toml`. Unlisted chats are skipped while streaming `chat.db`.
- **Chat discovery:** `imessage-fs list` inspects recent, active, or all chats and can emit copy-pasteable TOML snippets or JSON.
- **Contact resolution:** Resolves phone numbers and email handles to names using macOS AddressBook (with last-10-digit phone matching), with per-conversation `members` overrides when you want custom labels.
- **Multi-chat merging:** If one allowlist entry matches multiple threads (for example, a phone-number iMessage thread and an email or SMS thread with the same person), messages are merged into one conversation directory, deduped by GUID, and sorted chronologically.
- **Rich Markdown rendering:** Preserves tapback reactions (grouped by emoji, honoring removals), inline reply previews, `[unsent]` markers, and attachment hints (`[image]`, `[2 images, attachment]`) without copying media binaries.
- **Atomic exports & message timestamps:** Builds into a staging directory and swaps it into place so removed chats or stale files disappear cleanly. Each Markdown file's `mtime` is set to its last message and `atime` to its first.

## Requirements

- **macOS** with Messages (`~/Library/Messages/chat.db`)
- **Full Disk Access** granted to your terminal app in *System Settings → Privacy & Security → Full Disk Access* (required by macOS to read `chat.db` and AddressBook)
- **Rust toolchain** (`cargo`, Rust 2024 edition)

## Build & install

```sh
git clone https://github.com/bcongdon/imessage-fs && cd imessage-fs
cargo build --release
```

The binary is `target/release/imessage-fs`, or install it onto your `PATH`:

```sh
cargo install --path .
```

## Quickstart

1. Discover chats and generate starter allowlist blocks:

```sh
imessage-fs list --format toml --limit 25
```

2. Create your local config (`imessage-fs.toml` is gitignored):

```sh
cp imessage-fs.toml.example imessage-fs.toml
# Edit imessage-fs.toml with the conversations you want to export
```

3. Run an export:

```sh
imessage-fs export --output ./out --config ./imessage-fs.toml
```

## Configuration (`imessage-fs.toml`)

```toml
# Display name for your own messages (optional; defaults to "Me")
me = "Alex"

# Optional default lower date bound for all conversations (YYYY-MM-DD, local time)
since = "2024-01-01"

# 1:1 DM matched by any of the person's handles (phone numbers match on last 10 digits)
[[conversation]]
name = "Sam"
handles = ["+15555550100", "sam@example.com"]

# Group chat matched by chat_identifier or display_name
[[conversation]]
name = "Book Club"
chat_identifiers = ["chat123456789"]
# Optional per-conversation lower bound (stacks with top-level `since` and `--since`; latest wins)
since = "2025-01-01"
# Optional handle -> display name overrides (take precedence over AddressBook)
members = { "+15550001111" = "Riley", "+15550002222" = "Jordan" }
```

Handle matching (`handles = [...]`) applies only to 1:1 DMs (`chat.style == 45`, with identifier/participant fallback for minimal databases), so group chats that include an allowlisted contact are never folded into their DM export. Use `chat_identifiers` to opt in to group chats.

If `--config` is omitted on `export`, `imessage-fs` looks for `imessage-fs.toml` next to `--output`, then in the current working directory.

## CLI reference

### `imessage-fs list`

List chats ordered by most recent message activity to help build your allowlist.

| Flag | Default | Description |
|------|---------|-------------|
| `--scope <SCOPE>` | `recent` | `recent` (most recently active), `active` (within `--within-days`), or `all` (every chat with messages) |
| `--limit <N>` | `50` (`10000` for `all`) | Maximum number of chats to print |
| `--within-days <N>` | `7` | Activity window in days when `--scope active` is set |
| `--format <FMT>` | `table` | Output format: `table`, `toml` (copy-paste `[[conversation]]` blocks), or `json` |
| `--since <YYYY-MM-DD>` | — | Only consider messages on/after this local date when computing last activity |
| `--db <FILE>` | `~/Library/Messages/chat.db` | Override the Messages SQLite database path |
| `--address-book <DIR>` | `~/Library/Application Support/AddressBook/Sources` | Override the AddressBook `Sources` directory |

### `imessage-fs export`

Export allowlisted conversations to monthly Markdown files.

| Flag | Default | Description |
|------|---------|-------------|
| `--output <DIR>` | *(required)* | Destination directory (rebuilt atomically on each run) |
| `--config <FILE>` | `<output-parent>/imessage-fs.toml` or `./imessage-fs.toml` | Path to the allowlist TOML config |
| `--since <YYYY-MM-DD>` | — | Only export messages on/after this local date (stacks with config `since`; latest wins) |
| `--db <FILE>` | `~/Library/Messages/chat.db` | Override the Messages SQLite database path |
| `--address-book <DIR>` | `~/Library/Application Support/AddressBook/Sources` | Override the AddressBook `Sources` directory |

## Output format

```text
<output>/
  README.md
  conversations/
    sam/
      2023-08.md
      2023-09.md
    book-club/
      2024-06.md
```

Each monthly file contains YAML frontmatter followed by messages grouped under local calendar day headings:

```markdown
---
conversation: Sam
kind: direct
service: iMessage
month: 2023-08
participants:
  - name: Sam
    handle: "+15555550100"
  - name: Alex
    handle: me
message_count: 4
date_range: 2023-08-02 .. 2023-08-02
---

## 2023-08-02 (Wed)

[09:14] Sam: Can you review the draft spreadsheet by 3pm? [image]
[09:20] Alex: Yes — I'll send notes before then.
  ↳ react: Sam 👍
[09:21] Sam: Perfect, thanks.
  ↳ re: "Yes — I'll send notes before then."
[18:55] Alex: [unsent]
```

### File timestamps

Each generated Markdown file gets **mtime** set to the last message in that file and **atime** to the first (`README.md` spans all exported messages). POSIX `ctime` and macOS birth time are not modified, and reading a file on some systems may refresh `atime`.

## Agent skill

[`skills/imessage-fs/SKILL.md`](skills/imessage-fs/SKILL.md) teaches coding agents how to discover chats, configure an allowlist, run exports, and search exported Markdown transcripts.

```sh
# Claude Code
mkdir -p ~/.claude/skills && ln -s "$PWD/skills/imessage-fs" ~/.claude/skills/imessage-fs
# Codex
mkdir -p ~/.agents/skills && ln -s "$PWD/skills/imessage-fs" ~/.agents/skills/imessage-fs
```

## Privacy

- Never commit `imessage-fs.toml`, `chat.db`/WAL files, AddressBook `.abcddb` copies, or exported Markdown directories to a public repository. `.gitignore` ignores these by default.
- `imessage-fs` opens Messages and AddressBook databases read-only (`?immutable=1` for AddressBook) and never modifies them or sends messages.

## Development

```sh
cargo test
cargo fmt --check
```

## License

MIT — see [LICENSE](LICENSE).
