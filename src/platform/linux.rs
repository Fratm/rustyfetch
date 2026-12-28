//! Linux: nearly everything comes from /proc, /sys and /etc.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use super::unix::{fallback_terminal, hostname, terminal_width, user};
use super::{pci, rpmdb, unix, Chassis, Os};
use crate::util::{self, clean_dmi, count_dirs, env};

fn read(path: impl AsRef<Path>) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    let s = s.trim_end_matches(['\n', '\0']).to_string();
    (!s.is_empty()).then_some(s)
}

pub fn init_console() {}

pub fn powershell_version() -> Option<String> {
    None
}

pub fn root_disk() -> String {
    "/".into()
}

// ---- system ---------------------------------------------------------------

fn parse_os_release(text: &str) -> HashMap<&str, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches(['"', '\'']).to_string()))
        .collect()
}

pub fn os() -> Os {
    let text = read("/etc/os-release").or_else(|| read("/usr/lib/os-release")).unwrap_or_default();
    let mut kv = parse_os_release(&text);
    let arch = unix::uname().map(|u| u.2).unwrap_or_default();
    let name = kv
        .remove("PRETTY_NAME")
        .or_else(|| kv.remove("NAME"))
        .unwrap_or_else(|| "Linux".into());
    Os {
        id: kv.remove("ID").unwrap_or_else(|| "linux".into()),
        version: kv
            .remove("VERSION_ID")
            .or_else(|| kv.remove("BUILD_ID"))
            .unwrap_or_default(),
        pretty: format!("{name} {arch}").trim().to_string(),
    }
}

pub fn host() -> Option<String> {
    let dmi = |f: &str| read(format!("/sys/class/dmi/id/{f}")).and_then(|s| clean_dmi(&s));
    let vendor = dmi("sys_vendor");
    let product = dmi("product_name").or_else(|| dmi("board_name"));
    let Some(product) = product else {
        return read("/proc/device-tree/model").and_then(|s| clean_dmi(&s)).or(vendor);
    };
    // Lenovo puts the friendly name in the version field.
    let version = dmi("product_version")
        .filter(|v| v.len() > 3 && v.chars().any(|c| c.is_alphabetic()) && !product.contains(v.as_str()));
    let mut s = match &vendor {
        Some(v) if !product.to_lowercase().starts_with(&first_word(v)) => format!("{v} {product}"),
        _ => product,
    };
    if let Some(v) = version {
        s += &format!(" ({v})");
    }
    Some(s)
}

fn first_word(s: &str) -> String {
    s.split_whitespace().next().unwrap_or("").to_lowercase()
}

pub fn chassis() -> Chassis {
    if battery().is_some() {
        Chassis::Laptop
    } else if env("DISPLAY").is_some() || env("WAYLAND_DISPLAY").is_some() || !displays().is_empty() {
        Chassis::Desktop
    } else {
        Chassis::Server
    }
}

pub fn kernel() -> Option<String> {
    unix::uname().map(|(name, release, _)| format!("{name} {release}"))
}

pub fn uptime() -> Option<u64> {
    read("/proc/uptime")?.split('.').next()?.parse().ok()
}

// ---- packages -------------------------------------------------------------

pub fn packages() -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut add = |name: &str, n: usize| out.push((name.to_string(), n));

    add("dpkg", read("/var/lib/dpkg/status").map_or(0, |s| count_dpkg(&s)));
    let has_rpm = ["/usr/lib/sysimage/rpm", "/var/lib/rpm"]
        .iter()
        .any(|d| fs::read_dir(d).is_ok_and(|mut rd| rd.next().is_some()));
    if has_rpm {
        // EL8 and older, and openSUSE, use other database formats: ask rpm.
        let n = rpmdb::count().or_else(|| {
            util::run("rpm", &["-qa"], Duration::from_secs(10)).map(|s| s.lines().count())
        });
        add("rpm", n.unwrap_or(0));
    }
    add("pacman", count_dirs("/var/lib/pacman/local", &[]));
    let apk = read("/lib/apk/db/installed").or_else(|| read("/usr/lib/apk/db/installed"));
    add("apk", apk.map_or(0, |s| s.lines().filter(|l| l.starts_with("P:")).count()));
    add("emerge", subdirs("/var/db/pkg").iter().map(|d| count_dirs(d, &[])).sum());
    add("xbps", read("/var/db/xbps/pkgdb-0.38.plist").map_or(0, |s| s.matches("<string>installed</string>").count()));
    add("eopkg", count_dirs("/var/lib/eopkg/package", &[]));
    let slack = fs::read_dir("/var/lib/pkgtools/packages").or_else(|_| fs::read_dir("/var/log/packages"));
    if Path::new("/etc/slackware-version").exists() {
        add("pkgtool", slack.map_or(0, |rd| rd.count()));
    }

    let mut flatpak = count_flatpaks(Path::new("/var/lib/flatpak"));
    if let Some(home) = util::home() {
        flatpak += count_flatpaks(&home.join(".local/share/flatpak"));
    }
    add("flatpak", flatpak);
    add("snap", subdirs("/snap").iter().filter(|d| d.join("current").exists()).count());
    add("brew", unix::brew_packages());
    out
}

