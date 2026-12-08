#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod builtin;
mod chrome;
mod config;
mod font;
mod input;
mod render;
mod status;
mod tab;

use alacritty_terminal::event::{Event as TermEvent, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Rgb;
use chrome::Hit;
use config::{Config, Loaded, Theme};
use std::time::{Duration, Instant};
use winit::window::{CursorIcon, ResizeDirection};
use font::Fonts;
use notify::Watcher;
use render::{Canvas, Layout};
use softbuffer::{Context, Surface};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tab::{SpawnOpts, Tab, TermSize};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::{Window, WindowId};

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

struct App {
    proxy: EventLoopProxy<UserEvent>,
    cfg: Config,
    theme: Theme,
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
    selecting: bool,
    focused: bool,
    /// What the mouse is over in the title bar (for hover effects).
    hover: Option<Hit>,
    /// Button pressed down; it fires on release over the same button.
    pressed: Option<Hit>,
    last_caption_click: Option<Instant>,
    clipboard: Option<arboard::Clipboard>,
    _watcher: Option<notify::RecommendedWatcher>,
    status: Option<Box<status::Snapshot>>,
    status_cfg: Arc<Mutex<config::StatusBarCfg>>,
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
        status::spawn(status_cfg.clone(), proxy.clone());
        App {
            proxy,
            keybinds: normalize_keybinds(&cfg),
            font_size: cfg.font.size,
            cfg,
            theme,
            error,
            fonts,
            scale: 1.0,
            gfx: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            mods: ModifiersState::empty(),
            mouse: (0.0, 0.0),
            selecting: false,
            focused: true,
            hover: None,
            pressed: None,
            last_caption_click: None,
            clipboard: arboard::Clipboard::new().ok(),
            _watcher: watcher,
            status: None,
            status_cfg,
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
        let s = |v: f64| (v * self.scale).round() as i32;
        let custom = self.cfg.window.custom_titlebar;
        let tab_bar_h = if custom {
            (self.fonts.cell_h as i32 + s(18.0)).max(s(38.0))
        } else if self.cfg.window.tab_bar {
            self.fonts.cell_h as i32 + s(12.0)
        } else {
            0
        };
        let btn_w = if custom { s(46.0) } else { 0 };
        let tabs_x = if custom { s(8.0) } else { 0 };
        let n = self.tabs.len().max(1) as i32;
        // Keep room for "+", the window buttons and a bit of draggable caption.
        let reserved = tabs_x + tab_bar_h + 3 * btn_w + if custom { s(48.0) } else { 0 };
        let max_tab = s(self.cfg.window.tab_width as f64);
        let maximized = self.gfx.as_ref().is_some_and(|g| g.window.is_maximized());
        Layout {
            w,
            h,
            scale: self.scale,
            pad: s(self.cfg.window.padding as f64),
            tab_bar_h,
            status_h: if self.cfg.status_bar.enabled { self.fonts.cell_h as i32 + s(10.0) } else { 0 },
            tab_w: ((w - reserved) / n).min(max_tab).max(s(60.0)),
            tabs_x,
            n_tabs: self.tabs.len() as i32,
            btn_w,
            custom,
            maximized,
        }
    }

    fn grid_size(&self) -> TermSize {
        let (w, h) = self.window_size();
        let l = self.layout();
        let cols = (w - 2 * l.pad) / self.fonts.cell_w as i32;
        let rows = (h - l.tab_bar_h - l.status_h - 2 * l.pad) / self.fonts.cell_h as i32;
        TermSize { cols: cols.max(2) as usize, rows: rows.max(1) as usize }
    }

    fn resize_all(&mut self) {
        let size = self.grid_size();
        let (cw, ch) = (self.fonts.cell_w, self.fonts.cell_h);
        for t in &mut self.tabs {
            t.resize(size, cw, ch);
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

    fn update_title(&self) {
        if let (Some(g), Some(t)) = (&self.gfx, self.tabs.get(self.active)) {
            g.window.set_title(&t.title);
        }
    }

    // ---------- tabs ----------

    fn new_tab(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        let opts = SpawnOpts {
            shell: &self.cfg.terminal.shell,
            args: &self.cfg.terminal.args,
            scrollback: self.cfg.terminal.scrollback,
        };
        match Tab::spawn(id, opts, self.grid_size(), self.proxy.clone()) {
            Ok(t) => {
                self.tabs.push(t);
                self.active = self.tabs.len() - 1;
                self.update_title();
            }
            Err(e) => self.error = Some(e),
        }
        self.redraw();
    }

    fn close_tab(&mut self, idx: usize, el: &ActiveEventLoop) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            el.exit();
            return;
        }
        if self.active >= idx && self.active > 0 {
            self.active -= 1;
        }
        self.update_title();
        self.redraw();
    }

    fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn set_active(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.update_title();
            self.redraw();
        }
    }

    // ---------- clipboard ----------

    fn copy(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        if let (Some(text), Some(cb)) = (tab.term.selection_to_string(), self.clipboard.as_mut()) {
            let _ = cb.set_text(text);
        }
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard.as_mut().and_then(|c| c.get_text().ok()) else { return };
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if tab.term.mode().contains(TermMode::BRACKETED_PASTE) {
            let clean = text.replace('\x1b', "");
            tab.write(format!("\x1b[200~{clean}\x1b[201~").as_bytes());
        } else {
            tab.write(text.as_bytes());
        }
        tab.term.scroll_display(Scroll::Bottom);
    }

    // ---------- actions ----------

    fn run_action(&mut self, action: &str, el: &ActiveEventLoop) -> bool {
        let n = self.tabs.len();
        match action {
            "new_tab" => self.new_tab(),
            "close_tab" => self.close_tab(self.active, el),
            "next_tab" if n > 0 => self.set_active((self.active + 1) % n),
            "prev_tab" if n > 0 => self.set_active((self.active + n - 1) % n),
            "copy" => self.copy(),
            "paste" => self.paste(),
            "scroll_page_up" | "scroll_page_down" | "scroll_top" | "scroll_bottom" => {
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.term.scroll_display(match action {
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
            a if a.starts_with("goto_tab_") => {
                if let Ok(i) = a["goto_tab_".len()..].parse::<usize>() {
                    self.set_active(i.saturating_sub(1));
                }
            }
            _ => return false,
        }
        true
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
                self.keybinds = normalize_keybinds(&cfg);
                *self.status_cfg.lock().unwrap() = cfg.status_bar.clone();
                self.theme = theme;
                self.cfg = cfg;
                self.error = None;
                if font_changed {
                    self.font_size = self.cfg.font.size;
                }
                // Padding / tab bar / font may have changed.
                self.rebuild_fonts();
            }
            Err(e) => self.error = Some(e),
        }
        self.redraw();
    }

    // ---------- mouse ----------

    fn point_at(&self, x: f64, y: f64) -> Option<(Point, Side)> {
        let tab = self.tabs.get(self.active)?;
        let l = self.layout();
        let (cw, ch) = (self.fonts.cell_w as f64, self.fonts.cell_h as f64);
        let rx = (x - l.pad as f64).max(0.0);
        let ry = (y - (l.tab_bar_h + l.pad) as f64).max(0.0);
        let col = ((rx / cw) as usize).min(tab.term.columns() - 1);
        let row = ((ry / ch) as usize).min(tab.term.screen_lines() - 1);
        let side = if rx % cw > cw / 2.0 { Side::Right } else { Side::Left };
        let offset = tab.term.grid().display_offset() as i32;
        Some((Point::new(Line(row as i32 - offset), Column(col)), side))
    }

    // ---------- drawing ----------

    fn paint(&mut self) {
        let layout = self.layout();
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
            render::draw_terminal(&mut cv, &mut self.fonts, &self.theme, tab, &layout, &self.cfg.cursor.style, self.focused);
        }
        status::draw(&mut cv, &mut self.fonts, &self.theme, &layout, self.status.as_deref(), &self.cfg.status_bar);
        let _ = buffer.present();
    }

    fn handle_term_event(&mut self, id: u64, ev: TermEvent) {
        let Some(i) = self.tab_index(id) else { return };
        match ev {
            TermEvent::PtyWrite(s) => self.tabs[i].write(s.as_bytes()),
            TermEvent::Title(t) => {
                self.tabs[i].title = t;
                self.update_title();
                self.redraw();
            }
            TermEvent::ResetTitle => {
                self.tabs[i].title = self.cfg.terminal.shell.trim_end_matches(".exe").to_string();
                self.update_title();
                self.redraw();
            }
            TermEvent::ColorRequest(idx, f) => {
                let theme = &self.theme;
                let tab = &mut self.tabs[i];
                let c = match tab.term.colors()[idx] {
                    Some(c) => (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32,
                    None => match idx {
                        0..=255 => theme.indexed(idx as u8),
                        256 => theme.fg,
                        257 => theme.bg,
                        _ => theme.cursor,
                    },
                };
                let rgb = Rgb { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8 };
                tab.write(f(rgb).as_bytes());
            }
            TermEvent::TextAreaSizeRequest(f) => {
                let size = self.grid_size();
                let ws = WindowSize {
                    num_lines: size.rows as u16,
                    num_cols: size.cols as u16,
                    cell_width: self.fonts.cell_w as u16,
                    cell_height: self.fonts.cell_h as u16,
                };
                self.tabs[i].write(f(ws).as_bytes());
            }
            TermEvent::ClipboardStore(_, s) => {
                if let Some(cb) = self.clipboard.as_mut() {
                    let _ = cb.set_text(s);
                }
            }
            TermEvent::ClipboardLoad(_, f) => {
                let text = self.clipboard.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default();
                self.tabs[i].write(f(&text).as_bytes());
            }
            TermEvent::Wakeup => self.redraw(),
            _ => {}
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("myterm")
            .with_decorations(!self.cfg.window.custom_titlebar)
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
        let window = Rc::new(el.create_window(attrs).expect("create window"));
        let context = Context::new(window.clone()).expect("softbuffer context");
        let surface = Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.scale = window.scale_factor();
        self.gfx = Some(Gfx { window, _context: context, surface });
        if (self.scale - 1.0).abs() > f64::EPSILON {
            self.rebuild_fonts();
        }
        self.new_tab();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::PtyData(id, bytes) => {
                if let Some(i) = self.tab_index(id) {
                    self.tabs[i].feed(&bytes);
                    if i == self.active {
                        self.redraw();
                    }
                }
            }
            UserEvent::PtyExit(id) => {
                if let Some(i) = self.tab_index(id) {
                    self.close_tab(i, el);
                }
            }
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
                self.redraw();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if let Some(chord) = input::chord_name(&event, self.mods) {
                    if let Some(action) = self.keybinds.get(&chord).cloned() {
                        if action != "none" && self.run_action(&action, el) {
                            return;
                        }
                    }
                }
                let Some(tab) = self.tabs.get_mut(self.active) else { return };
                if let Some(bytes) = input::encode(&event, self.mods, *tab.term.mode()) {
                    tab.term.selection = None;
                    tab.term.scroll_display(Scroll::Bottom);
                    tab.write(&bytes);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x, position.y);
                if self.selecting {
                    if let Some((p, side)) = self.point_at(position.x, position.y) {
                        if let Some(sel) = self.tabs[self.active].term.selection.as_mut() {
                            sel.update(p, side);
                            self.redraw();
                        }
                    }
                    return;
                }
                let hit = self.layout().hit(position.x, position.y);
                let hover = (hit != Hit::Terminal && !matches!(hit, Hit::Resize(_))).then_some(hit);
                if hover != self.hover {
                    self.hover = hover;
                    self.redraw();
                }
                if let Some(g) = &self.gfx {
                    g.window.set_cursor(match hit {
                        Hit::Terminal => CursorIcon::Text,
                        Hit::Resize(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
                        Hit::Resize(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
                        Hit::Resize(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
                        Hit::Resize(_) => CursorIcon::NeswResize,
                        _ => CursorIcon::Default,
                    });
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.hover.take().is_some() {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.mouse;
                let l = self.layout();
                let hit = l.hit(x, y);
                let on_bar = hit != Hit::Terminal;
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
                        Hit::Terminal => {
                            if let Some((p, side)) = self.point_at(x, y) {
                                let tab = &mut self.tabs[self.active];
                                tab.term.selection = Some(Selection::new(SelectionType::Simple, p, side));
                                self.selecting = true;
                                self.redraw();
                            }
                        }
                        // Buttons act on release, like native ones.
                        other => self.pressed = Some(other),
                    },
                    (MouseButton::Left, ElementState::Released) => {
                        if let Some(p) = self.pressed.take() {
                            if p == hit {
                                match p {
                                    Hit::TabClose(i) => self.close_tab(i, el),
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
                        self.selecting = false;
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            if tab.term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                                tab.term.selection = None;
                            }
                        }
                    }
                    (MouseButton::Middle, ElementState::Pressed) => {
                        if let Hit::Tab(i) | Hit::TabClose(i) = hit {
                            self.close_tab(i, el);
                        }
                    }
                    // Right click: copy if there's a selection, otherwise paste (like Windows Terminal).
                    (MouseButton::Right, ElementState::Pressed) if !on_bar => {
                        let has_sel = self.tabs.get(self.active).is_some_and(|t| t.term.selection.is_some());
                        if has_sel {
                            self.copy();
                            self.tabs[self.active].term.selection = None;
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
                let Some(tab) = self.tabs.get_mut(self.active) else { return };
                if tab.term.mode().contains(TermMode::ALT_SCREEN) {
                    // Full-screen apps (vim, less): send arrow keys instead of scrolling.
                    let key: &[u8] = if lines > 0 { b"\x1b[A" } else { b"\x1b[B" };
                    for _ in 0..lines.abs() {
                        tab.write(key);
                    }
                } else {
                    tab.term.scroll_display(Scroll::Delta(lines));
                    self.redraw();
                }
            }
            _ => {}
        }
    }
}

fn main() {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App::new(event_loop.create_proxy());
    event_loop.run_app(&mut app).expect("run");
}
