# imessage-fs

Rust CLI that exports **allowlisted** macOS iMessage conversations to monthly Markdown files (for local tooling, agents, or private archives). Everything is opt-in via config; the tool does not export chats you have not named in the allowlist.

## Setup

```bash
cp imessage-fs.toml.example imessage-fs.toml
# Edit imessage-fs.toml — use `imessage-fs list` to discover chats (see --help).
cargo run -- export --output ./out --config ./imessage-fs.toml
```

`imessage-fs.toml` is **gitignored** so you do not accidentally commit real handles or conversation choices. Only `imessage-fs.toml.example` ships in the repo.

## Privacy

- Never commit `chat.db`, WAL files, AddressBook `.abcddb` copies, or export trees that contain real messages. See `.gitignore` for patterns this repo ignores by default.

## License

MIT — see [LICENSE](LICENSE).
