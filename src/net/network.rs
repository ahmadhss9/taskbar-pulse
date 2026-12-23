use std::{
    cell::RefCell,
    collections::VecDeque,
    net::{SocketAddr, ToSocketAddrs},
    ptr::{addr_of, null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{HWND, INVALID_HANDLE_VALUE},
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

const HISTORY_WINDOW: Duration = Duration::from_secs(crate::net::config::MAX_GRAPH_SECONDS as u64);
pub const PING_READY: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bytes {
    pub down: u64,
    pub up: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

pub struct Sample {
    pub at: Instant,
    pub rates: Rates,
}

pub type History = VecDeque<Sample>;

pub fn recent_samples(history: &History, window: Duration) -> impl Iterator<Item = &Sample> {
    let latest = history.back().map(|sample| sample.at);
    history.iter().skip_while(move |sample| {
        latest.is_some_and(|at| at.saturating_duration_since(sample.at) > window)
    })
}

pub fn chart_peak(history: &History, window: Duration) -> f64 {
    recent_samples(history, window)
        .map(|sample| sample.rates.down.max(sample.rates.up))
        .fold(0.0, f64::max)
}

#[derive(Clone)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    description: String,
    kind: &'static str,
    link_bps: u64,
    index: u32,
    online: bool,
    hardware: bool,
    bytes: Bytes,
}

pub struct Link {
    pub description: String,
    pub kind: &'static str,
    pub bps: u64,
}

pub struct Monitor {
    pub adapters: Vec<Adapter>,
    pub selected: Option<String>,
    pub active: Option<String>,
    pub link: Option<Link>,
    pub connected: bool,
    pub rates: Rates,
    pub history: History,
    pub latency: Option<u32>,
    pub ping_host: String,
    pub ping_enabled: bool,
    pub ping_interval: Duration,
    pub paused: bool,
    baseline: Option<(String, Bytes, Instant)>,
    ping: Option<PingWorker>,
    next_ping: Instant,
    generation: u64,
}

thread_local! {
    pub static MONITOR: RefCell<Monitor> = RefCell::new(Monitor::new());
}

impl Monitor {
    fn new() -> Self {
        Self {
            adapters: Vec::new(),
            selected: None,
            active: None,
            link: None,
            connected: false,
            rates: Rates::default(),
            history: VecDeque::new(),
            latency: None,
            ping_host: "1.1.1.1".into(),
            ping_enabled: true,
            ping_interval: Duration::from_secs(5),
            paused: false,
            baseline: None,
            ping: None,
            next_ping: Instant::now(),
            generation: 0,
        }
    }

    pub fn sample(&mut self, hwnd: HWND) -> Bytes {
        let interfaces = adapters();
        let mut preferred = 0;
        if self.selected.is_none() {
            unsafe { GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut preferred) };
        }
        let bytes = self.update_interfaces(interfaces, preferred, Instant::now());
        let now = Instant::now();
        if self.baseline.is_some() && self.ping_enabled && now >= self.next_ping {
            let ping = self.ping.get_or_insert_with(|| PingWorker::new(hwnd));
            if !ping.busy
                && ping
                    .send
                    .send((self.generation, self.ping_host.clone()))
                    .is_ok()
            {
                ping.busy = true;
                self.next_ping = now + self.ping_interval;
            }
        }
        bytes
    }

    fn update_interfaces(
        &mut self,
        interfaces: Vec<Adapter>,
        preferred: u32,
        now: Instant,
    ) -> Bytes {
        self.adapters = interfaces;
        let auto = || {
            self.adapters
                .iter()
                .filter(|adapter| adapter.online && adapter.hardware)
                .min_by_key(|adapter| (adapter.index != preferred, adapter.index))
                .or_else(|| {
                    self.adapters
                        .iter()
                        .find(|adapter| adapter.online && adapter.index == preferred)
                })
        };
        let adapter = match &self.selected {
            Some(id) => self.adapters.iter().find(|adapter| &adapter.id == id),
            None => auto(),
        };
        let connected = adapter.is_some_and(|adapter| adapter.online);
        let active = adapter.map(|adapter| adapter.name.clone());
        self.link = adapter
            .filter(|adapter| adapter.online)
            .map(|adapter| Link {
                description: if adapter.description.is_empty() {
                    adapter.name.clone()
                } else {
                    adapter.description.clone()
                },
                kind: adapter.kind,
                bps: adapter.link_bps,
            });
        let reading = adapter
            .filter(|adapter| adapter.online && !self.paused)
            .map(|adapter| (adapter.id.clone(), adapter.bytes, now));
        if self.baseline.as_ref().map(|row| &row.0) != reading.as_ref().map(|row| &row.0) {
            self.invalidate_ping();
        }
        self.connected = connected;
        self.active = active;
        let old = std::mem::replace(&mut self.baseline, reading);
        let (bytes, rates) = calculate(old.as_ref(), self.baseline.as_ref());
        self.rates = rates;
        if !self.paused {
            while self
                .history
                .front()
                .is_some_and(|sample| now.duration_since(sample.at) > HISTORY_WINDOW)
            {
                self.history.pop_front();
            }
            self.history.push_back(Sample { at: now, rates });
        }

        bytes
    }

    pub fn invalidate_ping(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.next_ping = Instant::now();
        self.latency = None;
    }

    pub fn reset_baseline(&mut self) {
        self.baseline = None;
        self.rates = Rates::default();
        self.invalidate_ping();
    }

    pub fn receive_ping(&mut self) -> Option<u32> {
        let ping = self.ping.as_mut()?;
        let (generation, reply) = ping.receive.try_recv().ok()?;
        ping.busy = false;
        if generation != self.generation {
            return None;
        }
        self.latency = reply;
        reply
    }
}

fn calculate(
    old: Option<&(String, Bytes, Instant)>,
    new: Option<&(String, Bytes, Instant)>,
) -> (Bytes, Rates) {
    let (Some((old_id, old, before)), Some((new_id, new, now))) = (old, new) else {
        return (Bytes::default(), Rates::default());
    };
    let elapsed = now.duration_since(*before).as_secs_f64();
    if old_id != new_id || elapsed <= 0.0 {
        return (Bytes::default(), Rates::default());
    }
    let bytes = Bytes {
        down: new.down.saturating_sub(old.down),
        up: new.up.saturating_sub(old.up),
    };
    let rates = Rates {
        down: bytes.down as f64 / elapsed,
        up: bytes.up as f64 / elapsed,
    };
    (bytes, rates)
}

fn adapters() -> Vec<Adapter> {
    let mut table = null_mut();
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return Vec::new();
        }
        let rows = std::slice::from_raw_parts(
            addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let adapters = rows
            .iter()
            .filter(|row| matches!(row.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211))
            .map(|row| {
                let guid = row.InterfaceGuid;
                let suffix = u64::from_be_bytes(guid.data4);
                Adapter {
                    id: format!(
                        "{:08x}{:04x}{:04x}{suffix:016x}",
                        guid.data1, guid.data2, guid.data3
                    ),
                    name: String::from_utf16_lossy(
                        row.Alias.split(|&c| c == 0).next().unwrap_or_default(),
                    ),
                    description: String::from_utf16_lossy(
                        row.Description
                            .split(|&c| c == 0)
                            .next()
                            .unwrap_or_default(),
                    ),
                    kind: if row.Type == IF_TYPE_IEEE80211 {
                        "Wi-Fi"
                    } else {
                        "Ethernet"
                    },
                    link_bps: row.ReceiveLinkSpeed.min(row.TransmitLinkSpeed),
                    index: row.InterfaceIndex,
                    online: row.OperStatus == IfOperStatusUp,
                    hardware: row.InterfaceAndOperStatusFlags._bitfield & 1 != 0,
                    bytes: Bytes {
                        down: row.InOctets,
                        up: row.OutOctets,
                    },
                }
            })
            .collect();
        FreeMibTable(table.cast());
        adapters
    }
}

