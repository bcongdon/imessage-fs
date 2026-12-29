# imessage-fs

Rust CLI that exports **allowlisted** macOS iMessage conversations to monthly Markdown files (for local tooling, agents, or private archives). Everything is opt-in via config; the tool does not export chats you have not named in the allowlist.

## Setup

```bash
cp imessage-fs.toml.example imessage-fs.toml
# Edit imessage-fs.toml — use `imessage-fs list` to discover chats (see --help).
cargo run -- export --output ./out --config ./imessage-fs.toml
```

`imessage-fs.toml` is **gitignored** so you do not accidentally commit real handles or conversation choices. Only `imessage-fs.toml.example` ships in the repo.

## Export timestamps

Each generated Markdown file gets **mtime** set to the last message in that file and **atime** to the first (via `utimens`-style APIs). POSIX `ctime` (inode change time) cannot be set to an arbitrary value; macOS “Date Created” / birth time is also not adjusted. Note that opening or reading a file on some systems can refresh **atime**.

## Privacy

- Never commit `chat.db`, WAL files, AddressBook `.abcddb` copies, or export trees that contain real messages. See `.gitignore` for patterns this repo ignores by default.

## License

MIT — see [LICENSE](LICENSE).
