# Configuration Guide

`monofiles` stores user preferences at `~/.config/monofiles/config.toml` with `0600` file permissions on Unix.

## Example `config.toml`

```toml
theme = "Tokyo Night"
show_hidden = false
sort_field = "name"
sort_reverse = false
dirs_first = true
editor = "nvim"
```

## Available Themes

- `Tokyo Night` (default)
- `Dracula`
- `Nord`
- `Gruvbox`
- `Monokai`
- `One Dark`

You can switch themes interactively inside the TUI by pressing `T`; your choice is persisted automatically.
