# monofiles

<p align="center">
  <a href="https://github.com/joaooliveiratech/monofiles/releases/latest"><img src="https://img.shields.io/badge/tag-v0.1.0-7aa2f7?logo=github&style=flat-square" alt="Latest Tag"></a>
  <img src="https://img.shields.io/badge/rust-2024-ff9e64?logo=rust&style=flat-square" alt="Rust Edition 2024">
  <img src="https://img.shields.io/badge/license-MIT-9ece6a?style=flat-square" alt="MIT License">
</p>

<p align="center">
  <a href="https://github.com/joaooliveiratech/monofiles"><strong>MonoFiles v0.1.0 · joaooliveiratech/monofiles</strong></a>
</p>

**Blazing-fast, async terminal file manager inspired by [Yazi](https://github.com/sxyazi/yazi).** Written in Rust with [Ratatui](https://ratatui.rs/) and [Tokio](https://tokio.rs/), designed to match the Mono suite (`monogit`, `monostack`, `monobox`) with Tokyo Night styling, confirmation guards for every mutating action, and zero telemetry.

<p align="center">
  <img src="assets/preview.svg" alt="MonoFiles 3-column Miller layout with syntax-highlighted preview" width="100%">
</p>

---

## Documentation

- [Getting Started](docs/getting-started.md)
- [Keybindings Reference](docs/keybindings.md)
- [Configuration Guide](docs/configuration.md)

## Features

- **3-Column Miller Layout**: Parent directory, active directory, and live preview pane — automatically adapting to 2 columns or 1 column on narrow terminals.
- **Async Preview Engine**: Non-blocking directory previews, syntax-highlighted text/code previews via `syntect`, and safe metadata summaries for binary files.
- **Confirmation Safeguards**: Mandatory centered confirmation modals before every mutating action (`create`, `rename`, `paste/copy`, `paste/move`, `trash`, `permanent delete`).
- **Multi-Tab Workspace**: Open, switch, and close independent directory tabs (`t`, `1-9`, `[`, `]`, `Ctrl+w`).
- **Multi-Selection & Clipboard**: Mark files with `Space`, range-select with `v`, yank (`y`), cut (`x`), and paste (`p`) across directories and tabs.
- **Live Filter, Jump & Recursive Search**: Filter the current directory (`f`), jump to matches (`/`), or run async recursive search (`s`).
- **Sorting & Hidden Files**: Sort by name, size, modified time, or extension (`S`), reverse order, and toggle dotfiles (`.`).
- **14 Curated Themes**: Ships with Tokyo Night (default), Tokyo Night Storm, Catppuccin Mocha/Macchiato/Latte, Dracula, Nord, Gruvbox, Kanagawa, Rose Pine, Everforest, Monokai, One Dark, and Solarized Dark (`T`), with live preview and color swatches persisted to `~/.config/monofiles/config.toml` (`0600`).
- **Shell `cd` on Exit**: Supports `--cwd-file <path>` so your shell changes directory when you quit `monofiles`.
- **Security First**: Zero telemetry, no shell string execution, strict filename validation, and restrictive config permissions.

---

## Installation

### Build & Install from Source

```bash
git clone https://github.com/joaooliveiratech/monofiles.git
cd monofiles
make install-local
```

Or with Cargo:

```bash
cargo install --path .
```

---

## Usage

```bash
# Open in the current directory
monofiles

# Open in a specific directory
monofiles ~/dev

# Write the final working directory to a file on exit
monofiles --cwd-file /tmp/monofiles-cwd
```

### Shell Wrapper (`cd` on exit)

Add this function to your `~/.zshrc` or `~/.bashrc`:

```zsh
function mf() {
  local tmp="$(mktemp -t "monofiles-cwd.XXXXXX")" cwd
  monofiles "$@" --cwd-file="$tmp"
  if cwd="$(command cat -- "$tmp")" && [ -n "$cwd" ] && [ "$cwd" != "$PWD" ]; then
    builtin cd -- "$cwd"
  fi
  rm -f -- "$tmp"
}
```

Then run `mf` to browse and land directly in the directory where you quit.

---

## Keybindings (Quick Reference)

| Key | Action |
|---|---|
| `j` / `k` / `↑` / `↓` | Move cursor down / up |
| `h` / `l` / `←` / `→` | Parent directory / Enter directory or open file |
| `Enter` / `o` | Open directory or launch file in `$EDITOR` |
| `g` / `G` | Jump to top / bottom |
| `~` / `-` | Jump to home / previous directory |
| `Space` / `v` / `Ctrl+a` | Toggle selection / visual range / select all |
| `a` / `r` | Create file or dir (trailing `/`) / Rename |
| `y` / `x` / `p` | Yank (copy) / Cut (move) / Paste (with confirmation) |
| `d` / `D` | Move to Trash / Permanent delete (with confirmation) |
| `f` / `/` / `s` | Filter / Find jump / Recursive search |
| `S` / `.` | Sort menu / Toggle hidden files |
| `t` / `1-9` / `Ctrl+w` | New tab / Switch tab / Close tab |
| `T` | Switch Mono theme |
| `?` | Open shortcuts & help modal |
| `q` | Quit |

---

## License

MIT © 2026 João Oliveira
