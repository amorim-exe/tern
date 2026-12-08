//! Find the URL under the mouse (plain text across wrapped lines, or OSC 8 links)
//! and open it in the default browser.
use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;

pub struct Found {
    pub start: Point,
    pub end: Point,
    pub url: String,
}

fn is_terminator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '|' | '{' | '}' | '^' | '\\' | '\0')
}

pub fn find<T>(term: &Term<T>, point: Point) -> Option<Found> {
    let grid = term.grid();
    let last = Column(term.columns() - 1);

    // OSC 8 hyperlink on this cell: extend over neighbours with the same link.
    if let Some(link) = grid[point].hyperlink() {
        let same = |p: Point| grid[p].hyperlink().is_some_and(|h| h.uri() == link.uri());
        let (mut start, mut end) = (point, point);
        while start.column.0 > 0 && same(Point::new(start.line, start.column - 1)) {
            start.column -= 1;
        }
        while end.column < last && same(Point::new(end.line, end.column + 1)) {
            end.column += 1;
        }
        return Some(Found { start, end, url: link.uri().to_string() });
    }

    // Logical line = this row plus the rows it is soft-wrapped with.
    let wraps = |l: Line| grid[l][last].flags.contains(Flags::WRAPLINE);
    let mut top = point.line;
    while top > term.topmost_line() && wraps(top - 1) {
        top -= 1;
    }
    let mut bottom = point.line;
    while bottom < term.bottommost_line() && wraps(bottom) {
        bottom += 1;
    }
    let mut cells: Vec<(Point, char)> = Vec::new();
    let mut l = top;
    while l <= bottom {
        for c in 0..term.columns() {
            let p = Point::new(l, Column(c));
            let cell = &grid[p];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            cells.push((p, cell.c));
        }
        l += 1;
    }
    let chars: Vec<char> = cells.iter().map(|(_, c)| *c).collect();
    let at = cells.iter().rposition(|(p, _)| *p <= point)?;

    // Scan every http(s):// occurrence; return the one covering `at`.
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..chars.len().min(i + 8)].iter().collect();
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            i += 1;
            continue;
        };
        let mut end = i + scheme;
        while end < chars.len() && !is_terminator(chars[end]) {
            end += 1;
        }
        // Trim trailing punctuation and unbalanced closing brackets.
        loop {
            let Some(&c) = chars.get(end.wrapping_sub(1)) else { break };
            let span = &chars[i..end];
            let unbalanced = |open: char, close: char| {
                c == close && span.iter().filter(|&&x| x == close).count() > span.iter().filter(|&&x| x == open).count()
            };
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?') || unbalanced('(', ')') || unbalanced('[', ']') {
                end -= 1;
            } else {
                break;
            }
        }
        if end > i + scheme && at >= i && at < end {
            return Some(Found {
                start: cells[i].0,
                end: cells[end - 1].0,
                url: chars[i..end].iter().collect(),
            });
        }
        i = end.max(i + 1);
    }
    None
}

/// Open in the default browser. Only http(s) URLs, so terminal output can't launch programs.
pub fn open(url: &str) {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (op, file) = (wide("open"), wide(url));
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let child = std::process::Command::new(opener)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        // Reap it in the background so it doesn't linger as a zombie.
        if let Ok(mut c) = child {
            std::thread::spawn(move || c.wait());
        }
    }
}

/// Open a local file with its default app (text editor for config.toml).
pub fn open_file(path: &std::path::Path) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &std::ffi::OsStr| {
            use std::os::windows::ffi::OsStrExt;
            s.encode_wide().chain(Some(0)).collect::<Vec<u16>>()
        };
        let op = wide("open".as_ref());
        let file = wide(path.as_os_str());
        let r = ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        // No app registered for .toml: fall back to Notepad.
        if r as isize <= 32 {
            let notepad = wide("notepad.exe".as_ref());
            ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), notepad.as_ptr(), file.as_ptr(), std::ptr::null(), SW_SHOWNORMAL);
        }
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let child = std::process::Command::new(opener)
            .arg(path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut c) = child {
            std::thread::spawn(move || c.wait());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::vte::ansi::Processor;

    struct Size(usize, usize);
    impl Dimensions for Size {
        fn total_lines(&self) -> usize { self.1 }
        fn screen_lines(&self) -> usize { self.1 }
        fn columns(&self) -> usize { self.0 }
    }

    fn term(text: &str, cols: usize) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &Size(cols, 5), VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut t, text.as_bytes());
        t
    }

    #[test]
    fn plain_url_trims_punctuation() {
        let t = term("see (https://example.com/a_(b)), ok", 80);
        let f = find(&t, Point::new(Line(0), Column(10))).unwrap();
        assert_eq!(f.url, "https://example.com/a_(b)");
        assert!(find(&t, Point::new(Line(0), Column(1))).is_none());
    }

    #[test]
    fn url_across_wrapped_lines() {
        let t = term("xx https://example.com/very/long/path", 20);
        let f = find(&t, Point::new(Line(1), Column(3))).unwrap();
        assert_eq!(f.url, "https://example.com/very/long/path");
        assert_eq!(f.start, Point::new(Line(0), Column(3)));
    }

    #[test]
    fn osc8_link() {
        let t = term("\x1b]8;;https://osc.example/\x07click\x1b]8;;\x07 here", 80);
        let f = find(&t, Point::new(Line(0), Column(2))).unwrap();
        assert_eq!(f.url, "https://osc.example/");
        assert_eq!((f.start.column.0, f.end.column.0), (0, 4));
    }
}
