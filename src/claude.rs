//! Claude Code token usage for the status bar.
//!
//! When a `claude` process runs inside one of Tern's panes, read its session
//! transcript (`~/.claude/projects/<cwd-slug>/<session>.jsonl`) and add up the
//! `usage` of every assistant message. The file is read incrementally: only
//! bytes appended since the last sample are scanned.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    fn add(&mut self, o: &Usage) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }
    fn sub(&mut self, o: &Usage) {
        self.input -= o.input;
        self.output -= o.output;
        self.cache_read -= o.cache_read;
        self.cache_write -= o.cache_write;
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClaudeStatus {
    /// Session totals.
    pub total: Usage,
    /// Tokens in the context window of the latest request (input + cache read + cache write).
    pub context: u64,
    pub model: String,
}

/// Running totals for one transcript file.
#[derive(Default)]
struct Session {
    path: PathBuf,
    offset: u64,
    /// One assistant message can be logged on several lines; keep the latest usage per id.
    by_id: HashMap<String, Usage>,
    status: ClaudeStatus,
}

#[derive(Default)]
pub struct Tracker {
    session: Option<Session>,
}

impl Tracker {
    /// `pane_pids`: the shell process of every pane. None = Claude isn't running in Tern.
    pub fn sample(&mut self, pane_pids: &[u32]) -> Option<ClaudeStatus> {
        let Some(proc_) = proc::find_claude(pane_pids) else {
            self.session = None;
            return None;
        };
        let path = newest_transcript(proc_.cwd.as_deref())?;
        if self.session.as_ref().is_none_or(|s| s.path != path) {
            self.session = Some(Session { path, ..Default::default() });
        }
        let s = self.session.as_mut().unwrap();
        s.read_new();
        Some(s.status.clone())
    }
}

impl Session {
    fn read_new(&mut self) {
        let Ok(mut f) = fs::File::open(&self.path) else { return };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            // Rewritten/truncated: start over.
            *self = Session { path: self.path.clone(), ..Default::default() };
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut buf = Vec::with_capacity((len - self.offset) as usize);
        if f.take(len - self.offset).read_to_end(&mut buf).is_err() {
            return;
        }
        // Only complete lines; a partial last line is read again next time.
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else { return };
        for line in buf[..=end].split(|&b| b == b'\n') {
            self.line(line);
        }
        self.offset += end as u64 + 1;
    }

    fn line(&mut self, line: &[u8]) {
        let Ok(line) = std::str::from_utf8(line) else { return };
        if !line.contains(r#""type":"assistant""#) {
            return;
        }
        let Some(usage) = parse_usage(line) else { return };
        let id = field_str(line, r#""id":"msg_"#).map(|s| format!("msg_{s}")).unwrap_or_default();
        if let Some(old) = self.by_id.insert(id, usage) {
            self.status.total.sub(&old);
        }
        self.status.total.add(&usage);
        self.status.context = usage.input + usage.cache_read + usage.cache_write;
        if let Some(m) = field_str(line, r#""model":""#) {
            if !m.starts_with('<') {
                self.status.model = m.to_string();
            }
        }
    }
}

/// Text after `key` up to the next unescaped quote.
fn field_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let start = line.find(key)? + key.len();
    let rest = &line[start..];
    Some(&rest[..rest.find('"')?])
}

fn field_num(obj: &str, key: &str) -> u64 {
    obj.find(key)
        .map(|i| &obj[i + key.len()..])
        .map(|r| r.bytes().take_while(u8::is_ascii_digit).fold(0u64, |n, d| n * 10 + (d - b'0') as u64))
        .unwrap_or(0)
}

/// Inside the raw JSON, quotes in message text are escaped, so these unescaped
/// keys only match the real `usage` object.
fn parse_usage(line: &str) -> Option<Usage> {
    let start = line.find(r#""usage":{"#)?;
    let obj = &line[start..];
    // The usage object is short; don't scan the rest of a possibly huge line.
    // (Cut on a char boundary: text after it can be any UTF-8.)
    let mut end = obj.len().min(1024);
    while !obj.is_char_boundary(end) {
        end -= 1;
    }
    let obj = &obj[..end];
    Some(Usage {
        input: field_num(obj, r#""input_tokens":"#),
        output: field_num(obj, r#""output_tokens":"#),
        cache_read: field_num(obj, r#""cache_read_input_tokens":"#),
        cache_write: field_num(obj, r#""cache_creation_input_tokens":"#),
    })
}

fn claude_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    crate::config::home_dir().map(|h| h.join(".claude"))
}

/// Claude Code names project folders after the working directory with every
/// non-alphanumeric character replaced by '-' (C:\Users\me -> C--Users-me).
fn slug(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn newest_jsonl(dir: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "jsonl") {
            if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                    *best = Some((t, p));
                }
            }
        }
    }
}

/// The session being written right now: newest transcript in the project folder of
/// Claude's working directory, or across all projects when the cwd is unknown.
fn newest_transcript(cwd: Option<&Path>) -> Option<PathBuf> {
    let projects = claude_dir()?.join("projects");
    let mut best = None;
    if let Some(cwd) = cwd {
        newest_jsonl(&projects.join(slug(cwd)), &mut best);
    }
    if best.is_none() {
        for e in fs::read_dir(&projects).ok()?.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                newest_jsonl(&e.path(), &mut best);
            }
        }
    }
    best.map(|(_, p)| p)
}

