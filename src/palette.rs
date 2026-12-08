//! Command palette (Ctrl+Shift+P): type to filter every action, Enter runs it.
use crate::chrome::blend_color;
use crate::config::Theme;
use crate::font::Fonts;
use crate::render::Canvas;
use crate::tab::Rect;
use std::collections::HashMap;

/// (label, action). Theme entries are added at runtime from the presets.
const COMMANDS: &[(&str, &str)] = &[
    ("Settings", "settings"),
    ("Open config file", "open_config"),
    ("New tab", "new_tab"),
    ("Close tab", "close_tab"),
    ("Close pane", "close_pane"),
    ("Split right", "split_right"),
    ("Split down", "split_down"),
    ("Focus pane left", "focus_left"),
    ("Focus pane right", "focus_right"),
    ("Focus pane up", "focus_up"),
    ("Focus pane down", "focus_down"),
    ("Next tab", "next_tab"),
    ("Previous tab", "prev_tab"),
    ("Find in scrollback", "search"),
    ("Copy", "copy"),
    ("Paste", "paste"),
    ("Scroll to top", "scroll_top"),
    ("Scroll to bottom", "scroll_bottom"),
    ("Font: bigger", "font_bigger"),
    ("Font: smaller", "font_smaller"),
    ("Font: reset size", "font_reset"),
    ("Theme: next", "next_theme"),
];

/// Most rows shown at once.
const VISIBLE: usize = 10;

pub struct Palette {
    pub query: String,
    /// (label, action, key hint)
    items: Vec<(String, String, String)>,
    /// Indices into `items` that match the query, best first.
    pub shown: Vec<usize>,
    pub selected: usize,
    /// First shown row on screen (scrolling).
    top: usize,
    /// Row rectangles from the last draw, for mouse clicks: (rect, index into `shown`).
    pub rows: Vec<(Rect, usize)>,
    pub panel: Rect,
}

/// Fuzzy match: every query char appears in order. Lower score = better.
/// Word starts and consecutive runs are cheap; gaps cost.
fn score(label: &str, query: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let l: Vec<char> = label.to_lowercase().chars().collect();
    let mut s = 0;
    let mut pos = 0;
    let mut last: Option<usize> = None;
    for q in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let i = (pos..l.len()).find(|&i| l[i] == q)?;
        let word_start = i == 0 || !l[i - 1].is_alphanumeric();
        s += match last {
            Some(p) if p + 1 == i => 0,
            _ if word_start => 1,
            _ => 3 + (i - pos) as i32,
        };
        last = Some(i);
        pos = i + 1;
    }
    Some(s)
}

impl Palette {
    pub fn new(keybinds: &HashMap<String, String>, themes: &[&str], current_theme: &str) -> Palette {
        // Shortest chord bound to each action, shown on the right.
        let hint = |action: &str| {
            keybinds.iter().filter(|(_, a)| *a == action).map(|(k, _)| k.clone()).min_by_key(|k| (k.len(), k.clone())).unwrap_or_default()
        };
        let mut items: Vec<(String, String, String)> =
            COMMANDS.iter().map(|(l, a)| (l.to_string(), a.to_string(), hint(a))).collect();
        for t in themes {
            let mark = if *t == current_theme { "current" } else { "" };
            items.push((format!("Theme: {t}"), format!("set_theme:{t}"), mark.to_string()));
        }
        let mut p = Palette { query: String::new(), items, shown: Vec::new(), selected: 0, top: 0, rows: Vec::new(), panel: Rect::default() };
        p.filter();
        p
    }

    pub fn filter(&mut self) {
        let mut hits: Vec<(i32, usize)> =
            self.items.iter().enumerate().filter_map(|(i, (l, _, _))| score(l, &self.query).map(|s| (s, i))).collect();
        hits.sort(); // stable on index, so equal scores keep the list order
        self.shown = hits.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
        self.top = 0;
    }

    pub fn step(&mut self, delta: i32) {
        let n = self.shown.len() as i32;
        if n > 0 {
            self.selected = (self.selected as i32 + delta).rem_euclid(n) as usize;
        }
    }

