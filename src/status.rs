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
}

/// Start the sampler thread. The shared config lets it pick up interval/disk changes.
pub fn spawn(cfg: Arc<Mutex<StatusBarCfg>>, proxy: EventLoopProxy<UserEvent>) {
    let _ = std::thread::Builder::new()
        .name("status".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let mut sampler = sys::Sampler::default();
            let mut tick: u64 = 0;
            loop {
                let (enabled, interval, disk) = {
                    let c = cfg.lock().unwrap();
                    (c.enabled, c.interval_ms.max(250), c.disk.clone())
                };
                if enabled {
                    // Network changes rarely: refresh it every ~5 s.
                    let refresh_net = tick % (5000 / interval).max(1) == 0;
                    let snap = sampler.sample(&disk, refresh_net);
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
                "myterm" => (format!("myterm {}", human(s.self_mem)), Tone::Normal),
                "datetime" => (format_time(&cfg.time_format, s.time), Tone::Normal),
                _ => return None,
            })
        })
        .collect()
}

pub fn draw(cv: &mut Canvas, fonts: &mut Fonts, theme: &Theme, l: &Layout, snap: Option<&Snapshot>, cfg: &StatusBarCfg) {
    if l.status_h == 0 {
        return;
    }
    let y = l.h - l.status_h;
    let bar = theme.tab_bar_bg;
    cv.fill(0, y, l.w, l.status_h, bar);
    cv.fill(0, y, l.w, 1, theme.tab_active_bg);
    let Some(snap) = snap else { return };

    let mut segs = segments(snap, cfg);
    let cw = fonts.cell_w as i32;
    let gap = (12.0 * l.scale) as i32;
    let margin = (12.0 * l.scale) as i32;
    let measure = |segs: &[(String, Tone)]| -> i32 {
        segs.iter().map(|(t, _)| t.chars().count() as i32 * cw).sum::<i32>() + gap * 2 * segs.len().saturating_sub(1) as i32
    };
    // Narrow window: drop items from the left so the right-most (clock) stay visible.
    while segs.len() > 1 && measure(&segs) > l.w - 2 * margin {
        segs.remove(0);
    }
    let width = measure(&segs);
    let mut x = if cfg.align == "left" { margin } else { (l.w - width - margin).max(margin) };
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

#[cfg(not(windows))]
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
