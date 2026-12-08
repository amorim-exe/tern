<p align="center"><img src="assets/wordmark.png" alt="Tern" width="420"></p>

A fast, small, fully customizable terminal for Windows and Linux, written in Rust.
No Electron, no GPU driver dependency: winit + softbuffer CPU rendering, alacritty_terminal for VT parsing, ConPTY / openpty for the shell.

- ~2.2 MB binary, ~30 MB RAM
- Tabs in the title bar, Windows or macOS (traffic light) window buttons
- Split panes with draggable dividers; new tabs and splits open in the current directory (PowerShell reports it automatically, Linux shells need no setup)
- Mouse reporting for htop, vim, tmux and friends (hold Shift to select text instead); double click selects a word, triple click a line
- Italic text (synthetic, works with any font)
- Clickable URLs (Ctrl+click), including OSC 8 hyperlinks
- Search in scrollback (Ctrl+Shift+F), plain text or regex, smart case
- Command palette (Ctrl+Shift+P): fuzzy-search every action and theme
- Settings screen (gear in the status bar, or Ctrl+,): theme, background opacity, font, cursor, padding and more, saved to config.toml with your comments kept
- Background opacity: text stays solid (Windows, X11 and Wayland; Linux needs a compositing desktop)
- 5 built-in themes: Tokyo Night, Ubuntu, macOS, Darcula, Dracula
- i3status-style status bar: IPv6, Wi-Fi/Ethernet, battery, disk, CPU, memory, clock
- Claude Code token usage in the status bar while `claude` runs in a pane (input, output, cache, context)
- Bell: dot on the tab that rang and a taskbar flash when the window is in the background (handy with Claude Code's terminal bell notifications), optional sound
- Live config reload, every keybind remappable
- Windows 10/11 and Linux (X11 and Wayland)

## Install

Download from [Releases](https://github.com/amorim-exe/tern/releases):

| System | File |
| --- | --- |
| Windows | `tern-<ver>-windows-x64-setup.exe`: per-user install (no admin), optional PATH entry, desktop icon and "Open Tern here" in Explorer. Or the `-portable.zip`. |
| Debian / Ubuntu | `sudo apt install ./tern_<ver>_amd64.deb` |
| Other Linux | `tar xzf tern-<ver>-linux-x86_64.tar.gz && ./tern-<ver>-linux-x86_64/install.sh` (to `~/.local`; `sudo ... --system` for `/usr/local`, `--uninstall` to remove) |

Command line: `tern [--cwd DIR]`, `tern --version`.

## Config

`%APPDATA%\tern\config.toml` on Windows, `~/.config/tern/config.toml` on Linux (created on first run; set `TERN_CONFIG` to use another file).
Saved changes apply immediately. See [config.default.toml](config.default.toml) for every option.

```toml
[theme]
preset = "dracula"        # tokyo-night | ubuntu | macos | darcula | dracula
accent = "#ff79c6"        # override any color of the preset
window_buttons = "macos"  # windows | macos

[window]
startup_actions = ["split_right"]
```

## Default keys

| Keys | Action |
| --- | --- |
| Ctrl+Shift+T | New tab |
| Ctrl+Shift+D / Ctrl+Shift+E | Split right / split down |
| Ctrl+Shift+W | Close pane (last pane closes the tab) |
| Alt+Arrows | Move focus between panes |
| Ctrl+Tab, Ctrl+Shift+Tab, Alt+1..9 | Switch tabs |
| Ctrl+Alt+T | Cycle themes |
| Ctrl+Shift+P | Command palette |
| Ctrl+, | Settings |
| Ctrl+Shift+F | Search scrollback: Enter/↑ older, Shift+Enter/↓ newer, Esc close; start with `/` for regex |
| Ctrl+Shift+C / V, right click | Copy / paste |
| Ctrl+click | Open URL |
| Ctrl+= / Ctrl+- / Ctrl+0 | Font size |

## Build

```
cargo build --release
```

Built with the `x86_64-pc-windows-gnullvm` toolchain (llvm-mingw); MSVC works too (needs LLVM for `llvm-rc`).
Installers: `packaging\windows\build-installer.ps1` (Inno Setup 6) locally, or run the `release` GitHub Action for Windows + Linux packages (push a `v*` tag to publish a release).
