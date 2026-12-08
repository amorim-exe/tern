use crate::UserEvent;
use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::{Config as TermConfig, Term};
use alacritty_terminal::vte::ansi::Processor;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use winit::event_loop::EventLoopProxy;

/// Forwards terminal events (title changes, replies to the shell...) to the main loop.
pub struct Listener {
    id: u64,
    proxy: EventLoopProxy<UserEvent>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.proxy.send_event(UserEvent::Term(self.id, event));
    }
}

#[derive(Clone, Copy)]
pub struct TermSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct Pane {
    pub id: u64,
    pub term: Term<Listener>,
    pub title: String,
    /// Shell process id (used to find programs running in this pane).
    pub pid: Option<u32>,
    parser: Processor,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}

pub struct SpawnOpts<'a> {
    pub shell: &'a str,
    pub args: &'a [String],
    pub scrollback: usize,
    /// Start directory (None = inherit).
    pub cwd: Option<std::path::PathBuf>,
}

impl Pane {
    pub fn spawn(
        id: u64,
        opts: SpawnOpts,
        size: TermSize,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<Pane, String> {
        let pair = native_pty_system()
            .openpty(PtySize { rows: size.rows as u16, cols: size.cols as u16, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("openpty: {e}"))?;

        let mut cmd = CommandBuilder::new(opts.shell);
        for a in opts.args {
            cmd.arg(a);
        }
        if let Some(dir) = opts.cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let child = pair.slave.spawn_command(cmd).map_err(|e| format!("spawn '{}': {e}", opts.shell))?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        // Reader thread: PTY output -> main loop.
        let p = proxy.clone();
        std::thread::Builder::new()
            .name(format!("pty-{id}"))
            .stack_size(64 * 1024)
            .spawn(move || {
                let mut buf = vec![0u8; 32 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if p.send_event(UserEvent::PtyData(id, buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = p.send_event(UserEvent::PtyExit(id));
            })
            .map_err(|e| e.to_string())?;

        let config = TermConfig { scrolling_history: opts.scrollback, ..TermConfig::default() };
        let term = Term::new(config, &size, Listener { id, proxy });

        Ok(Pane {
            id,
            term,
            title: opts.shell.trim_end_matches(".exe").to_string(),
            parser: Processor::new(),
            writer,
            master: pair.master,
            pid: child.process_id(),
            child,
        })
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn resize(&mut self, size: TermSize, cell_w: u32, cell_h: u32) {
        self.term.resize(size);
        let _ = self.master.resize(PtySize {
            rows: size.rows as u16,
            cols: size.cols as u16,
            pixel_width: (size.cols as u32 * cell_w) as u16,
            pixel_height: (size.rows as u32 * cell_h) as u16,
        });
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

// ---------------------------------------------------------------------------
// Split panes: each tab is a binary tree of panes.

/// `Right` = new pane to the right (vertical divider); `Down` = new pane below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Right,
    Down,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x as f64 && x < (self.x + self.w) as f64 && y >= self.y as f64 && y < (self.y + self.h) as f64
    }
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

pub enum Node {
    Leaf(Box<Pane>),
    Split { dir: Dir, ratio: f32, a: Box<Node>, b: Box<Node> },
}

/// A draggable divider between two panes.
pub struct Divider {
    /// Gap between the panes (also the mouse hit area).
    pub hit: Rect,
    /// Whole area of the split, used to turn the mouse position into a ratio.
    pub area: Rect,
    pub dir: Dir,
    /// Path from the root to the split node (false = a, true = b).
    pub path: Vec<bool>,
}

fn split_rect(r: Rect, dir: Dir, ratio: f32, gap: i32) -> (Rect, Rect, Rect) {
    match dir {
        Dir::Right => {
            let aw = ((r.w - gap) as f32 * ratio).round() as i32;
            (
                Rect { w: aw, ..r },
                Rect { x: r.x + aw + gap, w: r.w - aw - gap, ..r },
                Rect { x: r.x + aw, w: gap, ..r },
            )
        }
        Dir::Down => {
            let ah = ((r.h - gap) as f32 * ratio).round() as i32;
            (
                Rect { h: ah, ..r },
                Rect { y: r.y + ah + gap, h: r.h - ah - gap, ..r },
                Rect { y: r.y + ah, h: gap, ..r },
            )
        }
    }
}

impl Node {
    pub fn find(&self, id: u64) -> Option<&Pane> {
        match self {
            Node::Leaf(p) => (p.id == id).then_some(&**p),
            Node::Split { a, b, .. } => a.find(id).or_else(|| b.find(id)),
        }
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut Pane> {
        match self {
            Node::Leaf(p) => (p.id == id).then_some(&mut **p),
            Node::Split { a, b, .. } => match a.find_mut(id) {
                Some(p) => Some(p),
                None => b.find_mut(id),
            },
        }
    }

    /// Shell process ids of every pane in this subtree.
    pub fn pids(&self, out: &mut Vec<u32>) {
        match self {
            Node::Leaf(p) => out.extend(p.pid),
            Node::Split { a, b, .. } => {
                a.pids(out);
                b.pids(out);
            }
        }
    }

    pub fn first_id(&self) -> u64 {
        match self {
            Node::Leaf(p) => p.id,
            Node::Split { a, .. } => a.first_id(),
        }
    }

    /// Compute every pane's rectangle and every divider inside `r`.
    pub fn layout(&self, r: Rect, gap: i32, panes: &mut Vec<(u64, Rect)>, divs: &mut Vec<Divider>, path: &mut Vec<bool>) {
        match self {
            Node::Leaf(p) => panes.push((p.id, r)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, rb, rd) = split_rect(r, *dir, *ratio, gap);
                divs.push(Divider { hit: rd, area: r, dir: *dir, path: path.clone() });
                path.push(false);
                a.layout(ra, gap, panes, divs, path);
                path.pop();
                path.push(true);
                b.layout(rb, gap, panes, divs, path);
                path.pop();
            }
        }
    }

    /// Replace leaf `target` with a split of itself and `new`.
    pub fn split(self, target: u64, dir: Dir, new: Box<Pane>) -> Node {
        let mut new = Some(new);
        self.split_inner(target, dir, &mut new)
    }

    fn split_inner(self, target: u64, dir: Dir, new: &mut Option<Box<Pane>>) -> Node {
        match self {
            Node::Leaf(p) if p.id == target && new.is_some() => Node::Split {
                dir,
                ratio: 0.5,
                a: Box::new(Node::Leaf(p)),
                b: Box::new(Node::Leaf(new.take().unwrap())),
            },
            Node::Split { dir: d, ratio, a, b } => Node::Split {
                dir: d,
                ratio,
                a: Box::new(a.split_inner(target, dir, new)),
                b: Box::new(b.split_inner(target, dir, new)),
            },
            leaf => leaf,
        }
    }

    /// Remove leaf `target`; its sibling takes the parent's place. None = tree is now empty.
    pub fn remove(self, target: u64) -> Option<Node> {
        match self {
            Node::Leaf(p) if p.id == target => None,
            Node::Split { dir, ratio, a, b } => match (a.remove(target), b.remove(target)) {
                (Some(a), Some(b)) => Some(Node::Split { dir, ratio, a: Box::new(a), b: Box::new(b) }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
            leaf => Some(leaf),
        }
    }

    pub fn ratio_at(&mut self, path: &[bool]) -> Option<&mut f32> {
        match (self, path.split_first()) {
            (Node::Split { ratio, .. }, None) => Some(ratio),
            (Node::Split { a, b, .. }, Some((&right, rest))) => {
                if right { b.ratio_at(rest) } else { a.ratio_at(rest) }
            }
            _ => None,
        }
    }
}

pub struct Tab {
    root: Option<Node>,
    pub focused: u64,
    /// A pane rang the bell while the tab was out of sight; cleared when it's viewed.
    pub bell: bool,
}

impl Tab {
    pub fn new(p: Pane) -> Tab {
        Tab { focused: p.id, root: Some(Node::Leaf(Box::new(p))), bell: false }
    }

    pub fn root(&self) -> &Node {
        self.root.as_ref().expect("tab has panes")
    }

    pub fn root_mut(&mut self) -> &mut Node {
        self.root.as_mut().expect("tab has panes")
    }

    pub fn focused(&self) -> &Pane {
        self.root().find(self.focused).expect("focused pane exists")
    }

    pub fn focused_mut(&mut self) -> &mut Pane {
        let id = self.focused;
        self.root_mut().find_mut(id).expect("focused pane exists")
    }

    pub fn find_mut(&mut self, id: u64) -> Option<&mut Pane> {
        self.root_mut().find_mut(id)
    }

    pub fn contains(&self, id: u64) -> bool {
        self.root().find(id).is_some()
    }

    pub fn title(&self) -> &str {
        &self.focused().title
    }

    pub fn split(&mut self, dir: Dir, p: Pane) {
        let id = p.id;
        let root = self.root.take().expect("tab has panes");
        self.root = Some(root.split(self.focused, dir, Box::new(p)));
        self.focused = id;
    }

    /// Remove a pane. Returns true if the tab is now empty.
    pub fn remove(&mut self, id: u64) -> bool {
        let root = self.root.take().expect("tab has panes");
        self.root = root.remove(id);
        match &self.root {
            None => true,
            Some(r) => {
                if self.focused == id || r.find(self.focused).is_none() {
                    self.focused = r.first_id();
                }
                false
            }
        }
    }
}
