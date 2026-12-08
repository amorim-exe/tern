//! Custom title bar: tabs, "+" button and window controls on one line.
use crate::config::Theme;
use crate::font::Fonts;
use crate::render::Canvas;
use crate::tab::Tab;
use winit::window::ResizeDirection;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Tab(usize),
    TabClose(usize),
    NewTab,
    Minimize,
    Maximize,
    Close,
    /// Empty title-bar space: drag to move, double-click to maximize.
    Caption,
    Resize(ResizeDirection),
    StatusBar,
    /// Gear at the left end of the status bar: opens Settings.
    Settings,
    Terminal,
}

pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub scale: f64,
    /// Padding around the terminal grid.
    pub pad: i32,
    /// Height of the title/tab bar (0 = hidden).
    pub tab_bar_h: i32,
    /// Height of the bottom status bar (0 = hidden).
    pub status_h: i32,
    pub tab_w: i32,
    pub tabs_x: i32,
    pub n_tabs: i32,
    /// Width of one window button (0 when using the native title bar).
    pub btn_w: i32,
    pub custom: bool,
    /// macOS-style traffic lights on the left instead of Windows buttons on the right.
    pub mac: bool,
    pub maximized: bool,
}

impl Layout {
    fn s(&self, v: f64) -> i32 {
        (v * self.scale).round() as i32
    }
    pub fn plus_x(&self) -> i32 {
        self.tabs_x + self.n_tabs * self.tab_w
    }
    /// Width of the settings gear button at the left of the status bar.
    pub fn gear_w(&self) -> i32 {
        if self.status_h > 0 { self.status_h + self.s(6.0) } else { 0 }
    }
    pub fn plus_w(&self) -> i32 {
        self.tab_bar_h
    }
    pub fn buttons_x(&self) -> i32 {
        if self.mac { self.s(10.0) } else { self.w - 3 * self.btn_w }
    }
    /// Close "x" area inside a tab.
    fn tab_close_rect(&self, i: i32) -> (i32, i32, i32, i32) {
        let size = self.s(20.0);
        let x = self.tabs_x + (i + 1) * self.tab_w - size - self.s(8.0);
        let top = self.s(6.0);
        let y = top + (self.tab_bar_h - top - size) / 2;
        (x, y, size, size)
    }

    pub fn hit(&self, x: f64, y: f64) -> Hit {
        let (x, y) = (x as i32, y as i32);
        if self.custom && !self.maximized {
            let b = self.s(6.0);
            let (l, r, t, bo) = (x < b, x >= self.w - b, y < self.s(4.0), y >= self.h - b);
            let dir = match (l, r, t, bo) {
                (true, _, true, _) => Some(ResizeDirection::NorthWest),
                (_, true, true, _) => Some(ResizeDirection::NorthEast),
                (true, _, _, true) => Some(ResizeDirection::SouthWest),
                (_, true, _, true) => Some(ResizeDirection::SouthEast),
                (true, ..) => Some(ResizeDirection::West),
                (_, true, ..) => Some(ResizeDirection::East),
                (_, _, true, _) => Some(ResizeDirection::North),
                (.., true) => Some(ResizeDirection::South),
                _ => None,
            };
            if let Some(d) = dir {
                return Hit::Resize(d);
            }
        }
        if self.status_h > 0 && y >= self.h - self.status_h {
            return if x < self.gear_w() { Hit::Settings } else { Hit::StatusBar };
        }
        if y >= self.tab_bar_h {
            return Hit::Terminal;
        }
        if self.custom && x >= self.buttons_x() && x < self.buttons_x() + 3 * self.btn_w {
            return match (x - self.buttons_x()) / self.btn_w.max(1) {
                0 => Hit::Minimize,
                1 => Hit::Maximize,
                _ => Hit::Close,
            };
        }
        if x >= self.tabs_x && x < self.plus_x() {
            let i = (x - self.tabs_x) / self.tab_w;
            let (cx, cy, cw, ch) = self.tab_close_rect(i);
            if x >= cx && x < cx + cw && y >= cy && y < cy + ch {
                return Hit::TabClose(i as usize);
            }
            return Hit::Tab(i as usize);
        }
        if x >= self.plus_x() && x < self.plus_x() + self.plus_w() {
            return Hit::NewTab;
        }
        Hit::Caption
    }
}

