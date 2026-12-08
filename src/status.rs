//! Bottom status bar with live system info (i3status-style).
//! A background thread samples the system; the UI formats it with the current config.
use crate::config::{StatusBarCfg, Theme};
use crate::font::Fonts;
use crate::render::{Canvas, Layout};
use crate::UserEvent;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use winit::event_loop::EventLoopProxy;

#[derive(Clone, Default, Debug)]
pub struct Net {
    pub ip: String,
    pub mbps: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Snapshot {
    pub ipv6: Option<String>,
    pub wifi: Option<Net>,
    pub ethernet: Option<Net>,
    /// None = no battery. (percent, charging)
    pub battery: Option<(u8, bool)>,
    pub disk_free: Option<u64>,
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub self_mem: u64,
    /// (year, month, day, hour, minute, second)
    pub time: (u16, u16, u16, u16, u16, u16),
    /// Claude Code usage, when claude runs in one of the panes.
    pub claude: Option<crate::claude::ClaudeStatus>,
}

/// Start the sampler thread. The shared config lets it pick up interval/disk changes.
/// `pane_pids`: shell process of every pane, kept current by the UI (for the claude item).
pub fn spawn(cfg: Arc<Mutex<StatusBarCfg>>, proxy: EventLoopProxy<UserEvent>, pane_pids: Arc<Mutex<Vec<u32>>>) {
    let _ = std::thread::Builder::new()
        .name("status".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut sampler = sys::Sampler::default();
            let mut claude = crate::claude::Tracker::default();
            let mut tick: u64 = 0;
            loop {
                let (enabled, interval, disk, want_claude) = {
                    let c = cfg.lock().unwrap();
                    (c.enabled, c.interval_ms.max(250), crate::config::resolve_disk(&c.disk), c.items.iter().any(|i| i == "claude"))
                };
                if enabled {
                    // Network changes rarely: refresh it every ~5 s.
                    let refresh_net = tick % (5000 / interval).max(1) == 0;
                    let mut snap = sampler.sample(&disk, refresh_net);
                    if want_claude {
                        let pids = pane_pids.lock().unwrap().clone();
                        snap.claude = claude.sample(&pids);
                    }
                    if proxy.send_event(UserEvent::Status(Box::new(snap))).is_err() {
                        return;
                    }
                    tick += 1;
                }
                std::thread::sleep(Duration::from_millis(interval));
            }
        });
}

#[derive(Clone, Copy)]
enum Tone {
    Normal,
    Good,
    Warn,
    Bad,
    Accent,
}

fn human(bytes: u64) -> String {
    let b = bytes as f64;
    const K: f64 = 1024.0;
    if b >= K * K * K * K {
        format!("{:.1} TiB", b / (K * K * K * K))
    } else if b >= K * K * K {
        format!("{:.1} GiB", b / (K * K * K))
    } else {
        format!("{:.1} MiB", b / (K * K))
    }
}

/// Token counts: 950, 12.3k, 1.20M.
fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.2}M", n as f64 / 1e6),
    }
}

fn format_time(fmt: &str, t: (u16, u16, u16, u16, u16, u16)) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&format!("{:04}", t.0)),
            Some('m') => out.push_str(&format!("{:02}", t.1)),
            Some('d') => out.push_str(&format!("{:02}", t.2)),
            Some('H') => out.push_str(&format!("{:02}", t.3)),
            Some('M') => out.push_str(&format!("{:02}", t.4)),
            Some('S') => out.push_str(&format!("{:02}", t.5)),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

