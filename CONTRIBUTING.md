# Contributing to monofiles

Thank you for your interest in contributing to `monofiles`!

## Development Setup

Requirements:
- Rust 1.85+ (edition 2024)

```bash
git clone https://github.com/joaooliveiratech/monofiles.git
cd monofiles
cargo test
cargo run
```

## Conventions

- Follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `chore:`).
- Keep `src/domain/` free of TUI and OS dependencies.
- Keep every mutating filesystem action behind a confirmation modal.
- Run `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` before opening a pull request.