pub fn blend_color(a: u32, b: u32, alpha: u32) -> u32 {
    let mix = |s: u32| {
        let (ca, cb) = ((a >> s) & 0xff, (b >> s) & 0xff);
        ((cb * alpha + ca * (255 - alpha)) / 255) << s
    };
    mix(16) | mix(8) | mix(0)
}

/// Thin "x" centered in the rect.
fn draw_x(cv: &mut Canvas, cx: i32, cy: i32, half: i32, th: i32, color: u32) {
    for i in -half..=half {
        cv.fill(cx + i - th / 2, cy + i - th / 2, th, th, color);
        cv.fill(cx + i - th / 2, cy - i - th / 2, th, th, color);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    cv: &mut Canvas,
    fonts: &mut Fonts,
    theme: &Theme,
    tabs: &[Tab],
    active: usize,
    l: &Layout,
    hover: Option<Hit>,
    focused: bool,
    error: Option<&str>,
) {
    if l.tab_bar_h == 0 {
        return;
    }
    let bar = theme.tab_bar_bg;
    let hover_bg = blend_color(bar, theme.tab_active_fg, 22);
    let icon = if focused { theme.tab_active_fg } else { theme.tab_inactive_fg };
    let th = l.s(1.0).max(1);
    cv.fill(0, 0, l.w, l.tab_bar_h, bar);
    let text_y = (l.tab_bar_h - fonts.cell_h as i32) / 2 + l.s(2.0);
    let top = l.s(6.0);

    // Tabs
    for (i, tab) in tabs.iter().enumerate() {
        let x = l.tabs_x + i as i32 * l.tab_w;
        let is_active = i == active;
        let hovered = matches!(hover, Some(Hit::Tab(j) | Hit::TabClose(j)) if j == i);
        let (bg, fg) = if is_active {
            (theme.tab_active_bg, theme.tab_active_fg)
        } else if hovered {
            (hover_bg, theme.tab_active_fg)
        } else {
            (bar, theme.tab_inactive_fg)
        };
        cv.fill(x, top, l.tab_w - th, l.tab_bar_h - top, bg);
        if is_active {
            cv.fill(x, top, l.tab_w - th, l.s(2.0), theme.accent);
        } else if i + 1 != active {
            // separator between inactive tabs
            cv.fill(x + l.tab_w - th, top + l.s(8.0), th, l.tab_bar_h - top - l.s(16.0), blend_color(bar, theme.tab_active_fg, 30));
        }
        let title = tab.title();
        let name = title.rsplit(['\\', '/']).next().unwrap_or(title);
        let name = name.strip_suffix(".exe").unwrap_or(name);
        let (cx, cy, cw, ch) = l.tab_close_rect(i as i32);
        let mut tx = x + l.s(12.0);
        if tab.bell {
            // Bell marker: accent dot before the title.
            let r = l.s(3.5) as f32;
            cv.circle(tx as f32 + r, (top + (l.tab_bar_h - top) / 2) as f32, r, theme.accent);
            tx += l.s(13.0);
        }
        cv.text(fonts, name, tx, text_y, cx - l.s(4.0), fg);
        if is_active || hovered {
            if hover == Some(Hit::TabClose(i)) {
                cv.fill(cx, cy, cw, ch, blend_color(bg, theme.tab_active_fg, 35));
            }
            draw_x(cv, cx + cw / 2, cy + ch / 2, l.s(4.0), th, fg);
        }
    }

    // "+" new tab
    let (px, pw) = (l.plus_x(), l.plus_w());
    let pc = (px + pw / 2, top + (l.tab_bar_h - top) / 2);
    if hover == Some(Hit::NewTab) {
        let r = l.s(14.0);
        cv.fill(pc.0 - r, pc.1 - r, 2 * r, 2 * r, hover_bg);
    }
    let arm = l.s(6.0);
    cv.fill(pc.0 - arm, pc.1 - th / 2, 2 * arm + th, th, icon);
    cv.fill(pc.0 - th / 2, pc.1 - arm, th, 2 * arm + th, icon);

    // Config errors
    if let Some(err) = error {
        let end = if l.custom && !l.mac { l.buttons_x() } else { l.w };
        cv.text(fonts, err, px + pw + l.s(8.0), text_y, end - l.s(8.0), theme.ansi[1]);
    }

    if !l.custom {
        return;
    }
    if l.mac {
        draw_traffic_lights(cv, theme, l, hover, focused);
        return;
    }
    // Window buttons: minimize, maximize/restore, close
    let bx = l.buttons_x();
    let (bw, bh) = (l.btn_w, l.tab_bar_h);
    let cy = bh / 2;
    let half = l.s(5.0);
    for (k, hit) in [Hit::Minimize, Hit::Maximize, Hit::Close].into_iter().enumerate() {
        let x = bx + k as i32 * bw;
        let cx = x + bw / 2;
        let hovered = hover == Some(hit);
        let mut color = icon;
        if hovered {
            if hit == Hit::Close {
                cv.fill(x, 0, bw, bh, 0xe81123);
                color = 0xffffff;
            } else {
                cv.fill(x, 0, bw, bh, hover_bg);
            }
        }
        match hit {
            Hit::Minimize => cv.fill(cx - half, cy, 2 * half + th, th, color),
            Hit::Maximize if l.maximized => {
                // restore: two overlapping squares
                let o = l.s(2.0);
                outline(cv, cx - half, cy - half + o, 2 * half - o, 2 * half - o, th, color);
                cv.fill(cx - half + o, cy - half, 2 * half - o + th, th, color);
                cv.fill(cx + half, cy - half, th, 2 * half - o, color);
            }
            Hit::Maximize => outline(cv, cx - half, cy - half, 2 * half, 2 * half, th, color),
            _ => draw_x(cv, cx, cy, half, th, color),
        }
    }
}

fn outline(cv: &mut Canvas, x: i32, y: i32, w: i32, h: i32, th: i32, color: u32) {
    cv.fill(x, y, w + th, th, color);
    cv.fill(x, y + h, w + th, th, color);
    cv.fill(x, y, th, h, color);
    cv.fill(x + w, y, th, h, color);
}

/// macOS-style close/minimize/zoom circles. Hovering the group reveals the symbols.
fn draw_traffic_lights(cv: &mut Canvas, theme: &Theme, l: &Layout, hover: Option<Hit>, focused: bool) {
    let group_hover = matches!(hover, Some(Hit::Close | Hit::Minimize | Hit::Maximize));
    let r = 6.0 * l.scale as f32;
    let cy = l.tab_bar_h as f32 / 2.0;
    let th = l.s(1.0).max(1);
    let half = l.s(3.0);
    let inactive = blend_color(theme.tab_bar_bg, theme.tab_active_fg, 60);
    // macOS order: close, minimize, zoom
    for (k, (hit, color)) in [(Hit::Close, 0xff5f57), (Hit::Minimize, 0xfebc2e), (Hit::Maximize, 0x28c840)].into_iter().enumerate() {
        let cx = (l.buttons_x() + k as i32 * l.btn_w) as f32 + l.btn_w as f32 / 2.0;
        cv.circle(cx, cy, r, if focused || group_hover { color } else { inactive });
        if group_hover {
            let (ix, iy) = (cx as i32, cy as i32);
            let sym = 0x4d0000 | (color & 0x00ff00) / 3;
            match hit {
                Hit::Close => draw_x(cv, ix, iy, half, th, sym),
                Hit::Minimize => cv.fill(ix - half, iy, 2 * half + th, th, sym),
                _ => {
                    cv.fill(ix - half, iy, 2 * half + th, th, sym);
                    cv.fill(ix, iy - half, th, 2 * half + th, sym);
                }
            }
        }
    }
}