struct PingWorker {
    send: Sender<(u64, String)>,
    receive: Receiver<(u64, Option<u32>)>,
    busy: bool,
}

impl PingWorker {
    fn new(hwnd: HWND) -> Self {
        let (send, jobs) = mpsc::channel::<(u64, String)>();
        let (results, receive) = mpsc::channel();
        let hwnd = hwnd as usize;
        std::thread::spawn(move || {
            let handle = unsafe { IcmpCreateFile() };
            for (generation, host) in jobs {
                let reply = (handle != INVALID_HANDLE_VALUE)
                    .then(|| echo(handle, &host))
                    .flatten();
                if results.send((generation, reply)).is_err() {
                    break;
                }
                unsafe { PostMessageW(hwnd as HWND, PING_READY, 0, 0) };
            }
            if handle != INVALID_HANDLE_VALUE {
                unsafe { IcmpCloseHandle(handle) };
            }
        });
        Self {
            send,
            receive,
            busy: false,
        }
    }
}

fn echo(handle: windows_sys::Win32::Foundation::HANDLE, host: &str) -> Option<u32> {
    let ip = (host, 0)
        .to_socket_addrs()
        .ok()?
        .find_map(|addr| match addr {
            SocketAddr::V4(addr) => Some(*addr.ip()),
            SocketAddr::V6(_) => None,
        })?;
    #[repr(C)]
    struct Reply {
        header: ICMP_ECHO_REPLY,
        extra: [u8; 64],
    }
    let mut reply = Reply {
        header: ICMP_ECHO_REPLY::default(),
        extra: [0; 64],
    };
    let payload = b"NetSpeed";
    let count = unsafe {
        IcmpSendEcho(
            handle,
            u32::from_ne_bytes(ip.octets()),
            payload.as_ptr().cast(),
            payload.len() as u16,
            null(),
            (&mut reply as *mut Reply).cast(),
            std::mem::size_of::<Reply>() as u32,
            900,
        )
    };
    (count > 0 && reply.header.Status == 0).then_some(reply.header.RoundTripTime)
}

