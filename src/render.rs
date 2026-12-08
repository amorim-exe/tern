use crate::config::Theme;
use crate::font::Fonts;
use crate::tab::{Pane, Rect};
use alacritty_terminal::index::Point;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w).max(0) as usize).min(self.w);
        let y1 = ((y + h).max(0) as usize).min(self.h);
        if x0 >= x1 {
            return;
        }
        for row in y0..y1 {
            self.buf[row * self.w + x0..row * self.w + x1].fill(color);
        }
    }

    /// Anti-aliased filled circle.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        let (x0, x1) = ((cx - r - 1.0).floor() as i32, (cx + r + 1.0).ceil() as i32);
        let (y0, y1) = ((cy - r - 1.0).floor() as i32, (cy + r + 1.0).ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(x, y, 1, 1, color, (cov * 255.0) as u32);
                }
            }
        }
    }

    /// Fill a rect with `color` at opacity `alpha` (0..=255) over what's there.
    pub fn blend(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u32) {
        if alpha == 0 {
            return;
        }
        let x0 = x.max(0) as usize;
        let y0 = y.max(0) as usize;
        let x1 = ((x + w).max(0) as usize).min(self.w);
        let y1 = ((y + h).max(0) as usize).min(self.h);
        let (fr, fg, fb) = ((color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff);
        let inv = 255 - alpha.min(255);
        for row in y0..y1 {
            for d in &mut self.buf[row * self.w + x0..row * self.w + x1.max(x0)] {
                let (dr, dg, db) = ((*d >> 16) & 0xff, (*d >> 8) & 0xff, *d & 0xff);
                let r = (fr * alpha + dr * inv) / 255;
                let g = (fg * alpha + dg * inv) / 255;
                let b = (fb * alpha + db * inv) / 255;
                *d = (r << 16) | (g << 8) | b;
            }
        }
    }

    /// Alpha-blend a glyph coverage bitmap in `color`. `x`,`baseline` are the pen position.
    #[allow(clippy::too_many_arguments)]
    fn glyph(&mut self, fonts: &mut Fonts, c: char, (bold, italic): (bool, bool), x: i32, baseline: i32, color: u32, clip: (i32, i32)) {
        let g = fonts.glyph(c, bold, italic);
        let gx = x + g.xmin;
        let gy = baseline - g.h as i32 - g.ymin;
        let (fr, fg, fb) = ((color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff);
        for row in 0..g.h {
            let py = gy + row as i32;
            if py < clip.0 || py >= clip.1 || py < 0 || py as usize >= self.h {
                continue;
            }
            let line = py as usize * self.w;
            for col in 0..g.w {
                let a = g.bitmap[row * g.w + col] as u32;
                if a == 0 {
                    continue;
                }
                let px = gx + col as i32;
                if px < 0 || px as usize >= self.w {
                    continue;
                }
                let d = &mut self.buf[line + px as usize];
                if a == 255 {
                    *d = color;
                } else {
                    let (dr, dg, db) = ((*d >> 16) & 0xff, (*d >> 8) & 0xff, *d & 0xff);
                    let inv = 255 - a;
                    let r = (fr * a + dr * inv) / 255;
                    let g2 = (fg * a + dg * inv) / 255;
                    let b = (fb * a + db * inv) / 255;
                    *d = (r << 16) | (g2 << 8) | b;
                }
            }
        }
    }

    /// Draw a string clipped to [x, max_x). Returns the end x.
    pub fn text(&mut self, fonts: &mut Fonts, s: &str, x: i32, y: i32, max_x: i32, color: u32) -> i32 {
        let cw = fonts.cell_w as i32;
        let baseline = y + fonts.baseline;
        let clip = (y, y + fonts.cell_h as i32);
        let mut pen = x;
        for c in s.chars() {
            if pen + cw > max_x {
                break;
            }
            if c != ' ' {
                self.glyph(fonts, c, (false, false), pen, baseline, color, clip);
            }
            pen += cw;
        }
        pen
    }
}

/// Turn the finished 0RGB frame into premultiplied ARGB for a transparent window:
/// pixels in the background color get `alpha`, everything else stays opaque.
pub fn apply_opacity(buf: &mut [u32], bg: u32, alpha: u32) {
    let bg = bg & 0xff_ffff;
    let a = alpha.min(255);
    let pre = |v: u32| v * a / 255;
    let clear = (a << 24) | (pre((bg >> 16) & 0xff) << 16) | (pre((bg >> 8) & 0xff) << 8) | pre(bg & 0xff);
    for px in buf {
        *px = if *px & 0xff_ffff == bg { clear } else { *px | 0xff00_0000 };
    }
}

fn rgb(c: Rgb) -> u32 {
    ((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32
}

fn dim(c: u32) -> u32 {
    let f = |v: u32| v * 2 / 3;
    (f((c >> 16) & 0xff) << 16) | (f((c >> 8) & 0xff) << 8) | f(c & 0xff)
}

fn named(n: NamedColor, colors: &Colors, theme: &Theme) -> u32 {
    if let Some(c) = colors[n] {
        return rgb(c);
    }
    let idx = n as usize;
    match n {
        NamedColor::Foreground | NamedColor::BrightForeground => theme.fg,
        NamedColor::Background => theme.bg,
        NamedColor::Cursor => theme.cursor,
        NamedColor::DimForeground => dim(theme.fg),
        _ if idx < 16 => theme.ansi[idx],
        // Dim* variants: DimBlack..DimWhite map to ansi 0..7
        _ => dim(theme.ansi[(idx - NamedColor::DimBlack as usize).min(7)]),
    }
}

fn resolve(c: Color, colors: &Colors, theme: &Theme) -> u32 {
    match c {
        Color::Named(n) => named(n, colors, theme),
        Color::Spec(c) => rgb(c),
        Color::Indexed(i) => colors[i as usize].map(rgb).unwrap_or_else(|| theme.indexed(i)),
    }
}

pub use crate::chrome::Layout;

/// How to draw one pane.
pub struct PaneView {
    pub rect: Rect,
    /// Pane has keyboard focus and the window is focused.
    pub focused: bool,
    /// Fade this pane (inactive split).
    pub dim: bool,
    /// Hovered link to underline: inclusive grid range.
    pub url: Option<(Point, Point)>,
    /// Search hits in view, and the selected one.
    pub matches: Vec<alacritty_terminal::term::search::Match>,
    pub current: Option<alacritty_terminal::term::search::Match>,
}

pub fn draw_terminal(cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, pane: &Pane, v: &PaneView, cursor_style: &str) {
    let cw = fonts.cell_w as i32;
    let ch = fonts.cell_h as i32;
    let (ox, oy) = (v.rect.x, v.rect.y);
    let content = pane.term.renderable_content();
    let colors = content.colors;
    let offset = content.display_offset as i32;
    let selection = content.selection;
    let default_bg = named(NamedColor::Background, colors, theme);
    let in_url = |p: Point| v.url.is_some_and(|(a, b)| p >= a && p <= b);

    // Pane background (honors OSC 11 background changes).
    cv.fill(v.rect.x, v.rect.y, v.rect.w, v.rect.h, default_bg);

    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let row = cell.point.line.0 + offset;
        let col = cell.point.column.0 as i32;
        let x = ox + col * cw;
        let y = oy + row * ch;
        let width = if flags.contains(Flags::WIDE_CHAR) { 2 * cw } else { cw };

        let mut fg = resolve(cell.fg, colors, theme);
        let mut bg = resolve(cell.bg, colors, theme);
        if flags.contains(Flags::DIM) {
            fg = dim(fg);
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selection.is_some_and(|s| s.contains(cell.point)) {
            bg = theme.selection;
        }
        if v.current.as_ref().is_some_and(|m| m.contains(&cell.point)) {
            (fg, bg) = (theme.bg, theme.accent);
        } else if v.matches.iter().any(|m| m.contains(&cell.point)) {
            (fg, bg) = (theme.bg, theme.ansi[3]);
        }
        let link = in_url(cell.point);
        if link {
            fg = theme.accent;
        }
        if bg != default_bg {
            cv.fill(x, y, width, ch, bg);
        }
        if flags.contains(Flags::HIDDEN) {
            continue;
        }
        let style = (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC));
        if cell.c != ' ' && cell.c != '\t' && !crate::builtin::draw(cv, cell.c, x, y, cw, ch, fg) {
            cv.glyph(fonts, cell.c, style, x, y + fonts.baseline, fg, (y, y + ch));
        }
        if link || flags.intersects(Flags::ALL_UNDERLINES) {
            cv.fill(x, y + fonts.baseline + 2, width, 1, fg);
        }
        if flags.contains(Flags::STRIKEOUT) {
            cv.fill(x, y + ch / 2, width, 1, fg);
        }
    }

    draw_cursor(cv, fonts, theme, pane, v, cursor_style, ox, oy, default_bg, &content.mode, content.cursor, offset);

    if v.dim {
        cv.blend(v.rect.x, v.rect.y, v.rect.w, v.rect.h, default_bg, 110);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cursor(
    cv: &mut Canvas,
    fonts: &mut Fonts,
    theme: &Theme,
    pane: &Pane,
    v: &PaneView,
    cursor_style: &str,
    ox: i32,
    oy: i32,
    default_bg: u32,
    mode: &TermMode,
    cursor: alacritty_terminal::term::RenderableCursor,
    offset: i32,
) {
    let (cw, ch) = (fonts.cell_w as i32, fonts.cell_h as i32);
    if !mode.contains(TermMode::SHOW_CURSOR) || matches!(cursor.shape, CursorShape::Hidden) {
        return;
    }
    let row = cursor.point.line.0 + offset;
    if row < 0 || row >= pane.term.screen_lines() as i32 {
        return;
    }
    let x = ox + cursor.point.column.0 as i32 * cw;
    let y = oy + row * ch;
    let cc = named(NamedColor::Cursor, pane.term.colors(), theme);
    let style = if v.focused { cursor_style } else { "hollow" };
    match style {
        "beam" => cv.fill(x, y, 2, ch, cc),
        "underline" => cv.fill(x, y + ch - 2, cw, 2, cc),
        "hollow" => {
            cv.fill(x, y, cw, 1, cc);
            cv.fill(x, y + ch - 1, cw, 1, cc);
            cv.fill(x, y, 1, ch, cc);
            cv.fill(x + cw - 1, y, 1, ch, cc);
        }
        _ => {
            cv.fill(x, y, cw, ch, cc);
            let cell = &pane.term.grid()[cursor.point];
            if cell.c != ' ' && !crate::builtin::draw(cv, cell.c, x, y, cw, ch, default_bg) {
                let style = (cell.flags.contains(Flags::BOLD), cell.flags.contains(Flags::ITALIC));
                cv.glyph(fonts, cell.c, style, x, y + fonts.baseline, default_bg, (y, y + ch));
            }
        }
    }
}
