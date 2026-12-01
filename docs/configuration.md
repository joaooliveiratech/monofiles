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
mouse = true
icons = "unicode" # "unicode" | "nerd" | "ascii"

[[bookmarks]]
name = "dev"
path = "/Users/you/dev"
```

## Available Themes (14)

- `Tokyo Night` (default)
- `Tokyo Night Storm`
- `Catppuccin Mocha`
- `Catppuccin Macchiato`
- `Dracula`
- `Nord`
- `Gruvbox`
- `Kanagawa`
- `Rose Pine`
- `Everforest`
- `Monokai`
- `One Dark`
- `Solarized Dark`
- `Catppuccin Latte` (light)

You can switch themes interactively inside the TUI by pressing `T`; your choice is persisted automatically.