    /// Action of the selected (or given) row.
    pub fn action(&self, row: Option<usize>) -> Option<String> {
        let i = *self.shown.get(row.unwrap_or(self.selected))?;
        Some(self.items[i].1.clone())
    }

    pub fn draw(&mut self, cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, area: Rect, scale: f64) {
        let px = |v: f64| (v * scale).round() as i32;
        let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
        let row_h = ch + px(10.0);
        let w = (64 * cw).min(area.w - px(24.0)).max(20 * cw);
        let n = self.shown.len().min(VISIBLE);
        let h = row_h + px(8.0) + n.max(1) as i32 * row_h + px(8.0);
        let x = area.x + (area.w - w) / 2;
        let y = area.y + px(24.0);
        self.panel = Rect { x, y, w, h };

        let bg = blend_color(theme.bg, theme.fg, 14);
        cv.fill(x - 1, y - 1, w + 2, h + 2, blend_color(theme.bg, theme.fg, 60));
        cv.fill(x, y, w, h, bg);

        // Input line.
        let pad = px(12.0);
        let ty = y + (row_h - ch) / 2;
        let max_chars = ((w - 2 * pad) / cw - 1).max(1) as usize;
        let qn = self.query.chars().count();
        let shown_q: String = self.query.chars().skip(qn.saturating_sub(max_chars)).collect();
        if shown_q.is_empty() {
            cv.text(fonts, "Type a command…", x + pad + px(6.0), ty, x + w - pad, theme.tab_inactive_fg);
        } else {
            cv.text(fonts, &shown_q, x + pad, ty, x + w - pad, theme.fg);
        }
        let caret = x + pad + shown_q.chars().count() as i32 * cw;
        cv.fill(caret, ty + px(1.0), px(2.0).max(1), ch - px(2.0), theme.cursor);
        cv.fill(x, y + row_h, w, 1, theme.accent);

        // Keep the selection on screen.
        if self.selected < self.top {
            self.top = self.selected;
        } else if self.selected >= self.top + VISIBLE {
            self.top = self.selected + 1 - VISIBLE;
        }
        self.rows.clear();
        let list_y = y + row_h + px(8.0);
        if self.shown.is_empty() {
            cv.text(fonts, "No matching commands", x + pad, list_y + (row_h - ch) / 2, x + w - pad, theme.tab_inactive_fg);
            return;
        }
        for (k, &item) in self.shown.iter().enumerate().skip(self.top).take(VISIBLE) {
            let ry = list_y + (k - self.top) as i32 * row_h;
            let r = Rect { x: x + px(4.0), y: ry, w: w - px(8.0), h: row_h };
            self.rows.push((r, k));
            let sel = k == self.selected;
            if sel {
                cv.fill(r.x, r.y, r.w, r.h, blend_color(theme.bg, theme.accent, 70));
                cv.fill(r.x, r.y, px(3.0).max(2), r.h, theme.accent);
            }
            let (label, _, hint) = &self.items[item];
            let hint_w = hint.chars().count() as i32 * cw;
            let tty = ry + (row_h - ch) / 2;
            cv.text(fonts, label, x + pad, tty, x + w - pad - hint_w - cw, if sel { theme.tab_active_fg } else { theme.fg });
            cv.text(fonts, hint, x + w - pad - hint_w, tty, x + w, theme.tab_inactive_fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_ranking() {
        assert!(score("Split right", "spr").is_some());
        assert!(score("Split right", "xyz").is_none());
        assert!(score("Split right", "sr") < score("Scroll to top", "sr").or(Some(i32::MAX)));
        let kb = HashMap::from([("ctrl+shift+d".to_string(), "split_right".to_string())]);
        let mut p = Palette::new(&kb, &["dracula"], "dracula");
        p.query = "split r".into();
        p.filter();
        assert_eq!(p.action(None).as_deref(), Some("split_right"));
        p.query = "drac".into();
        p.filter();
        assert_eq!(p.action(None).as_deref(), Some("set_theme:dracula"));
    }
}
