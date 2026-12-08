<p align="center"><img src="assets/wordmark.png" alt="myterm" width="420"></p>

A fast, small, fully customizable terminal for Windows, written in Rust.
No Electron, no GPU driver dependency: winit + softbuffer CPU rendering, alacritty_terminal for VT parsing, ConPTY for the shell.

- ~2.2 MB binary, ~30 MB RAM
- Tabs in the title bar, Windows or macOS (traffic light) window buttons
- Split panes with draggable dividers
- Clickable URLs (Ctrl+click), including OSC 8 hyperlinks
- Search in scrollback (Ctrl+Shift+F), plain text or regex, smart case
- 5 built-in themes: Tokyo Night, Ubuntu, macOS, Darcula, Dracula
- i3status-style status bar: IPv6, Wi-Fi/Ethernet, battery, disk, CPU, memory, clock
- Live config reload, every keybind remappable

## Config

`%APPDATA%\myterm\config.toml` (created on first run; set `MYTERM_CONFIG` to use another file).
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
| Ctrl+Shift+F | Search scrollback: Enter/↑ older, Shift+Enter/↓ newer, Esc close; start with `/` for regex |
| Ctrl+Shift+C / V, right click | Copy / paste |
| Ctrl+click | Open URL |
| Ctrl+= / Ctrl+- / Ctrl+0 | Font size |

## Build

```
cargo build --release
```

Built with the `x86_64-pc-windows-gnullvm` toolchain (llvm-mingw); MSVC works too.
