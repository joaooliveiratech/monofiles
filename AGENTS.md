# Agent Guidance — monofiles

Read `RULES.md` and `../RULES.md` before modifying this repository.

## Architecture

```
src/
├── main.rs                 # CLI args (--cwd-file, path), wiring, terminal lifecycle
├── lib.rs                  # Public module exports for tests
├── domain/                 # Pure entities, errors, and port traits (no TUI/OS deps)
│   ├── mod.rs
│   ├── entry.rs            # FileEntry, EntryKind, SortMode, PreviewContent, Clipboard
│   ├── config.rs           # AppConfig
│   ├── error.rs            # DomainError
│   └── ports.rs            # FsPort, ConfigPort
├── usecase/                # Orchestration & path validation (no TUI deps)
│   ├── mod.rs
│   └── manager.rs          # FileManagerService (sorting, filtering, safe mutations)
└── adapters/
    ├── mod.rs
    ├── config/             # TOML persistence at ~/.config/monofiles/config.toml (0600)
    ├── fs/                 # Async tokio filesystem + syntect preview + safe Command opener
    └── tui/                # Ratatui + Crossterm async TUI, themes, Miller columns, modals.rs
```

## Non-Negotiables

1. All mutating filesystem operations require a confirmation modal.
2. Zero blocking IO in the TUI update/render loop.
3. Zero shell strings when spawning external commands.
4. Keep `?` help shortcut and `vX.Y.Z` version badge in the footer.
5. After changes, run `cargo test`, `cargo clippy --all-targets -- -D warnings`, and `make install-local`.
