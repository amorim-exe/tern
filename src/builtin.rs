//! Box drawing, block elements and Powerline arrows drawn procedurally so they
//! fill the whole cell and line up perfectly (like iTerm2's built-in glyphs).
use crate::render::Canvas;

const N: u8 = 0; // none
const L: u8 = 1; // light
const H: u8 = 2; // heavy
const D: u8 = 3; // double

/// Arms (up, right, down, left) for the box-drawing characters we draw ourselves.
fn box_arms(c: char) -> Option<[u8; 4]> {
    Some(match c {
        '─' => [N, L, N, L],
        '━' => [N, H, N, H],
        '│' => [L, N, L, N],
        '┃' => [H, N, H, N],
        '┌' | '╭' => [N, L, L, N],
        '┏' => [N, H, H, N],
        '┐' | '╮' => [N, N, L, L],
        '┓' => [N, N, H, H],
        '└' | '╰' => [L, L, N, N],
        '┗' => [H, H, N, N],
        '┘' | '╯' => [L, N, N, L],
        '┛' => [H, N, N, H],
        '├' => [L, L, L, N],
        '┣' => [H, H, H, N],
        '┤' => [L, N, L, L],
        '┫' => [H, N, H, H],
        '┬' => [N, L, L, L],
        '┳' => [N, H, H, H],
        '┴' => [L, L, N, L],
        '┻' => [H, H, N, H],
        '┼' => [L, L, L, L],
        '╋' => [H, H, H, H],
        '═' => [N, D, N, D],
        '║' => [D, N, D, N],
        '╔' => [N, D, D, N],
        '╗' => [N, N, D, D],
        '╚' => [D, D, N, N],
        '╝' => [D, N, N, D],
        '╠' => [D, D, D, N],
        '╣' => [D, N, D, D],
        '╦' => [N, D, D, D],
        '╩' => [D, D, N, D],
        '╬' => [D, D, D, D],
        '╴' => [N, N, N, L],
        '╵' => [L, N, N, N],
        '╶' => [N, L, N, N],
        '╷' => [N, N, L, N],
        '╸' => [N, N, N, H],
        '╹' => [H, N, N, N],
        '╺' => [N, H, N, N],
        '╻' => [N, N, H, N],
        _ => return None,
    })
}

/// Draw `c` into the cell at (x, y). Returns false if `c` isn't a built-in glyph.
pub fn draw(cv: &mut Canvas, c: char, x: i32, y: i32, cw: i32, ch: i32, fg: u32) -> bool {
    if let Some(arms) = box_arms(c) {
        draw_box(cv, arms, x, y, cw, ch, fg);
        return true;
    }
    match c {
        // Block elements
        '█' => cv.fill(x, y, cw, ch, fg),
        '▀' => cv.fill(x, y, cw, ch / 2, fg),
        '▄' => cv.fill(x, y + ch / 2, cw, ch - ch / 2, fg),
        '▌' => cv.fill(x, y, cw / 2, ch, fg),
        '▐' => cv.fill(x + cw / 2, y, cw - cw / 2, ch, fg),
        '▁'..='▇' => {
            let eighths = c as i32 - '▁' as i32 + 1;
            let h = ch * eighths / 8;
            cv.fill(x, y + ch - h, cw, h, fg);
        }
        '░' => cv.blend(x, y, cw, ch, fg, 64),
        '▒' => cv.blend(x, y, cw, ch, fg, 128),
        '▓' => cv.blend(x, y, cw, ch, fg, 192),
        // Powerline
        '\u{E0B0}' => triangle(cv, x, y, cw, ch, fg, true),
        '\u{E0B2}' => triangle(cv, x, y, cw, ch, fg, false),
        _ => return false,
    }
    true
}