fn segments(s: &Snapshot, cfg: &StatusBarCfg) -> Vec<(String, Tone)> {
    let net = |label: &str, n: &Option<Net>| match n {
        Some(n) => (format!("{label}: {} ({} Mbit/s)", n.ip, n.mbps), Tone::Good),
        None => (format!("{label}: down"), Tone::Bad),
    };
    cfg.items
        .iter()
        .filter_map(|item| {
            Some(match item.as_str() {
                "ipv6" => match &s.ipv6 {
                    Some(ip) => (ip.clone(), Tone::Good),
                    None => ("no IPv6".into(), Tone::Bad),
                },
                "wifi" => net("W", &s.wifi),
                "ethernet" => net("E", &s.ethernet),
                "battery" => match s.battery {
                    None => ("No battery".into(), Tone::Normal),
                    Some((p, charging)) => {
                        let tone = if charging || p >= 30 {
                            Tone::Good
                        } else if p >= 15 {
                            Tone::Warn
                        } else {
                            Tone::Bad
                        };
                        (format!("BAT {p}%{}", if charging { " ⚡" } else { "" }), tone)
                    }
                },
                "disk" => (s.disk_free.map(human).unwrap_or_else(|| "disk ?".into()), Tone::Normal),
                "cpu" => (format!("CPU {:>3.0}%", s.cpu), if s.cpu > 85.0 { Tone::Warn } else { Tone::Normal }),
                "memory" => {
                    let tone = if s.mem_total > 0 && s.mem_used * 10 > s.mem_total * 9 { Tone::Warn } else { Tone::Normal };
                    (format!("{} / {}", human(s.mem_used), human(s.mem_total)), tone)
                }
                "tern" | "myterm" => (format!("tern {}", human(s.self_mem)), Tone::Normal),
                // Shown only while Claude Code runs in a pane.
                "claude" => {
                    let c = s.claude.as_ref()?;
                    let t = &c.total;
                    let text = format!(
                        "Claude in {} out {} cache {} ctx {}",
                        tokens(t.input + t.cache_write),
                        tokens(t.output),
                        tokens(t.cache_read),
                        tokens(c.context)
                    );
                    (text, Tone::Accent)
                }
                "datetime" => (format_time(&cfg.time_format, s.time), Tone::Normal),
                _ => return None,
            })
        })
        .collect()
}

/// Settings gear: a ring of teeth around a body with a hole.
fn draw_gear(cv: &mut Canvas, cx: f32, cy: f32, r: f32, color: u32, hole: u32) {
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        cv.circle(cx + a.cos() * r * 0.78, cy + a.sin() * r * 0.78, r * 0.24, color);
    }
    cv.circle(cx, cy, r * 0.72, color);
    cv.circle(cx, cy, r * 0.32, hole);
}

pub fn draw(cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, l: &Layout, snap: Option<&Snapshot>, cfg: &StatusBarCfg, gear_hover: bool) {
    if l.status_h == 0 {
        return;
    }
    let y = l.h - l.status_h;
    let bar = theme.tab_bar_bg;
    cv.fill(0, y, l.w, l.status_h, bar);
    cv.fill(0, y, l.w, 1, theme.tab_active_bg);

    let gw = l.gear_w();
    let gear_bg = if gear_hover { crate::chrome::blend_color(bar, theme.fg, 30) } else { bar };
    cv.fill(0, y + 1, gw, l.status_h - 1, gear_bg);
    let gear_color = if gear_hover { theme.accent } else { theme.tab_inactive_fg };
    draw_gear(cv, gw as f32 / 2.0, y as f32 + l.status_h as f32 / 2.0, l.status_h as f32 * 0.36, gear_color, gear_bg);
    let Some(snap) = snap else { return };

    let mut segs = segments(snap, cfg);
    let cw = fonts.cell_w as i32;
    let gap = (12.0 * l.scale) as i32;
    let margin = (12.0 * l.scale) as i32 + gw;
    let measure = |segs: &[(String, Tone)]| -> i32 {
        segs.iter().map(|(t, _)| t.chars().count() as i32 * cw).sum::<i32>() + gap * 2 * segs.len().saturating_sub(1) as i32
    };
    // Narrow window: drop items from the left so the right-most (clock) stay visible.
    while segs.len() > 1 && measure(&segs) > l.w - 2 * margin + gw {
        segs.remove(0);
    }
    let width = measure(&segs);
    let mut x = if cfg.align == "left" { margin } else { (l.w - width - margin + gw).max(margin) };
    let ty = y + (l.status_h - fonts.cell_h as i32) / 2;
    let sep = theme.tab_inactive_fg;

    for (i, (text, tone)) in segs.iter().enumerate() {
        if i > 0 {
            // thin vertical separator
            let sh = fonts.cell_h as i32 - (6.0 * l.scale) as i32;
            cv.fill(x + gap, ty + (fonts.cell_h as i32 - sh) / 2, 1, sh, sep);
            x += gap * 2;
        }
        let color = match tone {
            Tone::Normal => theme.tab_active_fg,
            Tone::Good => theme.ansi[2],
            Tone::Warn => theme.ansi[3],
            Tone::Bad => theme.ansi[1],
            Tone::Accent => theme.accent,
        };
        x = cv.text(fonts, text, x, ty, l.w, color);
    }
}

