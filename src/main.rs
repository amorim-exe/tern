#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod builtin;
mod chrome;
mod claude;
mod config;
mod font;
mod input;
mod palette;
mod render;
mod status;
mod tab;
mod search;
mod mouse;
mod settings;
mod url;

use alacritty_terminal::event::{Event as TermEvent, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Rgb;
use chrome::Hit;
use config::{Config, Loaded, Theme};
use font::Fonts;
use notify::Watcher;
use render::{Canvas, Layout, PaneView};
use softbuffer::{Context, Surface};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tab::{Dir, Divider, Pane, Rect, SpawnOpts, Tab, TermSize};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

pub enum UserEvent {
    PtyData(u64, Vec<u8>),
    PtyExit(u64),
    Term(u64, TermEvent),
    ConfigChanged,
    Status(Box<status::Snapshot>),
}

struct Gfx {
    window: Rc<Window>,
    _context: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
}

/// A divider being dragged: (tab index, path to split node, split area, direction).
struct DividerDrag {
    tab: usize,
    path: Vec<bool>,
    area: Rect,
    dir: Dir,
}

/// Link under the mouse while Ctrl is held.
struct HoverUrl {
    pane: u64,
    start: Point,
    end: Point,
    url: String,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    cfg: Config,
    theme: Theme,
    /// Theme picked with next_theme (runtime only, not saved).
    theme_override: Option<String>,
    error: Option<String>,
    keybinds: HashMap<String, String>,
    fonts: Fonts,
    font_size: f32,
    scale: f64,
    gfx: Option<Gfx>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    mods: ModifiersState,
    mouse: (f64, f64),
    /// Pane where a mouse selection is in progress.
    selecting: Option<u64>,
    /// Button held down while an app gets mouse events: (pane, xterm button).
    mouse_btn: Option<(u64, u8)>,
    /// Last cell reported as motion, so moving within a cell sends nothing.
    mouse_cell: Option<(usize, usize)>,
    drag: Option<DividerDrag>,
    hover_url: Option<HoverUrl>,
    /// Find-in-scrollback box (Ctrl+Shift+F), bound to one pane.
    search: Option<search::Search>,
    /// Command palette (Ctrl+Shift+P) and settings screen (gear / Ctrl+,): modal overlays.
    palette: Option<palette::Palette>,
    settings: Option<settings::Settings>,
    focused: bool,
    /// What the mouse is over in the title bar (for hover effects).
    hover: Option<Hit>,
    /// Button pressed down; it fires on release over the same button.
    pressed: Option<Hit>,
    last_caption_click: Option<Instant>,
    /// Last click in a terminal: when, which pane, which cell, and how many in a row
    /// (1 = character, 2 = word, 3 = line selection).
    last_term_click: Option<(Instant, u64, Point, u8)>,
    /// When the bell last made a sound (a burst of BELs beeps once).
    last_beep: Option<Instant>,
    clipboard: Option<arboard::Clipboard>,
    _watcher: Option<notify::RecommendedWatcher>,
    status: Option<Box<status::Snapshot>>,
    status_cfg: Arc<Mutex<config::StatusBarCfg>>,
    /// Shell pid of every pane, shared with the status thread (claude detection).
    pane_pids: Arc<Mutex<Vec<u32>>>,
    /// Start directory for new shells (--cwd); None = home.
    cwd: Option<std::path::PathBuf>,
}

fn normalize_keybinds(cfg: &Config) -> HashMap<String, String> {
    cfg.keybinds.iter().map(|(k, v)| (input::normalize_chord(k), v.clone())).collect()
}

impl App {
    fn new(proxy: EventLoopProxy<UserEvent>) -> App {
        let (loaded, error) = match config::load() {
            Ok(l) => (l, None),
            Err(e) => (config::load_defaults(), Some(e)),
        };
        let Loaded { config: cfg, theme } = loaded;
        let (fonts, error) = match Fonts::new(&cfg.font, cfg.font.size) {
            Ok(f) => (f, error),
            Err(e) => {
                let d = config::load_defaults();
                (Fonts::new(&d.config.font, d.config.font.size).expect("default font must exist"), Some(e))
            }
        };
        let watcher = Self::watch_config(proxy.clone());
        let status_cfg = Arc::new(Mutex::new(cfg.status_bar.clone()));
        let pane_pids = Arc::new(Mutex::new(Vec::new()));
        status::spawn(status_cfg.clone(), proxy.clone(), pane_pids.clone());
        App {
            proxy,
            keybinds: normalize_keybinds(&cfg),
            font_size: cfg.font.size,
            cfg,
            theme,
            theme_override: None,
            error,
            fonts,
            scale: 1.0,
            gfx: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            mods: ModifiersState::empty(),
            mouse: (0.0, 0.0),
            selecting: None,
            mouse_btn: None,
            mouse_cell: None,
            drag: None,
            hover_url: None,
            search: None,
            palette: None,
            settings: None,
            focused: true,
            hover: None,
            pressed: None,
            last_caption_click: None,
            last_term_click: None,
            last_beep: None,
            clipboard: arboard::Clipboard::new().ok(),
            _watcher: watcher,
            status: None,
            status_cfg,
            pane_pids,
            cwd: None,
        }
    }

    fn watch_config(proxy: EventLoopProxy<UserEvent>) -> Option<notify::RecommendedWatcher> {
        let mut w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                let ours = ev.paths.iter().any(|p| p.file_name().is_some_and(|n| n == "config.toml"));
                if ours && (ev.kind.is_modify() || ev.kind.is_create()) {
                    let _ = proxy.send_event(UserEvent::ConfigChanged);
                }
            }
        })
        .ok()?;
        w.watch(&config::config_dir(), notify::RecursiveMode::NonRecursive).ok()?;
        Some(w)
    }

    // ---------- layout ----------

    fn s(&self, v: f64) -> i32 {
        (v * self.scale).round() as i32
    }

    fn window_size(&self) -> (i32, i32) {
        self.gfx
            .as_ref()
            .map(|g| {
                let s = g.window.inner_size();
                (s.width as i32, s.height as i32)
            })
            .unwrap_or((800, 600))
    }

    fn layout(&self) -> Layout {
        let (w, h) = self.window_size();
        let s = |v: f64| self.s(v);
        let custom = self.cfg.window.custom_titlebar;
        let mac = custom && self.theme.mac_buttons;
        let tab_bar_h = if custom {
            (self.fonts.cell_h as i32 + s(18.0)).max(s(38.0))
        } else if self.cfg.window.tab_bar {
            self.fonts.cell_h as i32 + s(12.0)
        } else {
            0
        };
        let btn_w = match (custom, mac) {
            (false, _) => 0,
            (true, true) => s(20.0),
            (true, false) => s(46.0),
        };
        let tabs_x = match (custom, mac) {
            (false, _) => 0,
            (true, true) => s(10.0) + 3 * btn_w + s(12.0),
            (true, false) => s(8.0),
        };
        let n = self.tabs.len().max(1) as i32;
        // Keep room for "+", the window buttons and a bit of draggable caption.
        let right_buttons = if custom && !mac { 3 * btn_w } else { 0 };
        let reserved = tabs_x + tab_bar_h + right_buttons + if custom { s(48.0) } else { 0 };
        let maximized = self.gfx.as_ref().is_some_and(|g| g.window.is_maximized());
        Layout {
            w,
            h,
            scale: self.scale,
            pad: s(self.cfg.window.padding as f64),
            tab_bar_h,
            status_h: if self.cfg.status_bar.enabled { self.fonts.cell_h as i32 + s(10.0) } else { 0 },
            tab_w: ((w - reserved) / n).min(s(self.cfg.window.tab_width as f64)).max(s(60.0)),
            tabs_x,
            n_tabs: self.tabs.len() as i32,
            btn_w,
            custom,
            mac,
            maximized,
        }
    }

    /// Area available to the panes of a tab.
    fn terminal_area(&self, l: &Layout) -> Rect {
        Rect {
            x: l.pad,
            y: l.tab_bar_h + l.pad,
            w: (l.w - 2 * l.pad).max(1),
            h: (l.h - l.tab_bar_h - l.status_h - 2 * l.pad).max(1),
        }
    }

    fn pane_gap(&self) -> i32 {
        self.s(10.0)
    }

    fn pane_layout(&self, tab: usize) -> (Vec<(u64, Rect)>, Vec<Divider>) {
        let (mut panes, mut divs) = (Vec::new(), Vec::new());
        if let Some(t) = self.tabs.get(tab) {
            let area = self.terminal_area(&self.layout());
            t.root().layout(area, self.pane_gap(), &mut panes, &mut divs, &mut Vec::new());
        }
        (panes, divs)
    }

    fn size_for(&self, r: Rect) -> TermSize {
        TermSize {
            cols: (r.w / self.fonts.cell_w as i32).max(2) as usize,
            rows: (r.h / self.fonts.cell_h as i32).max(1) as usize,
        }
    }

    fn resize_all(&mut self) {
        let (cw, ch) = (self.fonts.cell_w, self.fonts.cell_h);
        for ti in 0..self.tabs.len() {
            let (panes, _) = self.pane_layout(ti);
            for (id, rect) in panes {
                let size = self.size_for(rect);
                if let Some(p) = self.tabs[ti].find_mut(id) {
                    p.resize(size, cw, ch);
                }
            }
        }
        self.redraw();
    }

    fn rebuild_fonts(&mut self) {
        let px = self.font_size * self.scale as f32;
        match Fonts::new(&self.cfg.font, px) {
            Ok(f) => self.fonts = f,
            Err(e) => self.error = Some(e),
        }
        self.resize_all();
    }

    fn redraw(&self) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }

    /// Called whenever tabs/panes may have changed: shares pane pids with the status
    /// thread, sets the window title, and closes
    /// the search box if its pane is no longer the focused one.
    fn update_title(&mut self) {
        let mut pids = Vec::new();
        for t in &self.tabs {
            t.root().pids(&mut pids);
        }
        *self.pane_pids.lock().unwrap() = pids;
        let focused = self.tabs.get(self.active).map(|t| t.focused);
        if self.search.as_ref().is_some_and(|s| Some(s.pane) != focused) {
            self.search = None;
        }
        if let (Some(g), Some(t)) = (&self.gfx, self.tabs.get(self.active)) {
            g.window.set_title(t.title());
        }
    }

    // ---------- panes & tabs ----------

    fn active_pane(&self) -> Option<&Pane> {
        self.tabs.get(self.active).map(|t| t.focused())
    }

    fn active_pane_mut(&mut self) -> Option<&mut Pane> {
        self.tabs.get_mut(self.active).map(|t| t.focused_mut())
    }

    fn tab_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.contains(id))
    }

    fn pane_mut(&mut self, id: u64) -> Option<&mut Pane> {
        self.tabs.iter_mut().find_map(|t| t.find_mut(id))
    }

    fn spawn_pane(&mut self, size: TermSize) -> Option<Pane> {
        let id = self.next_id;
        self.next_id += 1;
        let (shell, args) = self.cfg.terminal.command();
        // Start where the focused pane is (if known), else --cwd, else home.
        let here = self.cfg.terminal.inherit_cwd.then(|| self.active_pane().and_then(|p| p.current_dir())).flatten();
        let opts = SpawnOpts {
            shell: &shell,
            args: &args,
            scrollback: self.cfg.terminal.scrollback,
            cwd: here.or_else(|| self.cwd.clone()).or_else(config::home_dir),
        };
        match Pane::spawn(id, opts, size, self.proxy.clone()) {
            Ok(p) => Some(p),
            Err(e) => {
                self.error = Some(e);
                self.redraw();
                None
            }
        }
    }

    fn new_tab(&mut self) {
        let size = self.size_for(self.terminal_area(&self.layout()));
        if let Some(p) = self.spawn_pane(size) {
            self.tabs.push(Tab::new(p));
            self.active = self.tabs.len() - 1;
            self.update_title();
        }
        self.redraw();
    }

    fn split(&mut self, dir: Dir) {
        let Some(cur) = self.active_pane() else { return };
        let mut size = TermSize { cols: cur.term.columns(), rows: cur.term.screen_lines() };
        match dir {
            Dir::Right => size.cols = (size.cols / 2).max(2),
            Dir::Down => size.rows = (size.rows / 2).max(1),
        }
        if let Some(p) = self.spawn_pane(size) {
            self.tabs[self.active].split(dir, p);
            self.resize_all();
            self.update_title();
        }
    }

    fn close_pane(&mut self, id: u64, el: &ActiveEventLoop) {
        let Some(ti) = self.tab_of(id) else { return };
        if self.selecting == Some(id) {
            self.selecting = None;
        }
        if self.hover_url.as_ref().is_some_and(|h| h.pane == id) {
            self.hover_url = None;
        }
        if self.tabs[ti].remove(id) {
            self.remove_tab(ti, el);
        } else {
            self.resize_all();
            self.update_title();
        }
    }

    fn remove_tab(&mut self, idx: usize, el: &ActiveEventLoop) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        self.drag = None;
        self.selecting = None;
        self.hover_url = None;
        if self.tabs.is_empty() {
            el.exit();
            return;
        }
        if self.active >= idx && self.active > 0 {
            self.active -= 1;
        }
        self.update_title();
        self.resize_all();
    }

    fn set_active(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.tabs[i].bell = false;
            self.hover_url = None;
            self.update_title();
            self.redraw();
        }
    }

    fn focus_pane(&mut self, id: u64) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            if t.focused != id && t.contains(id) {
                t.focused = id;
                self.update_title();
                self.redraw();
            }
        }
    }

    /// Move focus to the nearest pane in a direction ("left", "right", "up", "down").
    fn focus_dir(&mut self, dir: &str) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let (panes, _) = self.pane_layout(self.active);
        let Some(&(_, cur)) = panes.iter().find(|(id, _)| *id == t.focused) else { return };
        let (cx, cy) = cur.center();
        let best = panes
            .iter()
            .filter(|(id, _)| *id != t.focused)
            .filter_map(|(id, r)| {
                let (rx, ry) = r.center();
                // distance along the direction, and how far off-axis
                let (main, off) = match dir {
                    "left" if r.x + r.w <= cur.x => (cur.x - (r.x + r.w), (ry - cy).abs()),
                    "right" if r.x >= cur.x + cur.w => (r.x - (cur.x + cur.w), (ry - cy).abs()),
                    "up" if r.y + r.h <= cur.y => (cur.y - (r.y + r.h), (rx - cx).abs()),
                    "down" if r.y >= cur.y + cur.h => (r.y - (cur.y + cur.h), (rx - cx).abs()),
                    _ => return None,
                };
                Some((main + off, *id))
            })
            .min();
        if let Some((_, id)) = best {
            self.focus_pane(id);
        }
    }

    fn pane_at(&self, x: f64, y: f64) -> Option<(u64, Rect)> {
        let (panes, _) = self.pane_layout(self.active);
        panes.into_iter().find(|(_, r)| r.contains(x, y))
    }

    fn divider_at(&self, x: f64, y: f64) -> Option<Divider> {
        let (_, divs) = self.pane_layout(self.active);
        divs.into_iter().find(|d| d.hit.contains(x, y))
    }

    /// Grid point under (x, y) inside a pane, clamped to the grid.
    fn point_in(&self, id: u64, x: f64, y: f64) -> Option<(Point, Side)> {
        let (panes, _) = self.pane_layout(self.active);
        let (_, r) = panes.into_iter().find(|(pid, _)| *pid == id)?;
        let pane = self.tabs[self.active].root().find(id)?;
        let (cw, ch) = (self.fonts.cell_w as f64, self.fonts.cell_h as f64);
        let rx = (x - r.x as f64).max(0.0);
        let ry = (y - r.y as f64).max(0.0);
        let col = ((rx / cw) as usize).min(pane.term.columns() - 1);
        let row = ((ry / ch) as usize).min(pane.term.screen_lines() - 1);
        let side = if rx % cw > cw / 2.0 { Side::Right } else { Side::Left };
        let offset = pane.term.grid().display_offset() as i32;
        Some((Point::new(Line(row as i32 - offset), Column(col)), side))
    }

    /// Screen cell (col, row) under (x, y) in pane `id`, clamped to the pane: what apps see.
    fn cell_in(&self, id: u64, x: f64, y: f64) -> Option<(usize, usize)> {
        let (p, _) = self.point_in(id, x, y)?;
        let offset = self.tabs[self.active].root().find(id)?.term.grid().display_offset() as i32;
        Some((p.column.0, (p.line.0 + offset) as usize))
    }

    /// Pane under (x, y) whose app has mouse reporting on. Shift bypasses it, so you
    /// can still select text in htop or vim.
    fn mouse_app(&self, x: f64, y: f64) -> Option<u64> {
        if self.mods.shift_key() || self.palette.is_some() || self.settings.is_some() {
            return None;
        }
        let (id, _) = self.pane_at(x, y)?;
        let pane = self.tabs[self.active].root().find(id)?;
        pane.term.mode().intersects(TermMode::MOUSE_MODE).then_some(id)
    }

    /// Send a mouse event to pane `id` if its app asked for this kind of event.
    fn send_mouse(&mut self, id: u64, button: u8, pressed: bool, motion: bool, x: f64, y: f64) {
        let Some((col, row)) = self.cell_in(id, x, y) else { return };
        if motion {
            if self.mouse_cell == Some((col, row)) {
                return;
            }
            self.mouse_cell = Some((col, row));
        }
        let mods = mouse::mods(self.mods);
        let Some(pane) = self.pane_mut(id) else { return };
        let mode = *pane.term.mode();
        if !mouse::wants(mode, button, motion) {
            return;
        }
        if let Some(bytes) = mouse::encode(button, pressed, motion, mods, col, row, mode) {
            pane.write(&bytes);
        }
    }

    /// Button press/release over the terminal, for apps with mouse reporting.
    /// Returns true if the event went to the app.
    fn mouse_button_to_app(&mut self, button: MouseButton, state: ElementState, hit: Hit) -> bool {
        let b = match button {
            MouseButton::Left => mouse::LEFT,
            MouseButton::Middle => mouse::MIDDLE,
            MouseButton::Right => mouse::RIGHT,
            _ => return false,
        };
        let (x, y) = self.mouse;
        if state == ElementState::Released {
            return match self.mouse_btn {
                Some((id, held)) if held == b => {
                    self.mouse_btn = None;
                    self.send_mouse(id, b, false, false, x, y);
                    true
                }
                _ => false,
            };
        }
        if hit != Hit::Terminal || self.divider_at(x, y).is_some() {
            return false;
        }
        let Some(id) = self.mouse_app(x, y) else { return false };
        // Ctrl+click on a link still opens it.
        if b == mouse::LEFT && self.mods.control_key() {
            self.update_hover_url();
            if self.hover_url.is_some() {
                return false;
            }
        }
        self.focus_pane(id);
        if let Some(p) = self.pane_mut(id) {
            p.term.selection = None;
        }
        self.mouse_cell = self.cell_in(id, x, y);
        self.mouse_btn = Some((id, b));
        self.send_mouse(id, b, true, false, x, y);
        self.redraw();
        true
    }

    /// Recompute the Ctrl+hover link. Returns true if it changed.
    fn update_hover_url(&mut self) -> bool {
        let old = self.hover_url.as_ref().map(|h| (h.pane, h.start, h.end));
        self.hover_url = None;
        if self.mods.control_key() && self.drag.is_none() && self.selecting.is_none() {
            let (x, y) = self.mouse;
            if let Some((id, _)) = self.pane_at(x, y) {
                if let Some((p, _)) = self.point_in(id, x, y) {
                    let pane = self.tabs[self.active].root().find(id).unwrap();
                    if let Some(f) = url::find(&pane.term, p) {
                        self.hover_url = Some(HoverUrl { pane: id, start: f.start, end: f.end, url: f.url });
                    }
                }
            }
        }
        old != self.hover_url.as_ref().map(|h| (h.pane, h.start, h.end))
    }

    // ---------- clipboard ----------

    fn copy(&mut self) {
        let Some(text) = self.active_pane().and_then(|p| p.term.selection_to_string()) else { return };
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(text);
        }
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) else { return };
        let Some(pane) = self.active_pane_mut() else { return };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if pane.term.mode().contains(TermMode::BRACKETED_PASTE) {
            let clean = text.replace('\x1b', "");
            pane.write(format!("\x1b[200~{clean}\x1b[201~").as_bytes());
        } else {
            pane.write(text.as_bytes());
        }
        pane.term.scroll_display(Scroll::Bottom);
    }

    // ---------- themes ----------

    fn next_theme(&mut self) {
        let names: Vec<&str> = config::PRESETS.iter().map(|(n, _)| *n).collect();
        let cur = names.iter().position(|n| *n == self.theme.name).unwrap_or(0);
        let next = names[(cur + 1) % names.len()].to_string();
        match self.cfg.theme.resolve(&next) {
            Ok(t) => {
                self.theme = t;
                self.theme_override = Some(next);
            }
            Err(e) => self.error = Some(e),
        }
        self.redraw();
    }

    // ---------- search ----------

    fn open_search(&mut self) {
        let Some(id) = self.tabs.get(self.active).map(|t| t.focused) else { return };
        // Seed with a single-line selection, like most editors.
        let seed = self
            .active_pane()
            .and_then(|p| p.term.selection_to_string())
            .filter(|s| !s.is_empty() && !s.contains('\n'));
        match (&mut self.search, seed) {
            (Some(s), Some(seed)) if s.pane == id => s.query = seed,
            (Some(s), None) if s.pane == id => {}
            (_, seed) => self.search = Some(search::Search::new(id, seed.unwrap_or_default())),
        }
        self.refresh_search();
    }

    fn refresh_search(&mut self) {
        let Some(s) = self.search.as_mut() else { return };
        if let Some(pane) = self.tabs.iter_mut().find_map(|t| t.find_mut(s.pane)) {
            s.set_query(pane);
        }
        self.redraw();
    }

    fn step_search(&mut self, up: bool) {
        let Some(s) = self.search.as_mut() else { return };
        if let Some(pane) = self.tabs.iter_mut().find_map(|t| t.find_mut(s.pane)) {
            s.step(pane, up);
        }
        self.redraw();
    }

    /// Keys while the search box is open. Returns true if the key was consumed.
    fn search_key(&mut self, event: &winit::event::KeyEvent) -> bool {
        if self.search.is_none() {
            return false;
        }
        let shift = self.mods.shift_key();
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.search = None;
                self.redraw();
            }
            // Enter / F3 = older match, Shift = newer.
            Key::Named(NamedKey::Enter | NamedKey::F3) => self.step_search(!shift),
            Key::Named(NamedKey::ArrowUp) => self.step_search(true),
            Key::Named(NamedKey::ArrowDown) => self.step_search(false),
            Key::Named(NamedKey::Backspace) => {
                let s = self.search.as_mut().unwrap();
                if self.mods.control_key() {
                    s.query.clear();
                } else {
                    s.query.pop();
                }
                self.refresh_search();
            }
            // Let shortcuts (tab switching, Ctrl+Shift+F...) through.
            _ if self.mods.control_key() && !self.mods.alt_key() => return false,
            _ => {
                let Some(text) = event.text.as_ref().filter(|t| !t.chars().any(char::is_control)) else {
                    return true; // swallow other keys; don't type into the shell
                };
                self.search.as_mut().unwrap().query.push_str(text);
                self.refresh_search();
            }
        }
        true
    }

    // ---------- actions ----------

    fn run_action(&mut self, action: &str, el: &ActiveEventLoop) -> bool {
        let n = self.tabs.len();
        match action {
            "new_tab" => self.new_tab(),
            "close_tab" => self.remove_tab(self.active, el),
            "close_pane" => {
                if let Some(id) = self.tabs.get(self.active).map(|t| t.focused) {
                    self.close_pane(id, el);
                }
            }
            "split_right" => self.split(Dir::Right),
            "split_down" => self.split(Dir::Down),
            "focus_left" => self.focus_dir("left"),
            "focus_right" => self.focus_dir("right"),
            "focus_up" => self.focus_dir("up"),
            "focus_down" => self.focus_dir("down"),
            "next_tab" if n > 0 => self.set_active((self.active + 1) % n),
            "prev_tab" if n > 0 => self.set_active((self.active + n - 1) % n),
            "next_theme" => self.next_theme(),
            "search" => self.open_search(),
            "copy" => self.copy(),
            "paste" => self.paste(),
            "scroll_page_up" | "scroll_page_down" | "scroll_top" | "scroll_bottom" => {
                if let Some(p) = self.active_pane_mut() {
                    p.term.scroll_display(match action {
                        "scroll_page_up" => Scroll::PageUp,
                        "scroll_page_down" => Scroll::PageDown,
                        "scroll_top" => Scroll::Top,
                        _ => Scroll::Bottom,
                    });
                }
                self.redraw();
            }
            "font_bigger" => {
                self.font_size = (self.font_size + 1.0).min(72.0);
                self.rebuild_fonts();
            }
            "font_smaller" => {
                self.font_size = (self.font_size - 1.0).max(6.0);
                self.rebuild_fonts();
            }
            "font_reset" => {
                self.font_size = self.cfg.font.size;
                self.rebuild_fonts();
            }
            "command_palette" => {
                self.settings = None;
                self.palette = match self.palette {
                    Some(_) => None,
                    None => {
                        let names: Vec<&str> = config::PRESETS.iter().map(|(n, _)| *n).collect();
                        Some(palette::Palette::new(&self.keybinds, &names, &self.theme.name))
                    }
                };
                self.redraw();
            }
            "settings" => {
                self.palette = None;
                self.settings = match self.settings {
                    Some(_) => None,
                    None => Some(settings::Settings::new()),
                };
                self.redraw();
            }
            "open_config" => url::open_file(&config::config_path()),
            a if a.starts_with("set_theme:") => {
                let name = &a["set_theme:".len()..];
                self.apply_change(settings::Change::Set("theme", "preset", format!("\"{name}\"")), el);
            }
            a if a.starts_with("goto_tab_") => {
                if let Ok(i) = a["goto_tab_".len()..].parse::<usize>() {
                    self.set_active(i.saturating_sub(1));
                }
            }
            _ => return false,
        }
        true
    }

    // ---------- palette & settings ----------

    /// Save a setting to config.toml and apply it now (the watcher would too, a bit later).
    fn apply_change(&mut self, c: settings::Change, el: &ActiveEventLoop) {
        match c {
            settings::Change::Set(section, key, value) => match config::set_value(section, key, &value) {
                Ok(()) => self.reload_config(),
                Err(e) => {
                    self.error = Some(e);
                    self.redraw();
                }
            },
            settings::Change::Action(a) => {
                self.run_action(a, el);
            }
        }
    }

    fn settings_change(&mut self, i: usize, dir: i32, el: &ActiveEventLoop) {
        let c = self.settings.as_ref().and_then(|s| s.change(&self.cfg, &self.theme, i, dir));
        if let Some(c) = c {
            self.apply_change(c, el);
        }
        self.redraw();
    }

    /// Keys while the palette or settings screen is open. Returns true if consumed.
    fn overlay_key(&mut self, event: &winit::event::KeyEvent, el: &ActiveEventLoop) -> bool {
        let ctrl = self.mods.control_key();
        // The overlay's own toggle chord closes it.
        let chord = input::chord_name(event, self.mods);
        let bound = chord.and_then(|c| self.keybinds.get(&c).cloned());
        if let Some(p) = self.palette.as_mut() {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => self.palette = None,
                _ if bound.as_deref() == Some("command_palette") => self.palette = None,
                Key::Named(NamedKey::ArrowUp) => p.step(-1),
                Key::Named(NamedKey::ArrowDown) => p.step(1),
                Key::Named(NamedKey::PageUp) => p.step(-5),
                Key::Named(NamedKey::PageDown) => p.step(5),
                Key::Named(NamedKey::Tab) => p.step(if self.mods.shift_key() { -1 } else { 1 }),
                Key::Named(NamedKey::Enter) => {
                    let action = p.action(None);
                    self.palette = None;
                    if let Some(a) = action {
                        self.run_action(&a, el);
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    if ctrl {
                        p.query.clear();
                    } else {
                        p.query.pop();
                    }
                    p.filter();
                }
                _ if bound.as_deref() == Some("paste") => {
                    if let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                        p.query.push_str(text.lines().next().unwrap_or(""));
                        p.filter();
                    }
                }
                _ => {
                    if let Some(text) = event.text.as_ref().filter(|t| !t.chars().any(char::is_control)) {
                        if !ctrl || self.mods.alt_key() {
                            p.query.push_str(text);
                            p.filter();
                        }
                    }
                }
            }
            self.redraw();
            return true;
        }
        if let Some(s) = self.settings.as_mut() {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => self.settings = None,
                _ if bound.as_deref() == Some("settings") => self.settings = None,
                Key::Named(NamedKey::ArrowUp) => s.step(-1),
                Key::Named(NamedKey::ArrowDown) => s.step(1),
                Key::Named(NamedKey::Tab) => s.step(if self.mods.shift_key() { -1 } else { 1 }),
                Key::Named(NamedKey::ArrowLeft) => {
                    let i = s.selected;
                    self.settings_change(i, -1, el);
                }
                Key::Named(NamedKey::ArrowRight | NamedKey::Enter | NamedKey::Space) => {
                    let i = s.selected;
                    self.settings_change(i, 1, el);
                }
                Key::Character(c) if c == " " => {
                    let i = s.selected;
                    self.settings_change(i, 1, el);
                }
                _ => {}
            }
            self.redraw();
            return true;
        }
        false
    }

    /// Left click while an overlay is open. Returns true if it was handled.
    fn overlay_click(&mut self, x: f64, y: f64, el: &ActiveEventLoop) -> bool {
        if let Some(p) = self.palette.as_ref() {
            if !p.panel.contains(x, y) {
                self.palette = None;
            } else if let Some(&(_, k)) = p.rows.iter().find(|(r, _)| r.contains(x, y)) {
                let action = p.action(Some(k));
                self.palette = None;
                if let Some(a) = action {
                    self.run_action(&a, el);
                }
            }
            self.redraw();
            return true;
        }
        if let Some(s) = self.settings.as_mut() {
            match s.click(x, y) {
                settings::Click::Outside | settings::Click::Close => self.settings = None,
                settings::Click::Change(i, dir) => self.settings_change(i, dir, el),
                settings::Click::Select | settings::Click::Nothing => {}
            }
            self.redraw();
            return true;
        }
        false
    }

    fn reload_config(&mut self) {
        match config::load() {
            Ok(Loaded { config: cfg, theme }) => {
                let font_changed = cfg.font != self.cfg.font;
                if cfg.window.custom_titlebar != self.cfg.window.custom_titlebar {
                    if let Some(g) = &self.gfx {
                        g.window.set_decorations(!cfg.window.custom_titlebar);
                    }
                }
                // Editing [theme] in the file takes over from a Ctrl+Alt+T pick.
                if cfg.theme != self.cfg.theme {
                    self.theme_override = None;
                }
                self.theme = match &self.theme_override {
                    Some(name) => cfg.theme.resolve(name).unwrap_or(theme),
                    None => theme,
                };
                self.keybinds = normalize_keybinds(&cfg);
                *self.status_cfg.lock().unwrap() = cfg.status_bar.clone();
                self.cfg = cfg;
                self.error = None;
                if font_changed {
                    self.font_size = self.cfg.font.size;
                }
                // Padding / bars / font may have changed.
                self.rebuild_fonts();
            }
            Err(e) => self.error = Some(e),
        }
        self.redraw();
    }

    // ---------- drawing ----------

    fn paint(&mut self) {
        let layout = self.layout();
        let (panes, divs) = self.pane_layout(self.active);
        let term_area = self.terminal_area(&layout);
        let Some(g) = self.gfx.as_mut() else { return };
        let size = g.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if g.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = g.surface.buffer_mut() else { return };
        let mut cv = Canvas { buf: &mut buffer, w: size.width as usize, h: size.height as usize };
        cv.fill(0, 0, cv.w as i32, cv.h as i32, self.theme.bg);
        chrome::draw(&mut cv, &mut self.fonts, &self.theme, &self.tabs, self.active, &layout, self.hover, self.focused, self.error.as_deref());
        if let Some(tab) = self.tabs.get(self.active) {
            let split = panes.len() > 1;
            for (id, rect) in &panes {
                let Some(pane) = tab.root().find(*id) else { continue };
                let is_focused = *id == tab.focused;
                let search = self.search.as_mut().filter(|s| s.pane == *id);
                let (matches, current) = match search {
                    Some(s) => {
                        if s.dirty {
                            s.recompute(pane);
                        }
                        s.visible(pane)
                    }
                    None => (Vec::new(), None),
                };
                let view = PaneView {
                    rect: *rect,
                    focused: self.focused && is_focused,
                    dim: split && !is_focused && self.cfg.panes.dim_inactive,
                    url: self.hover_url.as_ref().filter(|h| h.pane == *id).map(|h| (h.start, h.end)),
                    matches,
                    current,
                };
                render::draw_terminal(&mut cv, &mut self.fonts, &self.theme, pane, &view, &self.cfg.cursor.style);
                if let Some(s) = self.search.as_ref().filter(|s| s.pane == *id) {
                    search::draw_bar(&mut cv, &mut self.fonts, &self.theme, *rect, s, self.scale);
                }
            }
            // Divider lines centered in the gaps.
            let line = chrome::blend_color(self.theme.bg, self.theme.fg, 45);
            for d in &divs {
                match d.dir {
                    Dir::Right => cv.fill(d.hit.x + d.hit.w / 2, d.hit.y, 1, d.hit.h, line),
                    Dir::Down => cv.fill(d.hit.x, d.hit.y + d.hit.h / 2, d.hit.w, 1, line),
                }
            }
        }
        let gear_hover = self.hover == Some(Hit::Settings) || self.settings.is_some();
        status::draw(&mut cv, &mut self.fonts, &self.theme, &layout, self.status.as_deref(), &self.cfg.status_bar, gear_hover);
        if let Some(p) = self.palette.as_mut() {
            p.draw(&mut cv, &mut self.fonts, &self.theme, term_area, self.scale);
        }
        if let Some(s) = self.settings.as_mut() {
            let all = Rect { x: 0, y: layout.tab_bar_h, w: layout.w, h: layout.h - layout.tab_bar_h - layout.status_h };
            s.draw(&mut cv, &mut self.fonts, &self.theme, &self.cfg, all, self.scale);
        }
        let alpha = (self.cfg.window.opacity.clamp(0.3, 1.0) * 255.0).round() as u32;
        render::apply_opacity(cv.buf, self.theme.bg, alpha);
        let _ = buffer.present();
    }

    /// BEL from a pane: mark its tab if it's out of sight, flash the taskbar, optional beep.
    fn ring_bell(&mut self, id: u64) {
        let Some(ti) = self.tab_of(id) else { return };
        let bell = &self.cfg.bell;
        let seen = self.focused && ti == self.active;
        if bell.tab_marker && !seen && !self.tabs[ti].bell {
            self.tabs[ti].bell = true;
            self.redraw();
        }
        if bell.attention && !self.focused {
            if let Some(g) = &self.gfx {
                g.window.request_user_attention(Some(winit::window::UserAttentionType::Informational));
            }
        }
        if bell.sound && self.last_beep.is_none_or(|t| t.elapsed() >= Duration::from_millis(200)) {
            self.last_beep = Some(Instant::now());
            beep();
        }
    }

    fn handle_term_event(&mut self, id: u64, ev: TermEvent) {
        if let TermEvent::Bell = ev {
            return self.ring_bell(id);
        }
        let theme = self.theme.clone();
        let shell = self.cfg.terminal.command().0.trim_end_matches(".exe").to_string();
        let (cw, ch) = (self.fonts.cell_w as u16, self.fonts.cell_h as u16);
        let Some(pane) = self.pane_mut(id) else { return };
        match ev {
            TermEvent::PtyWrite(s) => pane.write(s.as_bytes()),
            TermEvent::Title(t) => {
                pane.title = t;
                self.update_title();
                self.redraw();
            }
            TermEvent::ResetTitle => {
                pane.title = shell;
                self.update_title();
                self.redraw();
            }
            TermEvent::ColorRequest(idx, f) => {
                let c = match pane.term.colors()[idx] {
                    Some(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
                    None => match idx {
                        0..=255 => theme.indexed(idx as u8),
                        256 => theme.fg,
                        257 => theme.bg,
                        _ => theme.cursor,
                    },
                };
                let rgb = Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 };
                pane.write(f(rgb).as_bytes());
            }
            TermEvent::TextAreaSizeRequest(f) => {
                let ws = WindowSize {
                    num_lines: pane.term.screen_lines() as u16,
                    num_cols: pane.term.columns() as u16,
                    cell_width: cw,
                    cell_height: ch,
                };
                pane.write(f(ws).as_bytes());
            }
            TermEvent::ClipboardStore(_, s) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let _ = cb.set_text(s);
                }
            }
            TermEvent::ClipboardLoad(_, f) => {
                let text = self.clipboard.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
                if let Some(pane) = self.pane_mut(id) {
                    pane.write(f(&text).as_bytes());
                }
            }
            TermEvent::Wakeup => self.redraw(),
            _ => {}
        }
    }

    // ---------- mouse ----------

    fn on_cursor_moved(&mut self, x: f64, y: f64) {
        self.mouse = (x, y);
        if let Some(d) = &self.drag {
            let ratio = match d.dir {
                Dir::Right => (x as f32 - d.area.x as f32) / d.area.w as f32,
                Dir::Down => (y as f32 - d.area.y as f32) / d.area.h as f32,
            }
            .clamp(0.1, 0.9);
            let (ti, path) = (d.tab, d.path.clone());
            if let Some(r) = self.tabs.get_mut(ti).and_then(|t| t.root_mut().ratio_at(&path)) {
                *r = ratio;
            }
            self.resize_all();
            return;
        }
        if let Some((id, b)) = self.mouse_btn {
            self.send_mouse(id, b, true, true, x, y);
            return;
        }
        if let Some(id) = self.selecting {
            if let Some((p, side)) = self.point_in(id, x, y) {
                if let Some(sel) = self.pane_mut(id).and_then(|pane| pane.term.selection.as_mut()) {
                    sel.update(p, side);
                    self.redraw();
                }
            }
            return;
        }
        let hit = self.layout().hit(x, y);
        if hit == Hit::Terminal {
            if let Some(id) = self.mouse_app(x, y) {
                self.send_mouse(id, mouse::NONE, true, true, x, y);
            }
        }
        let hover = (hit != Hit::Terminal && !matches!(hit, Hit::Resize(_) | Hit::StatusBar)).then_some(hit);
        if hover != self.hover {
            self.hover = hover;
            self.redraw();
        }
        if self.update_hover_url() {
            self.redraw();
        }
        let divider = (hit == Hit::Terminal).then(|| self.divider_at(x, y)).flatten();
        let cursor = match hit {
            Hit::Terminal if self.hover_url.is_some() => CursorIcon::Pointer,
            Hit::Terminal => match divider.map(|d| d.dir) {
                Some(Dir::Right) => CursorIcon::EwResize,
                Some(Dir::Down) => CursorIcon::NsResize,
                None => CursorIcon::Text,
            },
            Hit::Resize(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
            Hit::Resize(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
            Hit::Resize(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
            Hit::Resize(_) => CursorIcon::NeswResize,
            _ => CursorIcon::Default,
        };
        if let Some(g) = &self.gfx {
            g.window.set_cursor(cursor);
        }
    }

    fn on_left_press_terminal(&mut self, x: f64, y: f64) {
        if let Some(d) = self.divider_at(x, y) {
            self.drag = Some(DividerDrag { tab: self.active, path: d.path, area: d.area, dir: d.dir });
            return;
        }
        let Some((id, _)) = self.pane_at(x, y) else { return };
        self.focus_pane(id);
        if self.mods.control_key() {
            self.update_hover_url();
            if let Some(h) = &self.hover_url {
                url::open(&h.url);
                return;
            }
        }
        if let Some((p, side)) = self.point_in(id, x, y) {
            // Clicks on the same cell within 400 ms count up: 2 selects the word, 3 the line.
            let clicks = match self.last_term_click {
                Some((t, pid, lp, n)) if pid == id && lp == p && t.elapsed() < Duration::from_millis(400) => n % 3 + 1,
                _ => 1,
            };
            self.last_term_click = Some((Instant::now(), id, p, clicks));
            let ty = match clicks {
                2 => SelectionType::Semantic,
                3 => SelectionType::Lines,
                _ => SelectionType::Simple,
            };
            if let Some(pane) = self.pane_mut(id) {
                pane.term.selection = Some(Selection::new(ty, p, side));
            }
            self.selecting = Some(id);
            self.redraw();
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("Tern")
            .with_decorations(!self.cfg.window.custom_titlebar)
            // Always transparent so window.opacity can change live; paint() sets the alpha.
            .with_transparent(true)
            .with_inner_size(LogicalSize::new(self.cfg.window.width, self.cfg.window.height));
        #[cfg(windows)]
        {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            use winit::window::Icon;
            // Icon #1 is embedded by build.rs (assets/icon.ico).
            attrs = attrs
                .with_window_icon(Icon::from_resource(1, None).ok())
                .with_taskbar_icon(Icon::from_resource(1, None).ok())
                // Keep the native drop shadow without the native title bar.
                .with_undecorated_shadow(true);
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            use winit::window::Icon;
            // App id / WM_CLASS must match tern.desktop so docks group and theme it.
            attrs = WindowAttributesExtWayland::with_name(attrs, "tern", "tern");
            attrs = WindowAttributesExtX11::with_name(attrs, "tern", "tern");
            // 64x64 RGBA generated by tools/icongen (X11 shows it; Wayland uses the .desktop icon).
            let rgba = include_bytes!("../assets/icon-64.rgba").to_vec();
            attrs = attrs.with_window_icon(Icon::from_rgba(rgba, 64, 64).ok());
        }
        let window = Rc::new(el.create_window(attrs).expect("create window"));
        let context = Context::new(window.clone()).expect("softbuffer context");
        let surface = Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.scale = window.scale_factor();
        self.gfx = Some(Gfx { window, _context: context, surface });
        if (self.scale - 1.0).abs() > f64::EPSILON {
            self.rebuild_fonts();
        }
        self.new_tab();
        for action in self.cfg.window.startup_actions.clone() {
            self.run_action(&action, el);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::PtyData(id, bytes) => {
                let visible = self.tabs.get(self.active).is_some_and(|t| t.contains(id));
                if let Some(p) = self.pane_mut(id) {
                    p.feed(&bytes);
                    if let Some(s) = self.search.as_mut().filter(|s| s.pane == id) {
                        s.dirty = true;
                    }
                    if visible {
                        self.redraw();
                    }
                }
            }
            UserEvent::PtyExit(id) => self.close_pane(id, el),
            UserEvent::Term(id, ev) => self.handle_term_event(id, ev),
            UserEvent::ConfigChanged => self.reload_config(),
            UserEvent::Status(snap) => {
                self.status = Some(snap);
                if self.cfg.status_bar.enabled {
                    self.redraw();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::Resized(_) => self.resize_all(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor;
                self.rebuild_fonts();
            }
            WindowEvent::Focused(f) => {
                self.focused = f;
                if f {
                    if let Some(t) = self.tabs.get_mut(self.active) {
                        t.bell = false;
                    }
                }
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                if self.update_hover_url() {
                    self.redraw();
                    if let Some(g) = &self.gfx {
                        if self.hover_url.is_some() {
                            g.window.set_cursor(CursorIcon::Pointer);
                        } else {
                            g.window.set_cursor(CursorIcon::Text);
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if self.overlay_key(&event, el) || self.search_key(&event) {
                    return;
                }
                if let Some(chord) = input::chord_name(&event, self.mods) {
                    if let Some(action) = self.keybinds.get(&chord).cloned() {
                        // Paste goes into the search box while it's open.
                        if action == "paste" && self.search.is_some() {
                            if let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) {
                                let line = text.lines().next().unwrap_or("").to_string();
                                self.search.as_mut().unwrap().query.push_str(&line);
                                self.refresh_search();
                            }
                            return;
                        }
                        if action != "none" && self.run_action(&action, el) {
                            return;
                        }
                    }
                }
                if self.search.is_some() {
                    return; // never type into the shell while searching
                }
                let mods = self.mods;
                let Some(pane) = self.active_pane_mut() else { return };
                if let Some(bytes) = input::encode(&event, mods, *pane.term.mode()) {
                    pane.term.selection = None;
                    pane.term.scroll_display(Scroll::Bottom);
                    pane.write(&bytes);
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.on_cursor_moved(position.x, position.y),
            WindowEvent::CursorLeft { .. } => {
                if self.hover.take().is_some() | self.hover_url.take().is_some() {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.mouse;
                let hit = self.layout().hit(x, y);
                if self.mouse_button_to_app(button, state, hit) {
                    return;
                }
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => match hit {
                        Hit::Resize(dir) => {
                            if let Some(g) = &self.gfx {
                                let _ = g.window.drag_resize_window(dir);
                            }
                        }
                        Hit::Caption => {
                            let double = self.last_caption_click.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                            self.last_caption_click = Some(Instant::now());
                            if let Some(g) = &self.gfx {
                                if double {
                                    self.last_caption_click = None;
                                    g.window.set_maximized(!g.window.is_maximized());
                                } else {
                                    let _ = g.window.drag_window();
                                }
                            }
                        }
                        Hit::Tab(i) => self.set_active(i),
                        _ if self.overlay_click(x, y, el) => {}
                        Hit::Settings => {
                            self.run_action("settings", el);
                        }
                        Hit::Terminal => self.on_left_press_terminal(x, y),
                        Hit::StatusBar => {}
                        // Buttons act on release, like native ones.
                        other => self.pressed = Some(other),
                    },
                    (MouseButton::Left, ElementState::Released) => {
                        self.drag = None;
                        if let Some(p) = self.pressed.take() {
                            if p == hit {
                                match p {
                                    Hit::TabClose(i) => self.remove_tab(i, el),
                                    Hit::NewTab => self.new_tab(),
                                    Hit::Close => el.exit(),
                                    Hit::Minimize => {
                                        if let Some(g) = &self.gfx {
                                            g.window.set_minimized(true);
                                        }
                                    }
                                    Hit::Maximize => {
                                        if let Some(g) = &self.gfx {
                                            g.window.set_maximized(!g.window.is_maximized());
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if let Some(id) = self.selecting.take() {
                            if let Some(pane) = self.pane_mut(id) {
                                if pane.term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                                    pane.term.selection = None;
                                }
                            }
                        }
                    }
                    (MouseButton::Middle, ElementState::Pressed) => {
                        if let Hit::Tab(i) | Hit::TabClose(i) = hit {
                            self.remove_tab(i, el);
                        }
                    }
                    // Right click: copy if there's a selection, otherwise paste (like Windows Terminal).
                    (MouseButton::Right, ElementState::Pressed) if hit == Hit::Terminal => {
                        if let Some((id, _)) = self.pane_at(x, y) {
                            self.focus_pane(id);
                        }
                        let has_sel = self.active_pane().is_some_and(|p| p.term.selection.is_some());
                        if has_sel {
                            self.copy();
                            if let Some(p) = self.active_pane_mut() {
                                p.term.selection = None;
                            }
                        } else {
                            self.paste();
                        }
                        self.redraw();
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => (p.y / self.fonts.cell_h as f64) as i32,
                };
                if lines == 0 {
                    return;
                }
                let (x, y) = self.mouse;
                if let Some(id) = self.mouse_app(x, y) {
                    let b = if lines > 0 { mouse::WHEEL_UP } else { mouse::WHEEL_DOWN };
                    for _ in 0..lines.abs() {
                        self.send_mouse(id, b, true, false, x, y);
                    }
                    return;
                }
                let id = self.pane_at(x, y).map(|(id, _)| id).or(self.tabs.get(self.active).map(|t| t.focused));
                let Some(pane) = id.and_then(|id| self.pane_mut(id)) else { return };
                let mode = *pane.term.mode();
                if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                    // Full-screen apps without mouse reporting (less, man): arrow keys instead.
                    let key: &[u8] = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                        (true, true) => b"\x1bOA",
                        (true, false) => b"\x1b[A",
                        (false, true) => b"\x1bOB",
                        (false, false) => b"\x1b[B",
                    };
                    for _ in 0..lines.abs() {
                        pane.write(key);
                    }
                } else {
                    pane.term.scroll_display(Scroll::Delta(lines));
                    self.redraw();
                }
            }
            _ => {}
        }
    }
}

const HELP: &str = "Tern - fast, tiny, customizable terminal

usage: tern [--cwd DIR] [DIR]

  -d, --cwd DIR   start shells in DIR (default: home)
  -v, --version   print version
  -h, --help      this help

config: %APPDATA%\\tern\\config.toml (Windows), ~/.config/tern/config.toml (Linux)";

/// System bell sound.
#[cfg(windows)]
fn beep() {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_OK;
    unsafe { MessageBeep(MB_OK) };
}

/// System bell sound via libcanberra (the desktop's sound theme), if installed.
#[cfg(not(windows))]
fn beep() {
    std::thread::spawn(|| {
        let _ = std::process::Command::new("canberra-gtk-play")
            .args(["-i", "bell"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

fn main() {
    let mut cwd = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("-v" | "--version") => {
                println!("tern {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            Some("-h" | "--help") => {
                println!("{HELP}");
                return;
            }
            Some("-d" | "--cwd") => cwd = args.next().map(std::path::PathBuf::from),
            _ => cwd = Some(std::path::PathBuf::from(a)),
        }
    }
    // Ignore a bad directory rather than failing to start.
    let cwd = cwd.filter(|d| d.is_dir());

    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(event_loop.create_proxy());
    app.cwd = cwd;
    event_loop.run_app(&mut app).expect("run");
}