pub struct ClaudeProc {
    pub cwd: Option<PathBuf>,
}

/// Breadth-first search from the pane shells through (pid, parent) pairs.
fn descendants(roots: &[u32], parent_of: &[(u32, u32)]) -> HashSet<u32> {
    let mut set: HashSet<u32> = roots.iter().copied().collect();
    loop {
        let before = set.len();
        for &(pid, ppid) in parent_of {
            if set.contains(&ppid) {
                set.insert(pid);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

#[cfg(windows)]
mod proc {
    use super::{descendants, ClaudeProc};
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    pub fn find_claude(roots: &[u32]) -> Option<ClaudeProc> {
        if roots.is_empty() {
            return None;
        }
        let mut procs: Vec<(u32, u32, String)> = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                procs.push((e.th32ProcessID, e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        let pairs: Vec<(u32, u32)> = procs.iter().map(|(p, pp, _)| (*p, *pp)).collect();
        let tree = descendants(roots, &pairs);
        // Native installs run claude.exe. (The working directory of another process
        // isn't readable here, so the newest transcript is used.)
        procs
            .iter()
            .any(|(pid, _, name)| tree.contains(pid) && name.eq_ignore_ascii_case("claude.exe"))
            .then_some(ClaudeProc { cwd: None })
    }
}

#[cfg(unix)]
mod proc {
    use super::{descendants, ClaudeProc};
    use std::fs;

    pub fn find_claude(roots: &[u32]) -> Option<ClaudeProc> {
        if roots.is_empty() {
            return None;
        }
        // (pid, ppid, comm) from /proc/<pid>/stat; comm is in parentheses and may contain spaces.
        let mut procs: Vec<(u32, u32, String)> = Vec::new();
        for e in fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let Ok(stat) = fs::read_to_string(e.path().join("stat")) else { continue };
            let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else { continue };
            let comm = stat[open + 1..close].to_string();
            let ppid = stat[close + 1..].split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            procs.push((pid, ppid, comm));
        }
        let pairs: Vec<(u32, u32)> = procs.iter().map(|(p, pp, _)| (*p, *pp)).collect();
        let tree = descendants(roots, &pairs);
        let is_claude = |pid: u32, comm: &str| {
            comm == "claude"
                || (comm.starts_with("node")
                    && fs::read(format!("/proc/{pid}/cmdline"))
                        .is_ok_and(|c| c.split(|&b| b == 0).any(|a| a.ends_with(b"claude") || a.ends_with(b"claude-code/cli.js"))))
        };
        let (pid, ..) = procs.iter().find(|(pid, _, comm)| tree.contains(pid) && is_claude(*pid, comm))?;
        Some(ClaudeProc { cwd: fs::read_link(format!("/proc/{pid}/cwd")).ok() })
    }
}

#[cfg(not(any(windows, unix)))]
mod proc {
    pub fn find_claude(_: &[u32]) -> Option<super::ClaudeProc> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usage_and_dedups_by_message_id() {
        let mut s = Session::default();
        let a1 = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","id":"msg_A","content":[{"type":"text","text":"fake \"usage\":{\"input_tokens\":999}"}],"usage":{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":10}}}"#;
        let a2 = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","id":"msg_A","usage":{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":50}}}"#;
        let b = r#"{"type":"assistant","message":{"model":"claude-opus-5-5","id":"msg_B","usage":{"input_tokens":3,"cache_creation_input_tokens":0,"cache_read_input_tokens":1200,"output_tokens":7}}}"#;
        let user = r#"{"type":"user","message":{"content":"\"usage\":{\"input_tokens\":5}"}}"#;
        for l in [a1, a2, user, b] {
            s.line(l.as_bytes());
        }
        assert_eq!(s.status.total, Usage { input: 5, output: 57, cache_read: 2200, cache_write: 100 });
        assert_eq!(s.status.context, 3 + 1200);
        assert_eq!(s.status.model, "claude-opus-5-5");
    }

    #[test]
    fn multibyte_text_after_usage_does_not_panic() {
        let mut line = String::from(r#"{"type":"assistant","message":{"id":"msg_X","usage":{"input_tokens":1,"output_tokens":2}},"x":""#);
        line.push_str(&"═".repeat(2000));
        line.push_str(r#""}"#);
        for shift in 0..3 {
            let l = format!("{}{line}", " ".repeat(shift));
            let mut s = Session::default();
            s.line(l.as_bytes());
            assert_eq!(s.status.total.output, 2);
        }
    }

    #[test]
    fn slug_matches_claude_code() {
        assert_eq!(slug(Path::new(r"C:\Users\Jota")), "C--Users-Jota");
        assert_eq!(slug(Path::new("/home/me/my.project")), "-home-me-my-project");
    }
}
