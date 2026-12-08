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
    pub theme: ThemeCfg,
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
    pub selection: String,
    pub tab_bar_bg: String,
    pub tab_active_bg: String,
    pub tab_active_fg: String,
    pub tab_inactive_fg: String,
    pub ansi: Vec<String>,
}

/// Theme with colors parsed to 0x00RRGGBB.
#[derive(Clone)]
pub struct Theme {
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub selection: u32,
    pub tab_bar_bg: u32,
    pub tab_active_bg: u32,
    pub tab_active_fg: u32,
    pub tab_inactive_fg: u32,
    pub ansi: [u32; 16],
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
            bg: parse_hex(&t.background)?,
            fg: parse_hex(&t.foreground)?,
            cursor: parse_hex(&t.cursor)?,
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

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("myterm")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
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

pub struct Loaded {
    pub config: Config,
    pub theme: Theme,
}

/// Load the user config merged over the defaults. Writes the default file on first run.
pub fn load() -> Result<Loaded, String> {
    let path = config_path();
    if !path.exists() {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(&path, DEFAULT_CONFIG);
    }
    let mut table: toml::Table = toml::from_str(DEFAULT_CONFIG).expect("default config is valid");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let user: toml::Table = toml::from_str(&text).map_err(|e| format!("config.toml: {e}"))?;
        merge(&mut table, user);
    }
    let config: Config = toml::Value::Table(table)
        .try_into()
        .map_err(|e| format!("config.toml: {e}"))?;
    let theme = Theme::from_cfg(&config.theme)?;
    Ok(Loaded { config, theme })
}

pub fn load_defaults() -> Loaded {
    let config: Config = toml::from_str(DEFAULT_CONFIG).expect("default config is valid");
    let theme = Theme::from_cfg(&config.theme).expect("default theme is valid");
    Loaded { config, theme }
}
