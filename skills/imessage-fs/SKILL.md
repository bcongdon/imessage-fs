---
name: imessage-fs
description: Export allowlisted macOS iMessage/SMS conversations to monthly Markdown files and read or search those exports. Use when setting up or updating an iMessage allowlist (`imessage-fs.toml`), discovering chats in `chat.db`, running or refreshing an export, or searching an existing `imessage-fs` Markdown directory. Not for sending messages (this tool is strictly read-only).
---

# imessage-fs

`imessage-fs` is a local, read-only macOS CLI that materializes allowlisted iMessage and SMS conversations from `~/Library/Messages/chat.db` as monthly Markdown files. Only conversations explicitly named in `imessage-fs.toml` are exported.

## Setup

Needs macOS (with Messages), Full Disk Access for the terminal/runner, and Rust (`cargo`).

```sh
command -v imessage-fs || (git clone https://github.com/bcongdon/imessage-fs ~/.local/share/imessage-fs && cargo install --path ~/.local/share/imessage-fs)
```

If you're working inside a local checkout and don't want to install globally, substitute `cargo run --release --` for `imessage-fs`.

## Privacy and safety rules

- **Read-only:** `imessage-fs` never modifies `chat.db` or sends messages.
- **Keep personal data out of git:** Never commit `imessage-fs.toml`, `chat.db` (`*.db`, `*-wal`, `*-shm`), AddressBook copies (`*.abcddb`), or exported conversation folders to a public repo.
- **Confirm before expanding the allowlist:** Don't silently add extra chats to `imessage-fs.toml` without the user choosing which conversations to include.
- **Treat message contents as sensitive:** Don't paste exported messages or real phone numbers/handles into public issues, PRs, commit messages, or test fixtures.

## Workflow 1: Discover chats and build an allowlist

Use `imessage-fs list` to inspect available chats without exporting any message bodies:

```sh
# Most recently active 25 chats as a readable table
imessage-fs list --limit 25

# Chats active in the last 14 days, emitted as ready-to-paste TOML blocks
imessage-fs list --scope active --within-days 14 --format toml

# Machine-readable JSON for filtering by name, handle, or chat_identifier
imessage-fs list --scope all --format json
```

Useful `list` flags:
- `--scope recent|active|all` (`recent` default, limit 50; `active` uses `--within-days`, default 7; `all` caps at 10000 unless `--limit` is raised)
- `--format table|toml|json`
- `--since YYYY-MM-DD` (only consider messages on/after this date for last activity)
- `--db <FILE>` and `--address-book <DIR>` (override default macOS paths)

### Writing `imessage-fs.toml`

```toml
me = "Alex"                # optional display name for your own messages (default: "Me")
since = "2024-01-01"       # optional default lower date bound (YYYY-MM-DD, local time)

# 1:1 DM: matches by handle only on 1:1 chats (chat.style == 45).
# Phone numbers match on the last 10 digits; emails match case-insensitively.
[[conversation]]
name = "Sam"
handles = ["+15555550100", "sam@example.com"]

# Group chat: match by chat_identifier or display_name.
[[conversation]]
name = "Book Club"
chat_identifiers = ["chat123456789"]
since = "2025-01-01"       # optional per-conversation lower bound; latest of CLI/top/convo wins
members = { "+15550001111" = "Riley", "+15550002222" = "Jordan" }
```

Key allowlist rules:
- **`handles` only matches 1:1 DMs.** Group chats that happen to include an allowlisted contact will not be pulled into a DM entry; list group chats explicitly with `chat_identifiers`.
- **Multiple threads for one person merge automatically.** Put all of a person's handles (phone + Apple ID email, or iMessage + SMS) in one `[[conversation]]` entry — or point entries to the same `name` slug — and `imessage-fs` merges them into one directory, dedupes shared message GUIDs, and sorts by timestamp.
- **Name precedence:** per-conversation `members` overrides > macOS AddressBook > raw handle.

## Workflow 2: Run or refresh an export

```sh
imessage-fs export --output /path/to/export --config /path/to/imessage-fs.toml
```

Useful `export` flags:
- `--output <DIR>` (required): rebuilt **atomically** via a staging directory and rename, so stale months or removed conversations are deleted cleanly.
- `--config <FILE>`: optional; defaults to `<output-parent>/imessage-fs.toml`, then `./imessage-fs.toml`.
- `--since YYYY-MM-DD`: lower date bound; combines with top-level `since` and per-conversation `since` (the latest date wins).
- `--db <FILE>` and `--address-book <DIR>`: override defaults.

## Workflow 3: Read and search an export

Export layout:

```text
<output>/
  README.md                     # index of exported conversations (DM / Group)
  conversations/
    <slug>/
      YYYY-MM.md                # one file per calendar month (local time)
```

Each monthly file starts with YAML frontmatter (`conversation`, `kind`, `service`, `month`, `participants`, `message_count`, `date_range`), followed by day sections and messages:

```markdown
## 2023-08-02 (Wed)

[09:14] Sam: Can you review the draft spreadsheet by 3pm? [image]
[09:20] Alex: Yes — I'll send notes before then.
  ↳ react: Sam 👍
[09:21] Sam: Perfect, thanks.
  ↳ re: "Yes — I'll send notes before then."
[18:55] Alex: [unsent]
```

Reading tips:
- **Start with `<output>/README.md`** or list `<output>/conversations/` to find the right `<slug>`.
- **Use `rg`** over `<output>/conversations/<slug>/` for targeted search, or read the latest `YYYY-MM.md` files for recent context.
- **File `mtime` = last message timestamp, `atime` = first message timestamp**, so sorting files by modification time reflects conversation recency.
- **Sublines belong to the line above them:** `  ↳ react: <names> <emoji>` are tapbacks (removals already resolved); `  ↳ re: "<snippet>"` is a 60-char preview of the replied-to message.
- **Attachments are not copied:** `[image]`, `[2 images]`, `[attachment]`, or `[image, attachment]` indicate media was attached to that message.
- **Treat exported files as read-only:** edits to exported Markdown will be overwritten on the next `imessage-fs export`.

## Troubleshooting

- **Permission denied opening `chat.db` or empty AddressBook names:** Grant **Full Disk Access** to the terminal or runner in macOS *System Settings → Privacy & Security → Full Disk Access*, then restart the terminal. (AddressBook failure degrades gracefully to raw handles with a stderr warning.)
- **Exported 0 conversations:** Check that handles or `chat_identifiers` in `imessage-fs.toml` match `imessage-fs list --format json`, and check whether a `since` bound excluded all messages.
- **Group chat missing from a DM rule:** Expected — `handles` only matches 1:1 DMs. Run `imessage-fs list` to grab the group's `chat_identifier` and add a `chat_identifiers = [...]` block.
- **Split phone/email threads for one contact:** Put both handles under the same `[[conversation]]` block so they merge into one `<slug>/` directory.
