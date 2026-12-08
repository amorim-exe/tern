//! Settings screen (gear in the status bar, or Ctrl+,). Every change is written to
//! config.toml right away (comments kept), and the file watcher applies it live.
use crate::chrome::blend_color;
use crate::config::{Config, Theme, PRESETS};
use crate::font::Fonts;
use crate::render::Canvas;
use crate::tab::Rect;

enum Kind {
    /// One of these strings (written quoted).
    Choice(&'static [&'static str]),
    /// One of the theme presets.
    Theme,
    /// A number in [min, max]; `int` = written without decimals.
    Num { min: f32, max: f32, step: f32, int: bool },
    /// One of these integers.
    Ints(&'static [i64]),
    Toggle,
    /// Runs an app action instead of changing a value.
    Button(&'static str),
}

struct Item {
    label: &'static str,
    section: &'static str,
    key: &'static str,
    kind: Kind,
}

const ITEMS: &[Item] = &[
    Item { label: "Theme", section: "theme", key: "preset", kind: Kind::Theme },
    Item { label: "Background opacity", section: "window", key: "opacity", kind: Kind::Num { min: 0.3, max: 1.0, step: 0.05, int: false } },
    Item { label: "Font size", section: "font", key: "size", kind: Kind::Num { min: 8.0, max: 40.0, step: 1.0, int: false } },
    Item { label: "Line height", section: "font", key: "line_height", kind: Kind::Num { min: 1.0, max: 2.0, step: 0.05, int: false } },
    Item { label: "Cursor", section: "cursor", key: "style", kind: Kind::Choice(&["block", "beam", "underline"]) },
    Item { label: "Padding", section: "window", key: "padding", kind: Kind::Num { min: 0.0, max: 40.0, step: 2.0, int: true } },
    Item { label: "Window buttons", section: "theme", key: "window_buttons", kind: Kind::Choice(&["windows", "macos"]) },
    Item { label: "Tabs in title bar", section: "window", key: "custom_titlebar", kind: Kind::Toggle },
    Item { label: "Dim inactive panes", section: "panes", key: "dim_inactive", kind: Kind::Toggle },
    Item { label: "Status bar", section: "status_bar", key: "enabled", kind: Kind::Toggle },
    Item { label: "Bell sound", section: "bell", key: "sound", kind: Kind::Toggle },
    Item { label: "Scrollback lines", section: "terminal", key: "scrollback", kind: Kind::Ints(&[1000, 2000, 5000, 10000, 20000, 50000, 100000]) },
    Item { label: "Edit config file", section: "", key: "", kind: Kind::Button("open_config") },
];

enum Val {
    S(String),
    N(f32),
    B(bool),
}

/// Current value of an item, from the loaded config.
fn value(cfg: &Config, theme: &Theme, item: &Item) -> Val {
    match (item.section, item.key) {
        ("theme", "preset") => Val::S(theme.name.clone()),
        ("theme", "window_buttons") => Val::S(if theme.mac_buttons { "macos" } else { "windows" }.into()),
        ("window", "opacity") => Val::N(cfg.window.opacity),
        ("window", "padding") => Val::N(cfg.window.padding as f32),
        ("window", "custom_titlebar") => Val::B(cfg.window.custom_titlebar),
        ("font", "size") => Val::N(cfg.font.size),
        ("font", "line_height") => Val::N(cfg.font.line_height),
        ("cursor", "style") => Val::S(cfg.cursor.style.clone()),
        ("panes", "dim_inactive") => Val::B(cfg.panes.dim_inactive),
        ("status_bar", "enabled") => Val::B(cfg.status_bar.enabled),
        ("bell", "sound") => Val::B(cfg.bell.sound),
        ("terminal", "scrollback") => Val::N(cfg.terminal.scrollback as f32),
        _ => Val::S(String::new()),
    }
}

fn display(item: &Item, v: &Val) -> String {
    match (&item.kind, v) {
        (_, Val::B(b)) => if *b { "On" } else { "Off" }.into(),
        (Kind::Num { .. }, Val::N(n)) if item.key == "opacity" => format!("{}%", (n * 100.0).round()),
        (Kind::Num { .. }, Val::N(n)) if item.key == "line_height" => format!("{n:.2}"),
        (Kind::Num { .. }, Val::N(n)) => format!("{} px", n.round()),
        (Kind::Ints(_), Val::N(n)) => format!("{}", *n as i64),
        (Kind::Button(_), _) => "Open".into(),
        (_, Val::S(s)) => s.clone(),
        (_, Val::N(n)) => n.to_string(),
    }
}

fn cycle<T: PartialEq + Copy>(list: &[T], cur: Option<usize>, dir: i32) -> T {
    let n = list.len() as i32;
    let i = match cur {
        Some(i) => (i as i32 + dir).rem_euclid(n),
        None => 0,
    };
    list[i as usize]
}

/// What a click or key on the settings screen asks the app to do.
pub enum Change {
    /// Write `key = value` under `[section]`.
    Set(&'static str, &'static str, String),
    Action(&'static str),
}

pub struct Settings {
    pub selected: usize,
    /// From the last draw: (row rect, left arrow rect, item index), panel, close button.
    rows: Vec<(Rect, Rect, usize)>,
    pub panel: Rect,
    close: Rect,
}

pub enum Click {
    Outside,
    Close,
    Change(usize, i32),
    Select,
    Nothing,
}

impl Settings {
    pub fn new() -> Settings {
        Settings { selected: 0, rows: Vec::new(), panel: Rect::default(), close: Rect::default() }
    }

    pub fn step(&mut self, delta: i32) {
        self.selected = (self.selected as i32 + delta).rem_euclid(ITEMS.len() as i32) as usize;
    }

    /// The change for item `i` moved by `dir` (-1 / +1; toggles and buttons ignore it).
    pub fn change(&self, cfg: &Config, theme: &Theme, i: usize, dir: i32) -> Option<Change> {
        let item = ITEMS.get(i)?;
        let v = value(cfg, theme, item);
        let lit = match (&item.kind, v) {
            (Kind::Button(a), _) => return Some(Change::Action(a)),
            (Kind::Toggle, Val::B(b)) => (!b).to_string(),
            (Kind::Theme, Val::S(s)) => {
                let names: Vec<&str> = PRESETS.iter().map(|(n, _)| *n).collect();
                format!("\"{}\"", cycle(&names, names.iter().position(|n| *n == s), dir))
            }
            (Kind::Choice(list), Val::S(s)) => format!("\"{}\"", cycle(list, list.iter().position(|n| *n == s), dir)),
            (Kind::Ints(list), Val::N(n)) => {
                // Nearest step in the direction of travel, so odd hand-written values still move.
                let n = n as i64;
                let next = if dir > 0 { list.iter().find(|&&v| v > n) } else { list.iter().rev().find(|&&v| v < n) };
                next.copied().unwrap_or(if dir > 0 { list[list.len() - 1] } else { list[0] }).to_string()
            }
            (Kind::Num { min, max, step, int }, Val::N(n)) => {
                let raw = ((n / step).round() + dir as f32) * step;
                let v = raw.clamp(*min, *max);
                if *int { format!("{}", v.round() as i64) } else { format!("{:.2}", v).trim_end_matches('0').trim_end_matches('.').to_string() + if v.fract() == 0.0 { ".0" } else { "" } }
            }
            _ => return None,
        };
        Some(Change::Set(item.section, item.key, lit))
    }

    pub fn click(&mut self, x: f64, y: f64) -> Click {
        if !self.panel.contains(x, y) {
            return Click::Outside;
        }
        if self.close.contains(x, y) {
            return Click::Close;
        }
        for (row, left, i) in &self.rows {
            if row.contains(x, y) {
                self.selected = *i;
                let dir = if left.contains(x, y) { -1 } else { 1 };
                // Values change when clicking their side of the row; the label just selects.
                return if x >= left.x as f64 { Click::Change(*i, dir) } else { Click::Select };
            }
        }
        Click::Nothing
    }

    pub fn draw(&mut self, cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, cfg: &Config, area: Rect, scale: f64) {
        let px = |v: f64| (v * scale).round() as i32;
        let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
        let row_h = ch + px(14.0);
        let pad = px(18.0);
        let w = (56 * cw + 2 * pad).min(area.w - px(16.0));
        let header_h = ch + px(28.0);
        let footer_h = ch + px(20.0);
        let h = (header_h + ITEMS.len() as i32 * row_h + footer_h).min(area.h - px(8.0));
        let x = area.x + (area.w - w) / 2;
        let y = area.y + ((area.h - h) / 2).max(px(4.0));
        self.panel = Rect { x, y, w, h };

        // No backdrop dimming: the terminal around the panel stays visible, so opacity
        // and theme changes can be previewed live.
        let bg = blend_color(theme.bg, theme.fg, 10);
        cv.fill(x - 1, y - 1, w + 2, h + 2, blend_color(theme.bg, theme.fg, 60));
        cv.fill(x, y, w, h, bg);

        let ty = y + (header_h - ch) / 2;
        cv.text(fonts, "Settings", x + pad, ty, x + w, theme.tab_active_fg);
        cv.fill(x + pad, ty + ch + px(4.0), 8 * cw, px(2.0).max(1), theme.accent);
        self.close = Rect { x: x + w - header_h, y, w: header_h, h: header_h };
        cv.text(fonts, "×", self.close.x + (header_h - cw) / 2, ty, x + w, theme.tab_inactive_fg);

        self.rows.clear();
        let value_w = 22 * cw;
        for (i, item) in ITEMS.iter().enumerate() {
            let ry = y + header_h + i as i32 * row_h;
            if ry + row_h > y + h - footer_h {
                break;
            }
            let row = Rect { x: x + px(6.0), y: ry, w: w - px(12.0), h: row_h };
            let sel = i == self.selected;
            if sel {
                cv.fill(row.x, row.y, row.w, row.h, blend_color(bg, theme.accent, 45));
                cv.fill(row.x, row.y, px(3.0).max(2), row.h, theme.accent);
            }
            let tty = ry + (row_h - ch) / 2;
            cv.text(fonts, item.label, x + pad, tty, x + w - value_w, theme.fg);

            let v = value(cfg, theme, item);
            let text = display(item, &v);
            let vx = x + w - pad - value_w;
            let left = Rect { x: vx, y: ry, w: 3 * cw, h: row_h };
            match (&item.kind, &v) {
                (Kind::Toggle, Val::B(on)) => {
                    // Switch: pill with a knob.
                    let (sw, sh) = (px(34.0), px(18.0));
                    let sx = x + w - pad - sw;
                    let sy = ry + (row_h - sh) / 2;
                    let track = if *on { theme.accent } else { blend_color(bg, theme.fg, 60) };
                    let r = sh as f32 / 2.0;
                    cv.circle(sx as f32 + r, sy as f32 + r, r, track);
                    cv.circle((sx + sw) as f32 - r, sy as f32 + r, r, track);
                    cv.fill(sx + sh / 2, sy, sw - sh, sh, track);
                    let kx = if *on { (sx + sw) as f32 - r } else { sx as f32 + r };
                    cv.circle(kx, sy as f32 + r, r - px(3.0) as f32, if *on { theme.bg } else { theme.fg });
                }
                (Kind::Button(_), _) => {
                    let tw = (text.chars().count() as i32 + 2) * cw;
                    cv.text(fonts, &format!("{text} ›"), x + w - pad - tw, tty, x + w, theme.accent);
                }
                _ => {
                    let dim = theme.tab_inactive_fg;
                    cv.text(fonts, "‹", vx, tty, x + w, if sel { theme.fg } else { dim });
                    cv.text(fonts, "›", x + w - pad - cw, tty, x + w, if sel { theme.fg } else { dim });
                    let inner = value_w - 2 * cw;
                    if item.key == "opacity" {
                        // Slider plus the number.
                        if let Val::N(n) = v {
                            let label_w = 5 * cw;
                            let bx = vx + 2 * cw;
                            let bw = inner - label_w - 2 * cw;
                            let by = ry + row_h / 2;
                            cv.fill(bx, by - 1, bw, px(2.0).max(2), blend_color(bg, theme.fg, 60));
                            let f = ((n - 0.3) / 0.7).clamp(0.0, 1.0);
                            cv.fill(bx, by - 1, (bw as f32 * f) as i32, px(2.0).max(2), theme.accent);
                            cv.circle(bx as f32 + bw as f32 * f, by as f32, px(6.0) as f32, theme.accent);
                            let tw = text.chars().count() as i32 * cw;
                            cv.text(fonts, &text, x + w - pad - 2 * cw - tw, tty, x + w, theme.fg);
                        }
                    } else {
                        let tw = text.chars().count() as i32 * cw;
                        cv.text(fonts, &text, vx + cw + (inner + cw - tw) / 2, tty, x + w - pad - cw, theme.fg);
                    }
                }
            }
            self.rows.push((row, left, i));
        }

        let fy = y + h - footer_h + (footer_h - ch) / 2;
        cv.fill(x, y + h - footer_h, w, 1, blend_color(bg, theme.fg, 30));
        cv.text(fonts, "↑↓ select   ←→ change   Enter toggle   Esc close", x + pad, fy, x + w - pad, theme.tab_inactive_fg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_valid_toml() {
        let l = crate::config::load_defaults();
        let s = Settings::new();
        for i in 0..ITEMS.len() {
            for dir in [-1, 1] {
                if let Some(Change::Set(sec, key, lit)) = s.change(&l.config, &l.theme, i, dir) {
                    let text = crate::config::set_in(crate::config::DEFAULT_CONFIG, sec, key, &lit);
                    let table: toml::Table = toml::from_str(&text).unwrap_or_else(|e| panic!("{key} = {lit}: {e}"));
                    let mut base: toml::Table = toml::from_str(crate::config::DEFAULT_CONFIG).unwrap();
                    for (k, v) in table {
                        base.insert(k, v);
                    }
                    toml::Value::Table(base).try_into::<Config>().unwrap_or_else(|e| panic!("{key} = {lit}: {e}"));
                }
            }
        }
        // Opacity steps down from 1.0 and clamps at the top.
        let get = |i, d| match s.change(&l.config, &l.theme, i, d) {
            Some(Change::Set(_, _, v)) => v,
            _ => String::new(),
        };
        assert_eq!(get(1, -1), "0.95");
        assert_eq!(get(1, 1), "1.0");
        assert_eq!(get(5, 1), "12");
        assert_eq!(get(7, 1), "false");
    }
}