fn count_dpkg(status: &str) -> usize {
    status
        .lines()
        .filter(|l| l.starts_with("Status: ") && l.ends_with(" installed"))
        .count()
}

fn subdirs(path: impl AsRef<Path>) -> Vec<std::path::PathBuf> {
    fs::read_dir(path).map_or(Vec::new(), |rd| {
        rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
    })
}

/// <root>/{app,runtime}/<name>/<arch>/<branch>, hiding what `flatpak list` hides.
fn count_flatpaks(root: &Path) -> usize {
    ["app", "runtime"]
        .iter()
        .flat_map(|kind| subdirs(root.join(kind)))
        .filter(|p| {
            let name = p.to_string_lossy();
            !name.ends_with(".Locale") && !name.ends_with(".Debug")
        })
        .flat_map(subdirs)
        .filter(|p| !p.ends_with("current"))
        .map(|arch| count_dirs(arch, &[]))
        .sum()
}

// ---- processes ------------------------------------------------------------

/// Process name. The kernel cuts these at 15 bytes, so finish long ones from argv.
fn process_name(pid: &str) -> Option<String> {
    let comm = read(format!("/proc/{pid}/comm"))?;
    if comm.len() < 15 {
        return Some(comm);
    }
    let full = fs::read(format!("/proc/{pid}/cmdline")).ok().and_then(|raw| {
        let arg0 = raw.split(|b| *b == 0).next()?.to_vec();
        let arg0 = String::from_utf8(arg0).ok()?;
        let base = arg0.rsplit('/').next()?.to_string();
        base.starts_with(&comm).then_some(base)
    });
    Some(full.unwrap_or(comm))
}

/// Parent pid: the second field after the parenthesized (and arbitrary) name.
fn parent(pid: &str) -> Option<String> {
    let stat = String::from_utf8_lossy(&fs::read(format!("/proc/{pid}/stat")).ok()?).into_owned();
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1).map(str::to_string)
}

pub fn ancestors() -> Vec<String> {
    let mut names = Vec::new();
    let mut pid = parent("self");
    while let Some(p) = pid.filter(|p| p != "0") {
        if names.len() >= 64 {
            break;
        }
        names.extend(process_name(&p));
        pid = parent(&p);
    }
    names
}

// ---- desktop --------------------------------------------------------------

/// Name and native mode of every connected display, e.g. "DELL U2720Q 3840x2160".
pub fn displays() -> Vec<String> {
    let mut dirs = subdirs("/sys/class/drm");
    dirs.sort();
    dirs.iter()
        .filter(|d| read(d.join("status")).as_deref() == Some("connected"))
        .filter_map(|d| {
            let modes = read(d.join("modes"))?;
            let mode = modes.lines().next()?;
            let name = fs::read(d.join("edid")).ok().and_then(|e| edid_name(&e));
            Some(match name {
                Some(n) => format!("{n} {mode}"),
                None => mode.to_string(),
            })
        })
        .collect()
}

