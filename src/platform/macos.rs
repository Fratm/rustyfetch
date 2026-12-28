//! macOS: sysctl, Mach, IOKit, CoreGraphics and CoreFoundation.

use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int};
use std::time::{SystemTime, UNIX_EPOCH};

pub use super::unix::{fallback_terminal, hostname, terminal_width, user};
use super::{unix, Chassis, Os};
use crate::util;

type CFTypeRef = *const c_void;
type IoObject = u32;

const UTF8: u32 = 0x0800_0100;
const CF_NUMBER_SINT64: isize = 4;
/// kIORegistryIterateRecursively | kIORegistryIterateParents
const SEARCH_PARENTS: u32 = 3;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFPreferencesAnyApplication: CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, encoding: u32) -> CFTypeRef;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
    fn CFDataGetLength(d: CFTypeRef) -> isize;
    fn CFNumberGetValue(n: CFTypeRef, kind: isize, out: *mut c_void) -> u8;
    fn CFBooleanGetValue(b: CFTypeRef) -> u8;
    fn CFPreferencesCopyAppValue(key: CFTypeRef, app: CFTypeRef) -> CFTypeRef;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, iter: *mut IoObject) -> c_int;
    fn IOIteratorNext(iter: IoObject) -> IoObject;
    fn IOObjectRelease(obj: IoObject) -> c_int;
    fn IORegistryEntryFromPath(port: u32, path: *const c_char) -> IoObject;
    fn IORegistryEntrySearchCFProperty(
        entry: IoObject,
        plane: *const c_char,
        key: CFTypeRef,
        alloc: CFTypeRef,
        options: u32,
    ) -> CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
    fn CGDisplayModeGetPixelWidth(mode: *mut c_void) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: *mut c_void) -> usize;
    fn CGDisplayModeGetWidth(mode: *mut c_void) -> usize;
    fn CGDisplayModeGetHeight(mode: *mut c_void) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
    fn CGDisplayModeRelease(mode: *mut c_void);
}

// ---- safe wrappers --------------------------------------------------------

/// An owned CoreFoundation object.
struct Cf(CFTypeRef);

impl Cf {
    fn new(p: CFTypeRef) -> Option<Cf> {
        (!p.is_null()).then_some(Cf(p))
    }

    fn string(s: &str) -> Option<Cf> {
        let c = CString::new(s).ok()?;
        Cf::new(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
    }

    /// Text from a CFString, or from a CFData holding a C string.
    fn text(&self) -> Option<String> {
        unsafe {
            let id = CFGetTypeID(self.0);
            let raw = if id == CFStringGetTypeID() {
                let mut buf = [0u8; 512];
                if CFStringGetCString(self.0, buf.as_mut_ptr().cast(), buf.len() as isize, UTF8) == 0 {
                    return None;
                }
                CStr::from_bytes_until_nul(&buf).ok()?.to_bytes().to_vec()
            } else if id == CFDataGetTypeID() {
                let len = usize::try_from(CFDataGetLength(self.0)).ok()?;
                if len == 0 {
                    return None;
                }
                let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(self.0), len);
                bytes.split(|b| *b == 0).next()?.to_vec()
            } else {
                return None;
            };
            let s = String::from_utf8_lossy(&raw).trim().to_string();
            (!s.is_empty()).then_some(s)
        }
    }

    fn number(&self) -> Option<i64> {
        let mut n = 0i64;
        unsafe {
            (CFGetTypeID(self.0) == CFNumberGetTypeID()
                && CFNumberGetValue(self.0, CF_NUMBER_SINT64, (&mut n as *mut i64).cast()) != 0)
                .then_some(n)
        }
    }

