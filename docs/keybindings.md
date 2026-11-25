# Keybindings Reference

## Navigation
| Key | Action |
|---|---|
| `j` / `↓` | Move down |
| `k` / `↑` | Move up |
| `h` / `←` | Go to parent directory |
| `l` / `→` / `Enter` | Enter directory or open file in `$EDITOR` |
| `g` / `Home` | Jump to first entry |
| `G` / `End` | Jump to last entry |
| `Ctrl+d` / `PgDn` | Page down |
| `Ctrl+u` / `PgUp` | Page up |
| `J` / `K` | Scroll preview down / up |
| `~` | Jump to home directory |
| `-` | Jump to previous directory |

## Selection & Clipboard
| Key | Action |
|---|---|
| `Space` | Toggle selection on current entry |
| `v` | Toggle visual selection mode |
| `Ctrl+a` | Select all visible entries |
| `Esc` | Clear selection, visual mode, or active filter |
| `y` | Yank (copy) selected or current entry |
| `x` | Cut selected or current entry |
| `p` | Paste clipboard into current directory (confirmation modal) |

## File Operations (All Guarded by Confirmation Modals)
| Key | Action |
|---|---|
| `a` | Create new file (or directory if name ends with `/`) |
| `r` | Rename current entry |
| `d` | Move selected/current entries to OS Trash |
| `D` | Permanently delete selected/current entries |
| `o` | Open current file in `$EDITOR` |

## Search, Filter & Sort
| Key | Action |
|---|---|
| `f` | Live filter current directory |
| `/` | Find & jump to matching entry in current directory |
| `s` | Async recursive search from current directory |
| `S` | Open sort menu (Name, Size, Modified, Extension, Reverse, Dirs first) |
| `.` | Toggle hidden files (dotfiles) |
| `R` | Refresh current directory |

## Tabs & UI
| Key | Action |
|---|---|
| `t` | Open new tab in current directory |
| `1`-`9` | Switch to tab N |
| `[` / `]` | Previous / next tab |
| `Ctrl+w` | Close current tab |
| `T` | Open theme selector (14 Mono themes) |
| `?` | Toggle shortcuts & help modal |
| `q` | Quit |