#[cfg(windows)]
mod sys {
    use super::{Net, Snapshot};
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

    const IF_TYPE_ETHERNET: u32 = 6;
    const IF_TYPE_WIFI: u32 = 71;

    #[derive(Default)]
    pub struct Sampler {
        last_cpu: Option<(u64, u64)>, // (idle, total)
        net: (Option<String>, Option<Net>, Option<Net>),
    }

    fn ft(f: FILETIME) -> u64 {
        ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
    }

    impl Sampler {
        pub fn sample(&mut self, disk: &str, refresh_net: bool) -> Snapshot {
            if refresh_net {
                self.net = network();
            }
            let mut s = Snapshot {
                ipv6: self.net.0.clone(),
                wifi: self.net.1.clone(),
                ethernet: self.net.2.clone(),
                ..Default::default()
            };
            unsafe {
                // CPU usage from deltas of system idle/kernel/user time.
                let (mut idle, mut kernel, mut user) = std::mem::zeroed::<(FILETIME, FILETIME, FILETIME)>();
                if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                    let (idle, total) = (ft(idle), ft(kernel) + ft(user)); // kernel includes idle
                    if let Some((pi, pt)) = self.last_cpu {
                        let dt = total.saturating_sub(pt);
                        if dt > 0 {
                            s.cpu = 100.0 * (1.0 - idle.saturating_sub(pi) as f32 / dt as f32);
                        }
                    }
                    self.last_cpu = Some((idle, total));
                }

                let mut m: MEMORYSTATUSEX = std::mem::zeroed();
                m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
                if GlobalMemoryStatusEx(&mut m) != 0 {
                    s.mem_total = m.ullTotalPhys;
                    s.mem_used = m.ullTotalPhys - m.ullAvailPhys;
                }

                let mut pm: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                pm.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pm, pm.cb) != 0 {
                    s.self_mem = pm.PagefileUsage as u64; // private bytes
                }

                let mut ps: SYSTEM_POWER_STATUS = std::mem::zeroed();
                if GetSystemPowerStatus(&mut ps) != 0 {
                    // 128 = no system battery, 255 = unknown
                    s.battery = if ps.BatteryFlag & 128 != 0 || ps.BatteryFlag == 255 {
                        None
                    } else {
                        Some((ps.BatteryLifePercent.min(100), ps.ACLineStatus == 1))
                    };
                }

                let wide: Vec<u16> = disk.encode_utf16().chain(Some(0)).collect();
                let mut free = 0u64;
                if GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                    s.disk_free = Some(free);
                }