/// Monitor name from the 18-byte descriptor blocks of an EDID.
fn edid_name(edid: &[u8]) -> Option<String> {
    edid.get(54..126)?
        .chunks(18)
        .find(|d| d[..5] == [0, 0, 0, 0xfc, 0])
        .map(|d| String::from_utf8_lossy(&d[5..]).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn graphical() -> bool {
    env("DISPLAY").is_some() || env("WAYLAND_DISPLAY").is_some()
}

fn desktop_id() -> Option<String> {
    // "ubuntu:GNOME": the last entry is the real desktop.
    let v = env("XDG_CURRENT_DESKTOP").or_else(|| env("DESKTOP_SESSION"))?;
    v.rsplit(':').next().map(str::to_string)
}

pub fn de() -> Option<String> {
    let id = desktop_id()?;
    let version_of = |program: &str| {
        util::run(program, &["--version"], Duration::from_secs(2)).and_then(|s| {
            // "GNOME Shell 49.1", or "50" with no dot on some builds
            util::find_version(&s).or_else(|| s.split_whitespace().last().map(str::to_string))
        })
    };
    let (name, version) = match id.to_lowercase().as_str() {
        "gnome" => ("GNOME", version_of("gnome-shell")),
        "kde" | "plasma" => ("KDE Plasma", plasma_version()),
        "xfce" => ("Xfce", None),
        "x-cinnamon" | "cinnamon" => ("Cinnamon", version_of("cinnamon")),
        "mate" => ("MATE", version_of("mate-session")),
        "lxqt" => ("LXQt", None),
        "cosmic" => ("COSMIC", None),
        "budgie" => ("Budgie", None),
        "phosh" => ("Phosh", None),
        // Bare window managers set this too; the WM line covers those.
        "sway" | "hyprland" | "i3" | "niri" | "river" | "labwc" | "wayfire" => return None,
        _ => return Some(id),
    };
    Some(match version {
        Some(v) => format!("{name} {v}"),
        None => name.to_string(),
    })
}

fn plasma_version() -> Option<String> {
    ["wayland-sessions/plasma", "xsessions/plasma", "xsessions/plasmax11"]
        .iter()
        .filter_map(|f| read(format!("/usr/share/{f}.desktop")))
        .find_map(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("X-KDE-PluginInfo-Version="))
                .map(|v| v.trim().to_string())
        })
        .or_else(|| env("KDE_SESSION_VERSION"))
}

const WINDOW_MANAGERS: &[(&str, &str)] = &[
    ("gnome-shell", "Mutter"), ("kwin_wayland", "KWin"), ("kwin_x11", "KWin"), ("kwin", "KWin"),
    ("mutter", "Mutter"), ("xfwm4", "Xfwm4"), ("cinnamon", "Muffin"), ("muffin", "Muffin"),
    ("marco", "Marco"), ("metacity", "Metacity"), ("sway", "Sway"), ("Hyprland", "Hyprland"),
    ("i3", "i3"), ("niri", "niri"), ("river", "river"), ("labwc", "labwc"), ("wayfire", "Wayfire"),
    ("cosmic-comp", "cosmic-comp"), ("phoc", "phoc"), ("weston", "Weston"), ("openbox", "Openbox"),
    ("fluxbox", "Fluxbox"), ("bspwm", "bspwm"), ("dwm", "dwm"), ("awesome", "awesome"),
    ("herbstluftwm", "herbstluftwm"), ("icewm", "IceWM"), ("enlightenment", "Enlightenment"),
    ("compiz", "Compiz"), ("wmaker", "Window Maker"), ("fvwm3", "FVWM"), ("fvwm2", "FVWM"),
];

pub fn wm() -> Option<String> {
    if !graphical() {
        return None;
    }
    // Only our own processes: the login screen runs a compositor as well.
    let uid = unsafe { libc::geteuid() };
    let mut running = Vec::new();
    for entry in fs::read_dir("/proc").ok()?.flatten() {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if pid.bytes().all(|b| b.is_ascii_digit()) && entry.metadata().is_ok_and(|m| m.uid() == uid) {
            running.extend(read(format!("/proc/{pid}/comm")));
        }
    }
    let name = WINDOW_MANAGERS.iter().find(|(p, _)| running.iter().any(|r| r == p))?.1;
    Some(match env("XDG_SESSION_TYPE").as_deref() {
        Some("wayland") => format!("{name} (Wayland)"),
        Some("x11") => format!("{name} (X11)"),
        _ => name.to_string(),
    })
}

fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = s == section;
        } else if inside {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key && !v.trim().is_empty() {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}

fn user_config() -> Option<PathBuf> {
    env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| util::home().map(|h| h.join(".config")))
}

fn is_plasma() -> bool {
    graphical() && desktop_id().is_some_and(|d| d.eq_ignore_ascii_case("kde"))
}

/// Plasma only writes a setting to ~/.config/kdeglobals when it differs from
/// the global theme. The theme's own values are in ~/.config/kdedefaults, and
/// distro defaults are in the system config directories.
fn kde_config_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(config) = user_config() {
        dirs.push(config.join("kdedefaults"));
        dirs.insert(0, config);
    }
    let system = env("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    dirs
}

fn kde_setting(dirs: &[PathBuf], section: &str, key: &str) -> Option<String> {
    dirs.iter()
        .filter_map(|d| read(d.join("kdeglobals")))
        .find_map(|t| ini_value(&t, section, key))
}

