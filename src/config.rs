use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

pub const DEFAULT_CONFIG: &str = include_str!("../config.default.toml");

#[derive(Deserialize, Clone)]
pub struct Config {
    pub window: WindowCfg,
    pub font: FontCfg,
    pub terminal: TerminalCfg,
    pub cursor: CursorCfg,
    pub status_bar: StatusBarCfg,
    pub panes: PanesCfg,
    pub bell: BellCfg,
    pub theme: ThemeSel,
    pub keybinds: HashMap<String, String>,
}

#[derive(Deserialize, Clone)]
pub struct WindowCfg {
    pub width: u32,
    pub height: u32,
    pub padding: u32,
    pub custom_titlebar: bool,
    pub tab_bar: bool,
    pub tab_width: u32,
    pub startup_actions: Vec<String>,
    /// Background opacity, 0.3..=1.0 (text stays solid).
    pub opacity: f32,
}

#[derive(Deserialize, Clone, PartialEq)]
pub struct FontCfg {
    pub path: String,
    pub bold_path: Option<String>,
    pub fallback: Vec<String>,
    pub size: f32,
    pub line_height: f32,
}

#[derive(Deserialize, Clone)]
pub struct TerminalCfg {
    pub shell: String,
    pub args: Vec<String>,
    pub scrollback: usize,
    pub inherit_cwd: bool,
    pub shell_integration: bool,
}

#[derive(Deserialize, Clone)]
pub struct PanesCfg {
    pub dim_inactive: bool,
}

#[derive(Deserialize, Clone)]
pub struct BellCfg {
    pub tab_marker: bool,
    pub attention: bool,
    pub sound: bool,
}

#[derive(Deserialize, Clone)]
pub struct StatusBarCfg {
    pub enabled: bool,
    pub interval_ms: u64,
    pub align: String,
    pub items: Vec<String>,
    pub disk: String,
    pub time_format: String,
}

#[derive(Deserialize, Clone)]
pub struct CursorCfg {
    pub style: String,
}

#[derive(Deserialize, Clone)]
pub struct ThemeCfg {
    pub background: String,
    pub foreground: String,
    pub cursor: String,
    pub accent: String,
    pub selection: String,
    pub tab_bar_bg: String,
    pub tab_active_bg: String,
    pub tab_active_fg: String,
    pub tab_inactive_fg: String,
    pub window_buttons: String,
    pub ansi: Vec<String>,
}

/// `[theme]` in config.toml: a preset name plus optional per-color overrides.
#[derive(Deserialize, Clone, PartialEq)]
pub struct ThemeSel {
    pub preset: String,
    #[serde(flatten)]
    pub overrides: toml::Table,
}

/// Built-in theme presets (name, TOML).
pub const PRESETS: &[(&str, &str)] = &[
    ("tokyo-night", include_str!("../themes/tokyo-night.toml")),
    ("ubuntu", include_str!("../themes/ubuntu.toml")),
    ("macos", include_str!("../themes/macos.toml")),
    ("darcula", include_str!("../themes/darcula.toml")),
    ("dracula", include_str!("../themes/dracula.toml")),
];

/// Theme with colors parsed to 0x00RRGGBB.
#[derive(Clone)]
pub struct Theme {
    pub name: String,
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub accent: u32,
    pub selection: u32,
    pub tab_bar_bg: u32,
    pub tab_active_bg: u32,
    pub tab_active_fg: u32,
    pub tab_inactive_fg: u32,
    /// Draw macOS-style traffic-light buttons on the left.
    pub mac_buttons: bool,
    pub ansi: [u32; 16],
}

impl ThemeSel {
    /// Build the theme: preset colors, then the user's overrides on top.
    pub fn resolve(&self, preset: &str) -> Result<Theme, String> {
        let (name, text) = PRESETS
            .iter()
            .find(|(n, _)| *n == preset)
            .ok_or_else(|| {
                let names: Vec<&str> = PRESETS.iter().map(|(n, _)| *n).collect();
                format!("unknown theme '{preset}' (have: {})", names.join(", "))
            })?;
        let mut table: toml::Table = toml::from_str(text).expect("built-in theme is valid");
        merge(&mut table, self.overrides.clone());
        let cfg: ThemeCfg = toml::Value::Table(table).try_into().map_err(|e| format!("theme: {e}"))?;
        let mut theme = Theme::from_cfg(&cfg)?;
        theme.name = name.to_string();
        Ok(theme)
    }
}