fn draw_box(cv: &mut Canvas, arms: [u8; 4], x: i32, y: i32, cw: i32, ch: i32, fg: u32) {
    let t = (cw / 8).max(1); // light stroke width
    let [up, right, down, left] = arms;
    if arms.contains(&D) {
        draw_double(cv, arms, x, y, cw, ch, t, fg);
        return;
    }
    let sw = |w: u8| if w == H { t * 2 } else { t };
    // Thickest stroke crossing each axis decides how far the other arms reach,
    // so joints are fully covered without overshooting (no nubs).
    let vmax = sw(up).max(sw(down)) * (up.max(down) > 0) as i32;
    let hmax = sw(left).max(sw(right)) * (left.max(right) > 0) as i32;
    let cx = x + cw / 2;
    let cy = y + ch / 2;
    let (hy0, hy1) = (cy - hmax / 2, cy - hmax / 2 + hmax); // horizontal band
    let (vx0, vx1) = (cx - vmax / 2, cx - vmax / 2 + vmax); // vertical band

    if up != N {
        let w = sw(up);
        cv.fill(cx - w / 2, y, w, hy1.max(cy + w - w / 2) - y, fg);
    }
    if down != N {
        let w = sw(down);
        let top = hy0.min(cy - w / 2);
        cv.fill(cx - w / 2, top, w, y + ch - top, fg);
    }
    if left != N {
        let w = sw(left);
        cv.fill(x, cy - w / 2, vx1.max(cx + w - w / 2) - x, w, fg);
    }
    if right != N {
        let w = sw(right);
        let l = vx0.min(cx - w / 2);
        cv.fill(l, cy - w / 2, x + cw - l, w, fg);
    }
}

/// Double-line pieces (═ ║ ╔ ╦ ╬ ...): each arm is two strokes; at a joint the
/// stroke facing another arm stops at it, the outer one runs to the far stroke.
#[allow(clippy::too_many_arguments)]
fn draw_double(cv: &mut Canvas, arms: [u8; 4], x: i32, y: i32, cw: i32, ch: i32, t: i32, fg: u32) {
    let [up, right, down, left] = arms.map(|a| a != N);
    let gap = t.max(2);
    let xa = x + cw / 2 - (2 * t + gap) / 2; // left vertical stroke
    let xb = xa + t + gap; //                    right vertical stroke
    let ya = y + ch / 2 - (2 * t + gap) / 2; // top horizontal stroke
    let yb = ya + t + gap; //                    bottom horizontal stroke
    let (horiz, vert) = (left || right, up || down);

    if up {
        let end_l = if left { ya + t } else if horiz { yb + t } else { ya + t };
        let end_r = if right { ya + t } else if horiz { yb + t } else { ya + t };
        let (end_l, end_r) = if down { (if left { ya + t } else { y + ch }, if right { ya + t } else { y + ch }) } else { (end_l, end_r) };
        cv.fill(xa, y, t, end_l - y, fg);
        cv.fill(xb, y, t, end_r - y, fg);
    }
    if down {
        let st_l = if left { yb } else if horiz { ya } else { yb };
        let st_r = if right { yb } else if horiz { ya } else { yb };
        let (st_l, st_r) = if up { (if left { yb } else { st_l.min(y + ch) }, if right { yb } else { st_r.min(y + ch) }) } else { (st_l, st_r) };
        cv.fill(xa, st_l, t, y + ch - st_l, fg);
        cv.fill(xb, st_r, t, y + ch - st_r, fg);
    }
    if left {
        let end_t = if up { xa + t } else if vert { xb + t } else { xa + t };
        let end_b = if down { xa + t } else if vert { xb + t } else { xa + t };
        let (end_t, end_b) = if right { (if up { xa + t } else { x + cw }, if down { xa + t } else { x + cw }) } else { (end_t, end_b) };
        cv.fill(x, ya, end_t - x, t, fg);
        cv.fill(x, yb, end_b - x, t, fg);
    }
    if right {
        let st_t = if up { xb } else if vert { xa } else { xb };
        let st_b = if down { xb } else if vert { xa } else { xb };
        cv.fill(st_t, ya, x + cw - st_t, t, fg);
        cv.fill(st_b, yb, x + cw - st_b, t, fg);
    }
}

/// Solid Powerline arrow pointing right (`right = true`) or left.
fn triangle(cv: &mut Canvas, x: i32, y: i32, cw: i32, ch: i32, fg: u32, right: bool) {
    let half = ch as f32 / 2.0;
    for row in 0..ch {
        // Distance from the vertical center -> width of the arrow at this row.
        let d = ((row as f32 + 0.5) - half).abs();
        let w = cw as f32 * (1.0 - d / half);
        let full = w.floor() as i32;
        let frac = ((w - full as f32) * 255.0) as u32;
        if right {
            cv.fill(x, y + row, full, 1, fg);
            cv.blend(x + full, y + row, 1, 1, fg, frac);
        } else {
            cv.fill(x + cw - full, y + row, full, 1, fg);
            cv.blend(x + cw - full - 1, y + row, 1, 1, fg, frac);
        }
    }
}
