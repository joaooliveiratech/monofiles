# Getting Started

## Build & Install

```bash
make install-local
```

This compiles the release binary and installs `monofiles` to `~/.local/bin/monofiles` and `~/.cargo/bin/monofiles`.

## Shell Integration (`cd` on exit)

To change your shell's working directory to the directory you were viewing when quitting `monofiles`, add this wrapper to `~/.zshrc` or `~/.bashrc`:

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
