//! Small helpers shared by every platform.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Run a program and return its stdout, giving up (and killing it) on timeout.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let result = rx.recv_timeout(timeout);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    let buf = result.ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&buf).into_owned())
}

/// First dotted version number in a string, e.g. "bash, version 5.2.21(1)" -> "5.2.21".
pub fn find_version(s: &str) -> Option<String> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|t| t.trim_matches('.'))
        .find(|t| t.contains('.'))
        .map(str::to_string)
}

pub fn format_uptime(secs: u64) -> String {
    let parts = [
        (secs / 86_400, "day"),
        (secs / 3_600 % 24, "hour"),
        (secs / 60 % 60, "min"),
    ];
    let text: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}{}", if *n == 1 { "" } else { "s" }))
        .collect();
    if text.is_empty() {
        format!("{secs} secs")
    } else {
        text.join(", ")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64 / 1_048_576.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

pub fn format_usage(used: u64, total: u64) -> String {
    let pct = if total == 0 { 0.0 } else { used as f64 * 100.0 / total as f64 };
    format!("{} / {} ({pct:.0}%)", format_bytes(used), format_bytes(total))
}

/// Strip marketing noise from a CPU brand string.
pub fn clean_cpu(raw: &str) -> String {
    let mut s = raw.split('@').next().unwrap_or(raw).to_string();
    if let Some(i) = s.find(" with Radeon").or_else(|| s.find(" w/ Radeon")) {
        s.truncate(i);
    }
    for junk in ["(R)", "(r)", "(TM)", "(tm)", "(C)"] {
        s = s.replace(junk, "");
    }
    s.split_whitespace()
        .filter(|w| !matches!(*w, "CPU" | "Processor") && !w.ends_with("-Core"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn format_cpu(name: &str, threads: usize, mhz: Option<u64>) -> String {
    let mut s = clean_cpu(name);
    if threads > 0 {
        s += &format!(" ({threads})");
    }
    if let Some(mhz) = mhz.filter(|m| *m > 0) {
        s += &format!(" @ {:.2} GHz", mhz as f64 / 1000.0);
    }
    s
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
/// Tidy firmware strings, dropping the placeholders vendors forget to fill in.
pub fn clean_dmi(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches('\0').trim();
    let low = s.to_ascii_lowercase();
    let junk = [
        "to be filled", "system product name", "system manufacturer", "system version",
        "default string", "not specified", "not applicable", "o.e.m.", "undefined",
    ];
    if s.is_empty() || matches!(low.as_str(), "none" | "n/a" | "unknown" | "oem" | "invalid")
        || junk.iter().any(|j| low.contains(j))
    {
        return None;
    }
    Some(s.to_string())
}

/// Count immediate subdirectories, skipping dotfiles and the names in `skip`.
pub fn count_dirs(path: impl AsRef<std::path::Path>, skip: &[&str]) -> usize {
    std::fs::read_dir(path).map_or(0, |rd| {
        rd.flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && !skip.contains(&&*name) && e.path().is_dir()
            })
            .count()
    })
}

/// The home directory: %USERPROFILE% on Windows, $HOME everywhere else.
pub fn home() -> Option<std::path::PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|v| !v.is_empty()).map(Into::into)
}

pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(find_version("GNU bash, version 5.2.21(1)-release (x86_64)").as_deref(), Some("5.2.21"));
        assert_eq!(find_version("zsh 5.9 (x86_64-redhat-linux-gnu)").as_deref(), Some("5.9"));
        assert_eq!(find_version("nothing here"), None);
    }

    #[test]
    fn cpu_names() {
        assert_eq!(clean_cpu("Intel(R) Core(TM) i5-8500B CPU @ 3.00GHz"), "Intel Core i5-8500B");
        assert_eq!(clean_cpu("AMD Ryzen 7 5700G with Radeon Graphics"), "AMD Ryzen 7 5700G");
        assert_eq!(clean_cpu("AMD Ryzen 9 5900X 12-Core Processor"), "AMD Ryzen 9 5900X");
    }

    #[test]
    fn units() {
        assert_eq!(format_uptime(59), "59 secs");
        assert_eq!(format_uptime(90_061), "1 day, 1 hour, 1 min");
        assert_eq!(format_uptime(2 * 86_400), "2 days");
        assert_eq!(format_bytes(512 * 1_048_576), "512 MiB");
        assert_eq!(format_bytes(16 << 30), "16.00 GiB");
    }

    #[test]
    fn dmi() {
        assert_eq!(clean_dmi("To Be Filled By O.E.M."), None);
        assert_eq!(clean_dmi("HP EliteDesk 800 G4\n").as_deref(), Some("HP EliteDesk 800 G4"));
    }
}
