//! Find in scrollback: incremental, case-insensitive unless the query has capitals
//! (smart case). Plain text by default; start the query with `/` for a regex.
use crate::config::Theme;
use crate::font::Fonts;
use crate::render::Canvas;
use crate::tab::{Pane, Rect};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Point};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// Stop counting after this many hits (keeps huge scrollbacks snappy).
const MAX_MATCHES: usize = 9999;

pub struct Search {
    pub pane: u64,
    pub query: String,
    regex: Option<RegexSearch>,
    /// Every match in the pane's history, top to bottom.
    pub matches: Vec<Match>,
    /// Index into `matches` of the highlighted one.
    pub current: Option<usize>,
    /// The pane got new output; matches must be recomputed before use.
    pub dirty: bool,
    pub invalid: bool,
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Search {
    pub fn new(pane: u64, query: String) -> Search {
        Search { pane, query, regex: None, matches: Vec::new(), current: None, dirty: false, invalid: false }
    }

    /// Rebuild the regex after the query changed, then jump to the match nearest the bottom.
    pub fn set_query(&mut self, pane: &mut Pane) {
        self.invalid = false;
        self.regex = None;
        if !self.query.is_empty() {
            let pattern = match self.query.strip_prefix('/') {
                Some(re) if !re.is_empty() => re.to_string(),
                Some(_) => String::new(),
                None => escape(&self.query),
            };
            if !pattern.is_empty() {
                match RegexSearch::new(&pattern) {
                    Ok(r) => self.regex = Some(r),
                    Err(_) => self.invalid = true,
                }
            }
        }
        self.recompute(pane);
        self.current = self.matches.len().checked_sub(1);
        self.reveal(pane);
    }

    pub fn recompute(&mut self, pane: &Pane) {
        self.dirty = false;
        let from_end = self.current.map(|c| self.matches.len().saturating_sub(c));
        self.matches.clear();
        let Some(regex) = self.regex.as_mut() else {
            self.current = None;
            return;
        };
        let term = &pane.term;
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), Column(term.columns() - 1));
        self.matches.extend(RegexIter::new(start, end, Direction::Right, term, regex).take(MAX_MATCHES));
        // Keep the same match selected, counted from the bottom (new output appends there).
        self.current = match (from_end, self.matches.len()) {
            (_, 0) => None,
            (Some(k), n) => Some(n.saturating_sub(k).min(n - 1)),
            (None, n) => Some(n - 1),
        };
    }

    /// Move to the next match: `up` = older output.
    pub fn step(&mut self, pane: &mut Pane, up: bool) {
        if self.dirty {
            self.recompute(pane);
        }
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = Some(match self.current {
            None => n - 1,
            Some(c) if up => (c + n - 1) % n,
            Some(c) => (c + 1) % n,
        });
        self.reveal(pane);
    }

    fn reveal(&self, pane: &mut Pane) {
        if let Some(m) = self.current.and_then(|c| self.matches.get(c)) {
            pane.term.scroll_to_point(*m.start());
        }
    }

    /// Matches intersecting the viewport, plus the current one.
    pub fn visible(&self, pane: &Pane) -> (Vec<Match>, Option<Match>) {
        let offset = pane.term.grid().display_offset() as i32;
        let (top, bottom) = (-offset, pane.term.screen_lines() as i32 - 1 - offset);
        let vis = self
            .matches
            .iter()
            .filter(|m| m.end().line.0 >= top && m.start().line.0 <= bottom)
            .cloned()
            .collect();
        (vis, self.current.and_then(|c| self.matches.get(c)).cloned())
    }

    pub fn status(&self) -> String {
        if self.invalid {
            return "bad regex".into();
        }
        match (self.current, self.matches.len()) {
            (_, 0) if self.query.is_empty() => String::new(),
            (_, 0) => "no results".into(),
            (Some(c), n) if n >= MAX_MATCHES => format!("{}/{}+", c + 1, n),
            (Some(c), n) => format!("{}/{}", c + 1, n),
            (None, n) => format!("{n}"),
        }
    }
}

/// Search box in the top-right corner of the pane.
pub fn draw_bar(cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, pane_rect: Rect, s: &Search, scale: f64) {
    let px = |v: f64| (v * scale).round() as i32;
    let cw = fonts.cell_w as i32;
    let ch = fonts.cell_h as i32;
    let w = (34 * cw + px(24.0)).min(pane_rect.w - px(8.0));
    let h = ch + px(14.0);
    let x = pane_rect.x + pane_rect.w - w - px(6.0);
    let y = pane_rect.y + px(6.0);
    let bg = crate::chrome::blend_color(theme.bg, theme.fg, 22);
    let border = theme.accent;
    cv.fill(x - 1, y - 1, w + 2, h + 2, border);
    cv.fill(x, y, w, h, bg);

    let status = s.status();
    let status_w = status.chars().count() as i32 * cw;
    let ty = y + (h - ch) / 2;
    let text_end = x + w - px(10.0) - status_w - px(10.0);
    let status_color = if s.invalid || (s.matches.is_empty() && !s.query.is_empty()) { theme.ansi[1] } else { theme.tab_inactive_fg };
    cv.text(fonts, &status, x + w - px(10.0) - status_w, ty, x + w, status_color);

    // Query, scrolled so the end (where you type) stays visible.
    let tx = x + px(10.0);
    let max_chars = ((text_end - tx) / cw - 1).max(1) as usize;
    let n = s.query.chars().count();
    let shown: String = s.query.chars().skip(n.saturating_sub(max_chars)).collect();
    let (label, color) = if shown.is_empty() { ("find…  (/ for regex)".to_string(), theme.tab_inactive_fg) } else { (shown.clone(), theme.fg) };
    cv.text(fonts, &label, tx, ty, text_end, color);
    let caret_x = tx + shown.chars().count() as i32 * cw;
    cv.fill(caret_x, ty + px(1.0), px(2.0).max(1), ch - px(2.0), theme.cursor);
}