                let mut t: SYSTEMTIME = std::mem::zeroed();
                GetLocalTime(&mut t);
                s.time = (t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
            }
            s
        }
    }

    /// Parse a SOCKADDR (v4 or v6) into text.
    unsafe fn sockaddr_str(p: *const u8) -> Option<(bool, String)> {
        if p.is_null() {
            return None;
        }
        let family = unsafe { u16::from_ne_bytes([*p, *p.add(1)]) };
        match family {
            2 => {
                let a = unsafe { std::slice::from_raw_parts(p.add(4), 4) };
                Some((false, std::net::Ipv4Addr::new(a[0], a[1], a[2], a[3]).to_string()))
            }
            23 => {
                let mut b = [0u8; 16];
                b.copy_from_slice(unsafe { std::slice::from_raw_parts(p.add(8), 16) });
                Some((true, std::net::Ipv6Addr::from(b).to_string()))
            }
            _ => None,
        }
    }

    /// (global IPv6, Wi-Fi, Ethernet) for adapters that are up and have a gateway.
    fn network() -> (Option<String>, Option<Net>, Option<Net>) {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_INCLUDE_GATEWAYS;
        let mut size: u32 = 16 * 1024;
        let mut buf: Vec<u64> = Vec::new(); // u64 for alignment
        let mut ret = 111; // ERROR_BUFFER_OVERFLOW
        for _ in 0..3 {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            ret = unsafe { GetAdaptersAddresses(0, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size) };
            if ret != 111 {
                break;
            }
        }
        let (mut v6, mut wifi, mut eth) = (None, None, None);
        if ret != 0 {
            return (v6, wifi, eth);
        }
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        unsafe {
            while !a.is_null() {
                let ad = &*a;
                let usable = ad.OperStatus == IfOperStatusUp && !ad.FirstGatewayAddress.is_null();
                if usable && (ad.IfType == IF_TYPE_ETHERNET || ad.IfType == IF_TYPE_WIFI) {
                    let mut v4 = None;
                    let mut u = ad.FirstUnicastAddress;
                    while !u.is_null() {
                        if let Some((is6, s)) = sockaddr_str((*u).Address.lpSockaddr as *const u8) {
                            if is6 {
                                // global unicast only (2000::/3), skip link-local fe80::
                                if v6.is_none() && (s.starts_with('2') || s.starts_with('3')) {
                                    v6 = Some(s);
                                }
                            } else if v4.is_none() && !s.starts_with("169.254.") {
                                v4 = Some(s);
                            }
                        }
                        u = (*u).Next;
                    }
                    if let Some(ip) = v4 {
                        let n = Net { ip, mbps: ad.TransmitLinkSpeed / 1_000_000 };
                        if ad.IfType == IF_TYPE_WIFI {
                            wifi.get_or_insert(n);
                        } else {
                            eth.get_or_insert(n);
                        }
                    }
                }
                a = ad.Next;
            }
        }
        (v6, wifi, eth)
    }
}

#[cfg(unix)]
mod sys {
    use super::{Net, Snapshot};
    use std::ffi::{CStr, CString};
    use std::fs;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::path::Path;

    #[derive(Default)]
    pub struct Sampler {
        /// (busy, total) jiffies from the previous /proc/stat read.
        last_cpu: Option<(u64, u64)>,
        cpu: f32,
        net: (Option<String>, Option<Net>, Option<Net>),
    }

    fn read(p: impl AsRef<Path>) -> Option<String> {
        fs::read_to_string(p).ok()
    }

    impl Sampler {
        pub fn sample(&mut self, disk: &str, refresh_net: bool) -> Snapshot {
            self.sample_cpu();
            if refresh_net {
                self.net = network();
            }
            let (mem_total, mem_used) = memory();
            Snapshot {
                ipv6: self.net.0.clone(),
                wifi: self.net.1.clone(),
                ethernet: self.net.2.clone(),
                battery: battery(),
                disk_free: disk_free(disk),
                cpu: self.cpu,
                mem_used,
                mem_total,
                self_mem: self_rss(),
                time: local_time(),
                claude: None,
            }
        }

        fn sample_cpu(&mut self) {
            let Some(stat) = read("/proc/stat") else { return };
            let Some(line) = stat.lines().next() else { return };
            let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            if v.len() < 4 {
                return;
            }
            let total: u64 = v.iter().take(8).sum();
            let idle = v[3] + v.get(4).copied().unwrap_or(0); // idle + iowait
            let busy = total - idle;
            if let Some((b0, t0)) = self.last_cpu {
                let (db, dt) = (busy.saturating_sub(b0), total.saturating_sub(t0));
                if dt > 0 {
                    self.cpu = db as f32 * 100.0 / dt as f32;
                }
            }
            self.last_cpu = Some((busy, total));
        }
    }

    /// (total, used) bytes from /proc/meminfo.
    fn memory() -> (u64, u64) {
        let Some(info) = read("/proc/meminfo") else { return (0, 0) };
        let field = |name: &str| {
            info.lines()
                .find(|l| l.starts_with(name))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
                .map(|kb| kb * 1024)
        };
        let total = field("MemTotal:").unwrap_or(0);
        let avail = field("MemAvailable:").unwrap_or(total);
        (total, total.saturating_sub(avail))
    }

