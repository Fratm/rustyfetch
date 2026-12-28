//! The list of fields, and gathering them in parallel.

use std::net::UdpSocket;
use std::thread;

use crate::config::Config;
use crate::platform::{self, Os};
use crate::{session, util};

/// (key, label, description)
pub const ALL: &[(&str, &str, &str)] = &[
    ("title", "", "user@host heading"),
    ("os", "OS", "operating system and architecture"),
    ("host", "Host", "computer model"),
    ("kernel", "Kernel", "kernel version"),
    ("uptime", "Uptime", "time since boot"),
    ("packages", "Packages", "installed packages, by package manager"),
    ("shell", "Shell", "shell and version"),
    ("display", "Display", "connected displays"),
    ("de", "DE", "desktop environment"),
    ("wm", "WM", "window manager"),
    ("theme", "Theme", "desktop theme"),
    ("icons", "Icons", "icon theme (Linux)"),
    ("terminal", "Terminal", "terminal program"),
    ("cpu", "CPU", "processor, threads and maximum speed"),
    ("gpu", "GPU", "graphics adapters"),
    ("memory", "Memory", "memory in use"),
    ("swap", "Swap", "swap in use"),
    ("disk", "Disk", "disk space in use"),
    ("battery", "Battery", "charge level"),
    ("localip", "Local IP", "LAN address (off by default)"),
    ("locale", "Locale", "language setting (off by default)"),
];

pub const DEFAULT: &[&str] = &[
    "title", "os", "host", "kernel", "uptime", "packages", "shell", "display", "de", "wm", "theme",
    "icons", "terminal", "cpu", "gpu", "memory", "swap", "disk", "battery",
];

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub values: Vec<String>,
}

impl Field {
    /// Fields that can repeat are always arrays in JSON, whatever the count.
    pub fn is_list(&self) -> bool {
        matches!(self.key, "display" | "gpu" | "disk")
    }
}

pub fn describe() -> String {
    ALL.iter().map(|(k, _, d)| format!("{k:<10} {d}\n")).collect()
}

/// Gather every requested field on its own thread. Missing ones are dropped.
pub fn collect(cfg: &Config, os: &Os) -> Vec<Field> {
    let wanted = cfg
        .fields
        .iter()
        .filter_map(|f| ALL.iter().find(|(k, _, _)| k == f));
    thread::scope(|s| {
        let jobs: Vec<_> = wanted
            .map(|&(key, label, _)| (key, label, s.spawn(move || gather(key, cfg, os))))
            .collect();
        jobs.into_iter()
            .filter_map(|(key, label, job)| {
                let values = job.join().unwrap_or_default();
                (!values.is_empty()).then_some(Field { key, label, values })
            })
            .collect()
    })
}

fn gather(key: &str, cfg: &Config, os: &Os) -> Vec<String> {
    let one = |v: Option<String>| v.into_iter().collect();
    let usage = |v: Option<(u64, u64)>| {
        v.filter(|(_, total)| *total > 0)
            .map(|(used, total)| util::format_usage(used, total))
    };
    match key {
        "title" => vec![format!("{}@{}", platform::user(), platform::hostname())],
        "os" => vec![os.pretty.clone()],
        "host" => one(platform::host()),
        "kernel" => one(platform::kernel()),
        "uptime" => one(platform::uptime().map(util::format_uptime)),
        "packages" => {
            let list: Vec<String> = platform::packages()
                .into_iter()
                .filter(|(_, n)| *n > 0)
                .map(|(name, n)| format!("{n} ({name})"))
                .collect();
            one((!list.is_empty()).then(|| list.join(", ")))
        }
        "shell" => one(session::shell()),
        "display" => platform::displays(),
        "de" => one(platform::de()),
        "wm" => one(platform::wm()),
        "theme" => one(platform::theme()),
        "icons" => one(platform::icons()),
        "terminal" => one(session::terminal()),
        "cpu" => one(platform::cpu()),
        "gpu" => platform::gpus(),
        "memory" => one(usage(platform::memory())),
        "swap" => one(usage(platform::swap())),
        "disk" => {
            let auto = vec![platform::root_disk()];
            let disks = if cfg.disks.is_empty() { &auto } else { &cfg.disks };
            disks
                .iter()
                .filter_map(|d| usage(platform::disk(d)).map(|u| format!("({d}) {u}")))
                .collect()
        }
        "battery" => one(platform::battery()),
        "localip" => one(local_ip()),
        "locale" => one(["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|v| util::env(v))),
        _ => Vec::new(),
    }
}

/// Ask the OS which address it would route from. "Connecting" a UDP socket
/// sends nothing; 192.0.2.1 is a reserved documentation address.
fn local_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then(|| ip.to_string())
}