pub fn parse_hex(s: &str) -> Result<u32, String> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("bad color '{s}', expected #rrggbb"));
    }
    u32::from_str_radix(h, 16).map_err(|_| format!("bad color '{s}'"))
}

impl Theme {
    pub fn from_cfg(t: &ThemeCfg) -> Result<Theme, String> {
        if t.ansi.len() != 16 {
            return Err("theme.ansi needs exactly 16 colors".into());
        }
        let mut ansi = [0u32; 16];
        for (i, c) in t.ansi.iter().enumerate() {
            ansi[i] = parse_hex(c)?;
        }
        Ok(Theme {
            name: String::new(),
            bg: parse_hex(&t.background)?,
            fg: parse_hex(&t.foreground)?,
            cursor: parse_hex(&t.cursor)?,
            accent: parse_hex(&t.accent)?,
            mac_buttons: t.window_buttons == "macos",
            selection: parse_hex(&t.selection)?,
            tab_bar_bg: parse_hex(&t.tab_bar_bg)?,
            tab_active_bg: parse_hex(&t.tab_active_bg)?,
            tab_active_fg: parse_hex(&t.tab_active_fg)?,
            tab_inactive_fg: parse_hex(&t.tab_inactive_fg)?,
            ansi,
        })
    }

    /// xterm 256-color palette, first 16 from the theme.
    pub fn indexed(&self, i: u8) -> u32 {
        let i = i as u32;
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let lvl = |v: u32| if v == 0 { 0 } else { 55 + v * 40 };
                (lvl(i / 36) << 16) | (lvl((i / 6) % 6) << 8) | lvl(i % 6)
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                (v << 16) | (v << 8) | v
            }
        }
    }
}

/// `TERN_CONFIG` points at another config file (portable setups, testing).
/// Windows: %APPDATA%\tern\config.toml. Unix: $XDG_CONFIG_HOME/tern or ~/.config/tern.
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("TERN_CONFIG") {
        return PathBuf::from(p);
    }
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("tern").join("config.toml")
}