    fn boolean(&self) -> Option<bool> {
        unsafe { (CFGetTypeID(self.0) == CFBooleanGetTypeID()).then(|| CFBooleanGetValue(self.0) != 0) }
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

/// An owned IOKit registry entry.
struct Entry(IoObject);

impl Entry {
    fn property(&self, key: &str) -> Option<Cf> {
        let key = Cf::string(key)?;
        Cf::new(unsafe {
            IORegistryEntrySearchCFProperty(self.0, c"IOService".as_ptr(), key.0, std::ptr::null(), SEARCH_PARENTS)
        })
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        unsafe {
            IOObjectRelease(self.0);
        }
    }
}

fn services(class: &CStr) -> Vec<Entry> {
    let mut found = Vec::new();
    unsafe {
        let matching = IOServiceMatching(class.as_ptr());
        let mut iter = 0;
        // This call consumes the matching dictionary.
        if matching.is_null() || IOServiceGetMatchingServices(0, matching, &mut iter) != 0 {
            return found;
        }
        let iter = Entry(iter);
        loop {
            match IOIteratorNext(iter.0) {
                0 => break,
                obj => found.push(Entry(obj)),
            }
        }
    }
    found
}

fn sysctl_raw(name: &str) -> Option<Vec<u8>> {
    let name = CString::new(name).ok()?;
    let mut len = 0usize;
    unsafe {
        if libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buf.truncate(len);
        Some(buf)
    }
}

fn sysctl_string(name: &str) -> Option<String> {
    let raw = sysctl_raw(name)?;
    let s = String::from_utf8_lossy(raw.split(|b| *b == 0).next()?).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Integers come back as 4 or 8 bytes depending on the name.
fn sysctl_u64(name: &str) -> Option<u64> {
    let raw = sysctl_raw(name)?;
    match raw.len() {
        4 => Some(u32::from_ne_bytes(raw.try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(raw.try_into().ok()?)),
        _ => None,
    }
}

// ---- system ---------------------------------------------------------------

pub fn init_console() {}

pub fn powershell_version() -> Option<String> {
    None
}

pub fn root_disk() -> String {
    "/".into()
}

pub fn os() -> Os {
    let version = sysctl_string("kern.osproductversion").unwrap_or_default();
    let mut parts = version.split('.');
    let codename = match (parts.next(), parts.next()) {
        (Some("26"), _) => "Tahoe ",
        (Some("15"), _) => "Sequoia ",
        (Some("14"), _) => "Sonoma ",
        (Some("13"), _) => "Ventura ",
        (Some("12"), _) => "Monterey ",
        (Some("11"), _) => "Big Sur ",
        (Some("10"), Some("15")) => "Catalina ",
        (Some("10"), Some("14")) => "Mojave ",
        (Some("10"), Some("13")) => "High Sierra ",
        _ => "",
    };
    let build = sysctl_string("kern.osversion").map(|b| format!(" ({b})")).unwrap_or_default();
    // An Intel build under Rosetta would see x86_64; report the real hardware.
    let arch = if sysctl_u64("hw.optional.arm64") == Some(1) {
        "arm64".into()
    } else {
        unix::uname().map(|u| u.2).unwrap_or_default()
    };
    Os {
        id: "macos".into(),
        pretty: format!("macOS {codename}{version}{build} {arch}"),
        version,
    }
}

pub fn host() -> Option<String> {
    let model = sysctl_string("hw.model")?;
    // Apple Silicon machines carry their marketing name; Intel ones do not.
    let entry = unsafe { IORegistryEntryFromPath(0, c"IODeviceTree:/product".as_ptr()) };
    let name = if entry != 0 {
        Entry(entry).property("product-name").and_then(|p| p.text())
    } else {
        None
    };
    let name = name.or_else(|| {
        Some(
            match model.as_str() {
                "Macmini8,1" => "Mac mini (2018)",
                "Macmini7,1" => "Mac mini (Late 2014)",
                "MacBookPro11,4" | "MacBookPro11,5" => "MacBook Pro (15-inch, Mid 2015)",
                "MacBookPro12,1" => "MacBook Pro (13-inch, Early 2015)",
                "MacPro7,1" => "Mac Pro (2019)",
                _ => return None,
            }
            .to_string(),
        )
    });
    Some(match name {
        Some(n) => format!("{n} [{model}]"),
        None => model,
    })
}

pub fn chassis() -> Chassis {
    if battery().is_some() {
        Chassis::Laptop
    } else {
        Chassis::Desktop
    }
}

pub fn kernel() -> Option<String> {
    unix::uname().map(|(name, release, _)| format!("{name} {release}"))
}

pub fn uptime() -> Option<u64> {
    // struct timeval: the seconds are the first eight bytes.
    let boot = i64::from_ne_bytes(sysctl_raw("kern.boottime")?.get(..8)?.try_into().ok()?);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    now.checked_sub(u64::try_from(boot).ok()?)
}

pub fn packages() -> Vec<(String, usize)> {
    vec![
        ("brew".into(), unix::brew_packages()),
        ("macports".into(), util::count_dirs("/opt/local/var/macports/software", &[])),
    ]
}

pub fn ancestors() -> Vec<String> {
    let mut names = Vec::new();
    let mut pid = unsafe { libc::getppid() };
    while pid > 1 && names.len() < 64 {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as c_int;
        let got = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
        };
        if got != size {
            break; // another user's process, such as root's login
        }
        let raw = if info.pbi_name[0] != 0 { &info.pbi_name[..] } else { &info.pbi_comm[..] };
        let bytes: Vec<u8> = raw.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
        names.push(String::from_utf8_lossy(&bytes).into_owned());
        pid = info.pbi_ppid as c_int;
    }
    names
}

// ---- desktop --------------------------------------------------------------

pub fn displays() -> Vec<String> {
    let mut ids = [0u32; 16];
    let mut count = 0;
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) } != 0 {
        return Vec::new();
    }
    ids.iter()
        .take(count as usize)
        .filter_map(|id| unsafe {
            let mode = CGDisplayCopyDisplayMode(*id);
            if mode.is_null() {
                return None;
            }
            let (pw, ph) = (CGDisplayModeGetPixelWidth(mode), CGDisplayModeGetPixelHeight(mode));
            let (w, h) = (CGDisplayModeGetWidth(mode), CGDisplayModeGetHeight(mode));
            let hz = CGDisplayModeGetRefreshRate(mode);
            CGDisplayModeRelease(mode);
            let mut s = format!("{pw}x{ph}");
            if hz >= 1.0 {
                s += &format!(" @ {hz:.0} Hz");
            }
            if (w, h) != (pw, ph) {
                s += &format!(" (as {w}x{h})");
            }
            Some(s)
        })
        .collect()
}

pub fn de() -> Option<String> {
    Some("Aqua".into())
}

pub fn wm() -> Option<String> {
    Some("Quartz Compositor".into())
}

pub fn theme() -> Option<String> {
    // The key only exists in dark mode.
    let key = Cf::string("AppleInterfaceStyle")?;
    let style = Cf::new(unsafe { CFPreferencesCopyAppValue(key.0, kCFPreferencesAnyApplication) });
    Some(style.and_then(|s| s.text()).unwrap_or_else(|| "Light".into()))
}

pub fn icons() -> Option<String> {
    None
}

// ---- hardware -------------------------------------------------------------

pub fn cpu() -> Option<String> {
    let name = sysctl_string("machdep.cpu.brand_string")?;
    let threads = sysctl_u64("hw.logicalcpu").unwrap_or(0) as usize;
    // Apple Silicon does not publish a frequency.
    let mhz = sysctl_u64("hw.cpufrequency_max").map(|hz| hz / 1_000_000);
    Some(util::format_cpu(&name, threads, mhz))
}

pub fn gpus() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    // "model" is on the accelerator (Apple Silicon) or its PCI parent (Intel).
    for entry in services(c"IOAccelerator") {
        if let Some(name) = entry.property("model").and_then(|p| p.text()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// App memory + wired + compressed, as Activity Monitor's "Memory Used".
#[allow(deprecated)] // libc would rather we used the mach2 crate
pub fn memory() -> Option<(u64, u64)> {
    let total = sysctl_u64("hw.memsize")?;
    let page = sysctl_u64("hw.pagesize")?;
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<c_int>()) as u32;
    let ok = unsafe {
        libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            (&mut vm as *mut libc::vm_statistics64).cast(),
            &mut count,
        )
    } == 0;
    if !ok {
        return None;
    }
    let app = (vm.internal_page_count as u64).saturating_sub(vm.purgeable_count as u64);
    let used = app + vm.wire_count as u64 + vm.compressor_page_count as u64;
    Some(((used * page).min(total), total))
}

pub fn swap() -> Option<(u64, u64)> {
    // struct xsw_usage { u64 total, avail, used; ... }
    let raw = sysctl_raw("vm.swapusage")?;
    let word = |i: usize| Some(u64::from_ne_bytes(raw.get(i * 8..i * 8 + 8)?.try_into().ok()?));
    Some((word(2)?, word(0)?))
}

pub fn disk(path: &str) -> Option<(u64, u64)> {
    let path = CString::new(path).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(path.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let block = s.f_bsize as u64;
    // APFS volumes share one pool, so this is the whole container's usage.
    Some((s.f_blocks.saturating_sub(s.f_bavail) * block, s.f_blocks * block))
}

pub fn battery() -> Option<String> {
    let bat = services(c"AppleSmartBattery").into_iter().next()?;
    let number = |key: &str| bat.property(key).and_then(|p| p.number());
    let (now, max) = (number("CurrentCapacity")?, number("MaxCapacity")?);
    if max <= 0 {
        return None;
    }
    let flag = |key: &str| bat.property(key).and_then(|p| p.boolean()).unwrap_or(false);
    let state = if flag("IsCharging") {
        "Charging"
    } else if flag("ExternalConnected") {
        "Plugged in"
    } else {
        "Discharging"
    };
    Some(format!("{}% [{state}]", (now * 100 + max / 2) / max))
}