    fn self_rss() -> u64 {
        let pages = read("/proc/self/statm")
            .and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
            .unwrap_or(0);
        pages * unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64
    }

    fn battery() -> Option<(u8, bool)> {
        for entry in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
            let p = entry.path();
            if read(p.join("type")).is_some_and(|t| t.trim() == "Battery") {
                let pct = read(p.join("capacity"))?.trim().parse::<u8>().ok()?;
                let status = read(p.join("status")).unwrap_or_default();
                let charging = matches!(status.trim(), "Charging" | "Full");
                return Some((pct.min(100), charging));
            }
        }
        None
    }

    fn disk_free(path: &str) -> Option<u64> {
        let c = CString::new(path).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        Some(st.f_bavail as u64 * st.f_frsize as u64)
    }

    fn local_time() -> (u16, u16, u16, u16, u16, u16) {
        unsafe {
            let t = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&t, &mut tm);
            (
                (tm.tm_year + 1900) as u16,
                (tm.tm_mon + 1) as u16,
                tm.tm_mday as u16,
                tm.tm_hour as u16,
                tm.tm_min as u16,
                tm.tm_sec as u16,
            )
        }
    }

    /// Interfaces that carry the default route (like the Windows version's "has a gateway").
    fn default_route_ifaces() -> Vec<String> {
        let mut v = Vec::new();
        if let Some(t) = read("/proc/net/route") {
            for l in t.lines().skip(1) {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.len() > 1 && f[1] == "00000000" {
                    v.push(f[0].to_string());
                }
            }
        }
        if let Some(t) = read("/proc/net/ipv6_route") {
            for l in t.lines() {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.len() >= 10 && f[0] == "00000000000000000000000000000000" && f[1] == "00" && f[9] != "lo" {
                    v.push(f[9].to_string());
                }
            }
        }
        v
    }

    fn network() -> (Option<String>, Option<Net>, Option<Net>) {
        let routed = default_route_ifaces();
        let (mut v6, mut wifi, mut eth) = (None, None, None);
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
            return (None, None, None);
        }
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || ifa.ifa_flags & libc::IFF_UP as u32 == 0 || ifa.ifa_flags & libc::IFF_LOOPBACK as u32 != 0 {
                continue;
            }
            let name = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_string_lossy().into_owned();
            if !routed.contains(&name) {
                continue;
            }
            let family = unsafe { (*ifa.ifa_addr).sa_family } as i32;
            if family == libc::AF_INET {
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string();
                let sys = Path::new("/sys/class/net").join(&name);
                let mbps = read(sys.join("speed")).and_then(|s| s.trim().parse::<i64>().ok()).filter(|s| *s > 0).unwrap_or(0) as u64;
                let n = Net { ip, mbps };
                if sys.join("wireless").exists() || sys.join("phy80211").exists() {
                    wifi.get_or_insert(n);
                } else {
                    eth.get_or_insert(n);
                }
            } else if family == libc::AF_INET6 && v6.is_none() {
                let sin6 = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in6) };
                let ip = Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                // Global unicast only (2000::/3): skip link-local and ULA.
                if ip.octets()[0] & 0xe0 == 0x20 {
                    v6 = Some(ip.to_string());
                }
            }
        }
        unsafe { libc::freeifaddrs(ifap) };
        (v6, wifi, eth)
    }
}

#[cfg(not(any(windows, unix)))]
mod sys {
    use super::Snapshot;
    #[derive(Default)]
    pub struct Sampler;
    impl Sampler {
        pub fn sample(&mut self, _disk: &str, _refresh_net: bool) -> Snapshot {
            Snapshot::default()
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn linux_sampler_reads_proc() {
        let mut s = super::sys::Sampler::default();
        let _ = s.sample("/", true);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let snap = s.sample("/", true);
        assert!(snap.mem_total > 0 && snap.mem_used <= snap.mem_total, "{snap:?}");
        assert!(snap.self_mem > 0, "{snap:?}");
        assert!(snap.disk_free.is_some(), "{snap:?}");
        assert!((0.0..=100.0).contains(&snap.cpu), "{snap:?}");
        assert!(snap.time.0 >= 2024, "{snap:?}");
        println!("{snap:?}");
    }
}