/// Home directory: where new shells start by default.
pub fn home_dir() -> Option<PathBuf> {
    let k = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl TerminalCfg {
    /// Shell program and arguments, resolving `shell = "auto"` per platform.
    pub fn command(&self) -> (String, Vec<String>) {
        let (shell, mut args) = if self.shell != "auto" && !self.shell.is_empty() {
            (self.shell.clone(), self.args.clone())
        } else if cfg!(windows) {
            let args = if self.args.is_empty() { vec!["-NoLogo".to_string()] } else { self.args.clone() };
            ("powershell.exe".into(), args)
        } else {
            let sh = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
            (sh, self.args.clone())
        };
        if self.shell_integration && is_powershell(&shell) && !runs_command(&args) {
            args.extend(["-NoExit".into(), "-EncodedCommand".into(), encode_ps(PS_INTEGRATION)]);
        }
        (shell, args)
    }
}

/// Wraps the user's prompt (after their profile loaded it) so every prompt also emits
/// OSC 9;9 with the current directory, like Windows Terminal's recipe. PowerShell's
/// `cd` doesn't change the process cwd, so this is the only way to know it.
/// `$?` is saved first and a failure re-created right before calling the user's prompt,
/// so prompts that show the last command's status (oh-my-posh, starship) still see it.
const PS_INTEGRATION: &str = r#"$global:__TernPrompt = $function:prompt
function global:prompt {
  $ok = $?
  $l = $executionContext.SessionState.Path.CurrentLocation
  if (-not $ok) { Write-Error '' -ErrorAction Ignore }
  $p = & $global:__TernPrompt
  if ($l.Provider.Name -eq 'FileSystem') { "$([char]27)]9;9;`"$($l.ProviderPath)`"$([char]27)\" + $p } else { $p }
}"#;

fn is_powershell(shell: &str) -> bool {
    let name = shell.rsplit(['\\', '/']).next().unwrap_or(shell).to_ascii_lowercase();
    matches!(name.trim_end_matches(".exe"), "powershell" | "pwsh")
}

/// The user's args already run something (then PowerShell would exit after it, or
/// they wired up their own setup): leave them alone.
fn runs_command(args: &[String]) -> bool {
    const OPTS: &[&str] = &["c", "command", "e", "ec", "enc", "encodedcommand", "f", "file", "noexit"];
    args.iter().any(|a| {
        let a = a.to_ascii_lowercase();
        a.starts_with(['-', '/']) && OPTS.contains(&a.trim_start_matches(['-', '/']))
    })
}

/// -EncodedCommand takes base64 of UTF-16LE, which sidesteps all quoting.
fn encode_ps(script: &str) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { B64[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Status bar disk: "auto" = system drive (Windows) or "/" (Unix).
pub fn resolve_disk(disk: &str) -> String {
    match disk {
        "auto" | "" if cfg!(windows) => std::env::var("SystemDrive").map(|d| format!("{d}\\")).unwrap_or_else(|_| "C:\\".into()),
        "auto" | "" => "/".into(),
        d => d.to_string(),
    }
}

pub fn config_dir() -> PathBuf {
    config_path().parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn merge(base: &mut toml::Table, over: toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// Set `key = value` (value is a TOML literal) under `[section]` in config.toml,
/// keeping everything else (comments, order) as it is. The file watcher then reloads it.
pub fn set_value(section: &str, key: &str, value: &str) -> Result<(), String> {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| DEFAULT_CONFIG.to_string());
    let new = set_in(&text, section, key, value);
    // Don't write something we can't read back.
    toml::from_str::<toml::Table>(&new).map_err(|e| format!("config.toml: {e}"))?;
    std::fs::write(&path, new).map_err(|e| format!("save {}: {e}", path.display()))
}

/// Text edit behind `set_value`.
pub fn set_in(text: &str, section: &str, key: &str, value: &str) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let header = format!("[{section}]");
    let is_key = |l: &str| {
        let t = l.trim_start();
        t.strip_prefix(key).is_some_and(|r| r.trim_start().starts_with('='))
            || t.strip_prefix(&format!("\"{key}\"")).is_some_and(|r| r.trim_start().starts_with('='))
    };
    match lines.iter().position(|l| l.trim() == header) {
        Some(h) => {
            let end = lines[h + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |i| h + 1 + i);
            if let Some(i) = (h + 1..end).find(|&i| is_key(&lines[i])) {
                let line = &lines[i];
                let indent = &line[..line.len() - line.trim_start().len()];
                // Keep a trailing comment: it starts at the first '#' after the value
                // (skipping a quoted string value).
                let rest = &line[line.find('=').unwrap() + 1..];
                let body = rest.trim_start();
                let skip = if body.starts_with('"') { body[1..].find('"').map_or(body.len(), |q| q + 2) } else { 0 };
                let comment = body[skip..].find('#').map(|c| {
                    let before = &body[..skip + c];
                    let pad = before.len() - before.trim_end().len();
                    format!("{}{}", " ".repeat(pad.max(1)), &body[skip + c..])
                });
                lines[i] = format!("{indent}{key} = {value}{}", comment.unwrap_or_default());
            } else {
                // After the section's last non-blank line.
                let at = (h + 1..end).rev().find(|&i| !lines[i].trim().is_empty()).map_or(h + 1, |i| i + 1);
                lines.insert(at, format!("{key} = {value}"));
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.push(format!("{key} = {value}"));
        }
    }
    let mut out = lines.join(nl);
    out.push_str(nl);
    out
}

pub struct Loaded {
    pub config: Config,
    pub theme: Theme,
}

/// Load the user config merged over the defaults. Writes the default file on first run.
pub fn load() -> Result<Loaded, String> {
    let path = config_path();
    if !path.exists() {
        let _ = std::fs::create_dir_all(config_dir());
        // Tern used to be called myterm: carry over the old config the first time.
        let legacy = config_dir().parent().map(|d| d.join("myterm").join("config.toml"));
        let migrated = std::env::var_os("TERN_CONFIG").is_none()
            && legacy.is_some_and(|old| old.exists() && std::fs::copy(&old, &path).is_ok());
        if !migrated {
            let _ = std::fs::write(&path, DEFAULT_CONFIG);
        }
    }
    let mut table: toml::Table = toml::from_str(DEFAULT_CONFIG).expect("default config is valid");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let user: toml::Table = toml::from_str(&text).map_err(|e| format!("config.toml: {e}"))?;
        merge(&mut table, user);
    }
    let config: Config = toml::Value::Table(table)
        .try_into()
        .map_err(|e| format!("config.toml: {e}"))?;
    let theme = config.theme.resolve(&config.theme.preset)?;
    Ok(Loaded { config, theme })
}

pub fn load_defaults() -> Loaded {
    let config: Config = toml::from_str(DEFAULT_CONFIG).expect("default config is valid");
    let theme = config.theme.resolve(&config.theme.preset).expect("default theme is valid");
    Loaded { config, theme }
}

#[cfg(test)]
mod tests {
    use super::set_in;

    #[test]
    fn replaces_value_and_keeps_comment() {
        let t = "[window]\nopacity = 1.0           # background\npadding = 10\n\n[font]\nsize = 15.0\n";
        let out = set_in(t, "window", "opacity", "0.85");
        assert_eq!(out, "[window]\nopacity = 0.85           # background\npadding = 10\n\n[font]\nsize = 15.0\n");
        let out = set_in(t, "font", "size", "16");
        assert!(out.ends_with("[font]\nsize = 16\n"));
    }

    #[test]
    fn quoted_value_with_hash() {
        let t = "[theme]\npreset = \"a#b\"  # name\n";
        assert_eq!(set_in(t, "theme", "preset", "\"dracula\""), "[theme]\npreset = \"dracula\"  # name\n");
    }

    #[test]
    fn inserts_missing_key_and_section() {
        let t = "[window]\npadding = 4\n\n[keybinds]\n\"a\" = \"b\"\n";
        let out = set_in(t, "window", "opacity", "0.9");
        assert_eq!(out, "[window]\npadding = 4\nopacity = 0.9\n\n[keybinds]\n\"a\" = \"b\"\n");
        let out = set_in(t, "cursor", "style", "\"beam\"");
        assert!(out.ends_with("\"a\" = \"b\"\n\n[cursor]\nstyle = \"beam\"\n"));
        // Not fooled by a key that only starts the same.
        let t = "[window]\ntab_width = 1\n";
        assert_eq!(set_in(t, "window", "tab", "2"), "[window]\ntab_width = 1\ntab = 2\n");
        // Keys of another section are left alone.
        let t = "[a]\nx = 1\n[b]\nx = 2\n";
        assert_eq!(set_in(t, "b", "x", "3"), "[a]\nx = 1\n[b]\nx = 3\n");
    }
}

#[cfg(test)]
mod shell_tests {
    use super::{TerminalCfg, encode_ps, runs_command};

    #[test]
    fn base64_utf16() {
        assert_eq!(encode_ps("a"), "YQA=");
        assert_eq!(encode_ps("ab"), "YQBiAA==");
        assert_eq!(encode_ps("abc"), "YQBiAGMA");
    }

    /// The prompt wrapper must keep `$?` for the user's prompt, and add the OSC 9;9 report.
    /// Starts PowerShell, so run it with `cargo test -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn powershell_wrapper_keeps_last_status() {
        let script = format!(
            "function global:prompt {{ \"ok=$?\" }}\n{}\nGet-Item C:\\nope -ErrorAction SilentlyContinue\n(prompt)\nGet-Item C:\\ | Out-Null\n(prompt)",
            super::PS_INTEGRATION
        );
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encode_ps(&script)])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().filter(|l| l.contains("ok=")).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].starts_with("\x1b]9;9;\"") && lines[0].ends_with("ok=False"), "{text:?}");
        assert!(lines[1].ends_with("ok=True"), "{text:?}");
    }

    #[test]
    fn integration_only_for_plain_powershell() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(runs_command(&args(&["-NoLogo", "-Command", "ls"])));
        assert!(runs_command(&args(&["-c", "ls"])));
        assert!(!runs_command(&args(&["-NoLogo", "-NoProfile"])));
        let cfg = |shell: &str| TerminalCfg { shell: shell.into(), args: vec![], scrollback: 0, inherit_cwd: true, shell_integration: true };
        assert!(cfg("pwsh.exe").command().1.contains(&"-EncodedCommand".to_string()));
        assert!(!cfg("cmd.exe").command().1.contains(&"-EncodedCommand".to_string()));
    }
}