/// The global theme's id, e.g. "org.kde.breezedark.desktop".
fn plasma_theme_id(dirs: &[PathBuf]) -> Option<String> {
    dirs.iter().find_map(|d| {
        read(d.join("kdeglobals"))
            .and_then(|t| ini_value(&t, "KDE", "LookAndFeelPackage"))
            .or_else(|| read(d.join("package")).map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
    })
}

/// The name System Settings shows for a global theme, e.g. "Breeze Dark".
fn plasma_theme_name(id: &str) -> Option<String> {
    let mut roots = vec![PathBuf::from("/usr/share"), PathBuf::from("/usr/local/share")];
    roots.extend(util::home().map(|h| h.join(".local/share")));
    roots.iter().find_map(|r| {
        let dir = r.join("plasma/look-and-feel").join(id);
        read(dir.join("metadata.json"))
            .and_then(|t| plugin_name(&t))
            .or_else(|| ini_value(&read(dir.join("metadata.desktop"))?, "Desktop Entry", "Name"))
    })
}

/// KPlugin.Name from a metadata.json. Authors have a "Name" as well, but they
/// are nested deeper, so only look two levels down.
fn plugin_name(json: &str) -> Option<String> {
    let (mut depth, mut last) = (0, String::new());
    let mut naming = false;
    let mut chars = json.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ':' => naming = depth == 2 && last == "Name",
            '"' => {
                last.clear();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => last.extend(chars.next()),
                        c => last.push(c),
                    }
                }
                if naming {
                    return Some(last);
                }
            }
            _ => {}
        }
    }
    None
}

/// Look a setting up where the running desktop keeps it, then in GTK's file.
fn desktop_setting(gsettings: &str, gtk: &str) -> Option<String> {
    if !graphical() {
        return None;
    }
    let config = user_config()?;
    let desktop = desktop_id().unwrap_or_default().to_lowercase();
    if matches!(desktop.as_str(), "gnome" | "x-cinnamon" | "cinnamon" | "budgie" | "phosh") {
        let schema = if desktop.contains("cinnamon") {
            "org.cinnamon.desktop.interface"
        } else {
            "org.gnome.desktop.interface"
        };
        let out = util::run("gsettings", &["get", schema, gsettings], Duration::from_secs(1));
        if let Some(v) = out.map(|s| s.trim().trim_matches('\'').to_string()).filter(|s| !s.is_empty()) {
            return Some(v);
        }
    }
    ["gtk-4.0", "gtk-3.0"]
        .iter()
        .filter_map(|d| read(config.join(d).join("settings.ini")))
        .find_map(|t| ini_value(&t, "Settings", gtk))
}

pub fn theme() -> Option<String> {
    if is_plasma() {
        let id = plasma_theme_id(&kde_config_dirs())?;
        return Some(plasma_theme_name(&id).unwrap_or(id));
    }
    desktop_setting("gtk-theme", "gtk-theme-name")
}

pub fn icons() -> Option<String> {
    if is_plasma() {
        return kde_setting(&kde_config_dirs(), "Icons", "Theme");
    }
    desktop_setting("icon-theme", "gtk-icon-theme-name")
}

// ---- hardware -------------------------------------------------------------

pub fn cpu() -> Option<String> {
    let info = read("/proc/cpuinfo")?;
    let value = |key: &str| {
        info.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, v)| k.trim() == key && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string())
    };
    let threads = info
        .lines()
        .filter(|l| l.starts_with("processor") && l.contains(':'))
        .count();
    let name = value("model name")
        .or_else(|| arm_core(&value("CPU implementer")?, &value("CPU part")?))
        .or_else(|| value("cpu model"))
        .or_else(|| value("Hardware"))
        .unwrap_or_else(|| std::env::consts::ARCH.into());
    // Hybrid CPUs have a different limit per core, so take the highest.
    let max_khz = subdirs("/sys/devices/system/cpu")
        .iter()
        .filter_map(|d| read(d.join("cpufreq/cpuinfo_max_freq"))?.parse::<u64>().ok())
        .max();
    let mhz = max_khz
        .map(|k| k / 1000)
        .or_else(|| value("cpu MHz")?.parse::<f64>().ok().map(|m| m as u64));
    Some(util::format_cpu(&name, threads, mhz))
}

