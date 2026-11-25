# monofiles Rules

Project rules for `monofiles`, aligned with the workspace-level `../RULES.md`.

## Security
- Zero telemetry, analytics, tracking, crash reporting, or hidden data collection.
- Every mutating filesystem action (create, rename, copy/paste, move/paste, move to trash, permanent delete) must pass through an explicit confirmation modal before executing.
- Spawn external tools (`$EDITOR`, system opener) using `std::process::Command::new` with discrete arguments only. Never invoke a shell string.
- Validate all external paths, filenames, and targets before use (reject null bytes, path traversal in single-segment names, and overwriting non-empty targets without confirmation).
- Store local configuration (`~/.config/monofiles/config.toml`) with `0600` permissions on Unix.

## UX
- Keep the primary Miller-column file manager in the first viewport — no landing page.
- Responsive panels: 3-column Miller layout (Parent | Current | Preview) on wide terminals, 2-column on medium terminals, 1-column on narrow terminals without overlapping text.
- Match the Mono visual language (Tokyo Night default + Dracula, Nord, Gruvbox, Monokai, One Dark).
- Always show `?` in the footer for the help/shortcuts modal.
- Always show the current version (`v0.1.0`) in the bottom-right corner of the footer.

## Architecture
- Clean Architecture: `adapters -> usecase -> domain`. Dependencies point inward only.
- `src/domain/` has zero TUI, OS, or transport imports.
- `src/usecase/` orchestrates over domain traits and has zero TUI imports.
- Never perform blocking IO inside the TUI event/render loop; dispatch async tasks over channels.

## Build & Verification
- After modifications, run `cargo test`, `cargo clippy --all-targets -- -D warnings`, and `make build && make install-local`.
- Follow Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`).