pub fn speed(value: f64) -> String {
    if value >= 1_000_000.0 {
        format!("{:.1} MB/s", value / 1_000_000.0)
    } else {
        format!("{:.1} KB/s", value / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ip_helper_table_and_local_echo() {
        assert!(!adapters().is_empty());
        let handle = unsafe { IcmpCreateFile() };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        let reply = echo(handle, "127.0.0.1");
        unsafe { IcmpCloseHandle(handle) };
        assert!(reply.is_some());
    }

    #[test]
    fn switching_live_interfaces_starts_with_a_fresh_counter() {
        let mut monitor = Monitor::new();
        monitor.ping_enabled = false;
        let available = adapters();
        assert!(!available.is_empty());
        for adapter in available.iter().chain(available.first()) {
            monitor.selected = Some(adapter.id.clone());
            monitor.reset_baseline();
            assert_eq!(monitor.sample(null_mut()), Bytes::default());
            let observed = monitor
                .adapters
                .iter()
                .find(|row| row.id == adapter.id.as_str());
            assert_eq!(monitor.connected, observed.is_some_and(|row| row.online));
            assert_eq!(monitor.link.is_some(), monitor.connected);
        }
    }

    #[test]
    fn adapter_switch_does_not_import_old_traffic() {
        let now = Instant::now();
        let before = ("wifi".into(), Bytes { down: 800, up: 800 }, now);
        let after = (
            "ethernet".into(),
            Bytes {
                down: 9000,
                up: 9000,
            },
            now + Duration::from_secs(1),
        );
        assert_eq!(calculate(Some(&before), Some(&after)).0, Bytes::default());
        assert_eq!(calculate(Some(&before), None).0, Bytes::default());
        assert_eq!(calculate(None, Some(&after)).0, Bytes::default());
    }

    #[test]
    fn calculates_elapsed_rate_and_handles_one_counter_reset() {
        let now = Instant::now();
        let before = ("wifi".into(), Bytes { down: 800, up: 800 }, now);
        let after = (
            "wifi".into(),
            Bytes { down: 10, up: 1800 },
            now + Duration::from_millis(500),
        );
        let (bytes, rates) = calculate(Some(&before), Some(&after));
        assert_eq!(bytes, Bytes { down: 0, up: 1000 });
        assert_eq!(rates.up, 2000.0);
    }

    #[test]
    fn ethernet_reconnect_and_resume_only_count_since_the_new_baseline() {
        let mut monitor = Monitor::new();
        let now = Instant::now();
        let sample = |monitor: &mut Monitor, second, online, down| {
            monitor.update_interfaces(
                vec![Adapter {
                    id: "wired".into(),
                    name: "Ethernet".into(),
                    description: "Test adapter".into(),
                    kind: "Ethernet",
                    link_bps: 1_000_000_000,
                    index: 1,
                    online,
                    hardware: true,
                    bytes: Bytes { down, up: 0 },
                }],
                1,
                now + Duration::from_secs(second),
            )
        };
        assert_eq!(sample(&mut monitor, 0, true, 60_000).down, 0);
        assert_eq!(sample(&mut monitor, 1, true, 60_200).down, 200);
        monitor.latency = Some(10);
        assert_eq!(sample(&mut monitor, 2, false, 60_300).down, 0);
        assert!(!monitor.connected);
        assert!(monitor.latency.is_none());
        assert_eq!(sample(&mut monitor, 3, true, 80_000).down, 0);
        assert!(monitor.connected);
        assert_eq!(sample(&mut monitor, 4, true, 80_100).down, 100);

        monitor.reset_baseline();
        assert_eq!(sample(&mut monitor, 70, true, 90_000).down, 0);
        assert_eq!(sample(&mut monitor, 71, true, 90_400).down, 400);
    }
}