fn arm_core(implementer: &str, part: &str) -> Option<String> {
    let name = match (implementer, part) {
        ("0x41", "0xd03") => "Cortex-A53",
        ("0x41", "0xd04") => "Cortex-A35",
        ("0x41", "0xd05") => "Cortex-A55",
        ("0x41", "0xd07") => "Cortex-A57",
        ("0x41", "0xd08") => "Cortex-A72",
        ("0x41", "0xd09") => "Cortex-A73",
        ("0x41", "0xd0a") => "Cortex-A75",
        ("0x41", "0xd0b") => "Cortex-A76",
        ("0x41", "0xd0c") => "Neoverse N1",
        ("0x41", "0xd40") => "Neoverse V1",
        ("0x41", "0xd49") => "Neoverse N2",
        ("0x41", _) => "ARM",
        ("0x61", _) => "Apple Silicon",
        _ => return None,
    };
    Some(name.into())
}

pub fn gpus() -> Vec<String> {
    let found = pci::gpus();
    if !found.is_empty() {
        return found;
    }
    // Boards without PCI graphics (Raspberry Pi and friends).
    let mut found: Vec<String> = subdirs("/sys/class/drm")
        .iter()
        .filter_map(|d| read(d.join("device/uevent")))
        .filter_map(|u| u.lines().find_map(|l| l.strip_prefix("OF_COMPATIBLE_0=").map(str::to_string)))
        .collect();
    found.sort();
    found.dedup();
    found
}

fn meminfo(key: &str) -> Option<u64> {
    read("/proc/meminfo")?
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .map(|kib| kib * 1024)
}

pub fn memory() -> Option<(u64, u64)> {
    let total = meminfo("MemTotal")?;
    let free = meminfo("MemAvailable").or_else(|| meminfo("MemFree"))?;
    Some((total.saturating_sub(free), total))
}

pub fn swap() -> Option<(u64, u64)> {
    let total = meminfo("SwapTotal")?;
    Some((total.saturating_sub(meminfo("SwapFree")?), total))
}

/// Matches df: root's reserved blocks count as neither used nor available.
// The statvfs field types differ between 32- and 64-bit targets.
#[allow(clippy::unnecessary_cast)]
pub fn disk(path: &str) -> Option<(u64, u64)> {
    let path = std::ffi::CString::new(path).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let block = s.f_frsize as u64;
    let used = (s.f_blocks as u64).saturating_sub(s.f_bfree as u64);
    Some((used * block, s.f_blocks as u64 * block))
}

pub fn battery() -> Option<String> {
    let mut dirs = subdirs("/sys/class/power_supply");
    dirs.sort();
    // "Device" scope means a wireless mouse or keyboard, not this computer.
    let dir = dirs.into_iter().find(|d| {
        read(d.join("type")).as_deref() == Some("Battery")
            && read(d.join("scope")).as_deref() != Some("Device")
    })?;
    let level = read(dir.join("capacity"))?;
    Some(match read(dir.join("status")) {
        Some(s) if s != "Unknown" => format!("{level}% [{s}]"),
        _ => format!("{level}%"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release() {
        let kv = parse_os_release("ID=fedora\nPRETTY_NAME=\"Fedora Linux 45 (Workstation Edition)\"\n# x\n");
        assert_eq!(kv["ID"], "fedora");
        assert_eq!(kv["PRETTY_NAME"], "Fedora Linux 45 (Workstation Edition)");
    }

    #[test]
    fn dpkg_status() {
        let s = "Package: a\nStatus: install ok installed\n\nPackage: b\nStatus: deinstall ok config-files\n\nPackage: c\nStatus: hold ok installed\n";
        assert_eq!(count_dpkg(s), 2);
    }

    #[test]
    fn edid() {
        let mut e = vec![0u8; 128];
        e[72..77].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        e[77..90].copy_from_slice(b"DELL U2720Q\n ");
        assert_eq!(edid_name(&e).as_deref(), Some("DELL U2720Q"));
        assert_eq!(edid_name(&[]), None);
    }

    #[test]
    fn plasma_metadata() {
        let t = r#"{"KPlugin": {"Authors": [{"Email": "a@b", "Name": "KDE Team"}],
            "Id": "x", "Name": "Breeze \"Dark\"", "Name[de]": "Dunkel"}}"#;
        assert_eq!(plugin_name(t).as_deref(), Some("Breeze \"Dark\""));
        assert_eq!(plugin_name("{}"), None);
    }

    #[test]
    fn ini() {
        let t = "[Icons]\nTheme=breeze-dark\n[KDE]\nLookAndFeelPackage=org.kde.breeze\n";
        assert_eq!(ini_value(t, "Icons", "Theme").as_deref(), Some("breeze-dark"));
        assert_eq!(ini_value(t, "KDE", "Theme"), None);
    }
}
