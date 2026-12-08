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

pub struct Tab {
    pub id: u64,
    pub term: Term<Listener>,
    pub title: String,
    parser: Processor,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}

pub struct SpawnOpts<'a> {
    pub shell: &'a str,
    pub args: &'a [String],
    pub scrollback: usize,
}

impl Tab {
    pub fn spawn(
        id: u64,
        opts: SpawnOpts,
        size: TermSize,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<Tab, String> {
        let pair = native_pty_system()
            .openpty(PtySize { rows: size.rows as u16, cols: size.cols as u16, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("openpty: {e}"))?;

        let mut cmd = CommandBuilder::new(opts.shell);
        for a in opts.args {
            cmd.arg(a);
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            cmd.cwd(home);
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

        Ok(Tab {
            id,
            term,
            title: opts.shell.trim_end_matches(".exe").to_string(),
            parser: Processor::new(),
            writer,
            master: pair.master,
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

impl Drop for Tab {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}
