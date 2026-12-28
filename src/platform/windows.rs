//! Windows: Win32 API and the registry.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::core::{BOOL, PCWSTR};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_MIRRORING_DRIVER, ENUM_CURRENT_SETTINGS,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleMode,
    CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::ProcessStatus::{K32EnumPageFilesW, ENUM_PAGE_FILE_INFORMATION};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, GetComputerNameExW, GetNativeSystemInfo, GetTickCount64,
    GlobalMemoryStatusEx, MEMORYSTATUSEX, PROCESSOR_ARCHITECTURE_AMD64,
    PROCESSOR_ARCHITECTURE_ARM64, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{GetActiveProcessorCount, ALL_PROCESSOR_GROUPS};

use super::{Chassis, Os};
use crate::util::{self, clean_dmi, count_dirs, env};

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
const CPU0: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

// ---- helpers --------------------------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|c| *c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

fn reg_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut buf = [0u16; 512];
    let mut size = size_of::<[u16; 512]>() as u32;
    let rc = unsafe {
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size)
    };
    let s = from_wide(&buf).trim().to_string();
    (rc == ERROR_SUCCESS && !s.is_empty()).then_some(s)
}

fn reg_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&mut value as *mut u32).cast(), &mut size)
    };
    (rc == ERROR_SUCCESS).then_some(value)
}

fn system_info() -> SYSTEM_INFO {
    unsafe {
        let mut si = zeroed();
        GetNativeSystemInfo(&mut si);
        si
    }
}

/// Older consoles ignore ANSI colors until asked.
pub fn init_console() {
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(out, &mut mode) != 0 {
            SetConsoleMode(out, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

pub fn terminal_width() -> Option<usize> {
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) == 0 {
            return None;
        }
        usize::try_from(info.srWindow.Right - info.srWindow.Left + 1).ok().filter(|w| *w > 0)
    }
}

pub fn fallback_terminal() -> Option<String> {
    Some("Windows Console".into())
}

pub fn root_disk() -> String {
    format!("{}\\", env("SystemDrive").unwrap_or_else(|| "C:".into()))
}

pub fn user() -> String {
    env("USERNAME").unwrap_or_else(|| "user".into())
}

pub fn hostname() -> String {
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buf.as_mut_ptr(), &mut len) } != 0;
    let name = from_wide(&buf);
    if ok && !name.is_empty() {
        name
    } else {
        env("COMPUTERNAME").unwrap_or_else(|| "localhost".into())
    }
}

// ---- system ---------------------------------------------------------------

fn build_number() -> u32 {
    reg_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "CurrentBuildNumber")
        .and_then(|b| b.parse().ok())
        .unwrap_or(0)
}

/// Windows 11 still calls itself "Windows 10" in the registry.
fn product_name(registry: &str, build: u32) -> String {
    if build >= 22000 {
        registry.replacen("Windows 10", "Windows 11", 1)
    } else {
        registry.to_string()
    }
}

pub fn os() -> Os {
    let raw = reg_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "ProductName");
    let name = product_name(raw.as_deref().unwrap_or("Windows"), build_number());
    let release = reg_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "DisplayVersion")
        .or_else(|| reg_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "ReleaseId"));
    let arch = match unsafe { system_info().Anonymous.Anonymous.wProcessorArchitecture } {
        PROCESSOR_ARCHITECTURE_AMD64 => "x86_64",
        PROCESSOR_ARCHITECTURE_ARM64 => "arm64",
        _ => "x86",
    };
    let mut pretty = name.clone();
    if let Some(r) = &release {
        pretty += &format!(" {r}");
    }
    Os {
        id: "windows".into(),
        version: name.trim_start_matches("Microsoft ").trim_start_matches("Windows ").to_string(),
        pretty: format!("{pretty} {arch}"),
    }
}

pub fn host() -> Option<String> {
    let value = |name| reg_string(HKEY_LOCAL_MACHINE, BIOS, name).and_then(|s| clean_dmi(&s));
    let vendor = value("SystemManufacturer");
    let product = value("SystemProductName").or_else(|| value("BaseBoardProduct"));
    match (vendor, product) {
        (Some(v), Some(p)) if p.to_lowercase().starts_with(&v.to_lowercase()) => Some(p),
        (Some(v), Some(p)) => Some(format!("{v} {p}")),
        (v, p) => p.or(v),
    }
}

pub fn chassis() -> Chassis {
    if battery().is_some() {
        Chassis::Laptop
    } else if reg_string(HKEY_LOCAL_MACHINE, CURRENT_VERSION, "InstallationType")
        .is_some_and(|t| t.starts_with("Server"))
    {
        Chassis::Server
    } else {
        Chassis::Desktop
    }
}

pub fn kernel() -> Option<String> {
    let part = |name| reg_dword(HKEY_LOCAL_MACHINE, CURRENT_VERSION, name);
    let major = part("CurrentMajorVersionNumber").unwrap_or(10);
    let minor = part("CurrentMinorVersionNumber").unwrap_or(0);
    let mut s = format!("Windows NT {major}.{minor}.{}", build_number());
    if let Some(ubr) = part("UBR") {
        s += &format!(".{ubr}");
    }
    Some(s)
}

pub fn uptime() -> Option<u64> {
    Some(unsafe { GetTickCount64() } / 1000)
}

pub fn packages() -> Vec<(String, usize)> {
    let scoop = env("SCOOP")
        .map(Into::into)
        .or_else(|| util::home().map(|h| h.join("scoop")))
        .map_or(0, |d: std::path::PathBuf| count_dirs(d.join("apps"), &["scoop"]));
    let choco = env("ChocolateyInstall").unwrap_or_else(|| r"C:\ProgramData\chocolatey".into());
    vec![
        ("scoop".into(), scoop),
        ("choco".into(), count_dirs(format!(r"{choco}\lib"), &[])),
    ]
}

pub fn powershell_version() -> Option<String> {
    reg_string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\PowerShell\3\PowerShellEngine", "PowerShellVersion")
}

pub fn ancestors() -> Vec<String> {
    let mut all = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            all.push((e.th32ProcessID, e.th32ParentProcessID, from_wide(&e.szExeFile)));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    let find = |pid: u32| all.iter().find(|(p, _, _)| *p == pid);
    let mut names = Vec::new();
    let mut pid = find(std::process::id()).map(|e| e.1);
    // Windows reuses pids, so a stale parent could form a loop: cap the walk.
    while let Some((_, parent, name)) = pid.filter(|p| *p != 0).and_then(find) {
        if names.len() >= 64 {
            break;
        }
        names.push(name.clone());
        pid = Some(*parent);
    }
    names
}

// ---- desktop --------------------------------------------------------------

fn adapters() -> Vec<DISPLAY_DEVICEW> {
    let mut found = Vec::new();
    for i in 0..64 {
        unsafe {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut d, 0) == 0 {
                break;
            }
            found.push(d);
        }
    }
    found
}

pub fn displays() -> Vec<String> {
    adapters()
        .iter()
        .filter(|d| d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0)
        .filter_map(|d| unsafe {
            let mut mode: DEVMODEW = zeroed();
            mode.dmSize = size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(d.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
                return None;
            }
            let mut s = format!("{}x{}", mode.dmPelsWidth, mode.dmPelsHeight);
            // 0 and 1 both mean "the hardware default".
            if mode.dmDisplayFrequency > 1 {
                s += &format!(" @ {} Hz", mode.dmDisplayFrequency);
            }
            Some(s)
        })
        .collect()
}

pub fn de() -> Option<String> {
    None
}

pub fn wm() -> Option<String> {
    Some("Desktop Window Manager".into())
}

pub fn theme() -> Option<String> {
    let light = reg_dword(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )?;
    Some(if light == 0 { "Dark" } else { "Light" }.into())
}

pub fn icons() -> Option<String> {
    None
}

// ---- hardware -------------------------------------------------------------

pub fn cpu() -> Option<String> {
    let name = reg_string(HKEY_LOCAL_MACHINE, CPU0, "ProcessorNameString")?;
    let threads = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize;
    // This is the base clock; Windows has no simple API for the boost clock.
    let mhz = reg_dword(HKEY_LOCAL_MACHINE, CPU0, "~MHz").map(u64::from);
    Some(util::format_cpu(&name, threads, mhz))
}

pub fn gpus() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    // One adapter is listed once per output it could drive.
    for d in adapters() {
        let name = from_wide(&d.DeviceString).trim().to_string();
        if d.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER == 0 && !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub fn memory() -> Option<(u64, u64)> {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut m) != 0)
            .then(|| (m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys))
    }
}

unsafe extern "system" fn add_page_file(
    context: *mut core::ffi::c_void,
    info: *mut ENUM_PAGE_FILE_INFORMATION,
    _name: PCWSTR,
) -> BOOL {
    let sum = &mut *context.cast::<(u64, u64)>();
    sum.0 += (*info).TotalInUse as u64;
    sum.1 += (*info).TotalSize as u64;
    1
}

pub fn swap() -> Option<(u64, u64)> {
    let mut pages = (0u64, 0u64);
    let ok = unsafe { K32EnumPageFilesW(Some(add_page_file), (&mut pages as *mut (u64, u64)).cast()) } != 0;
    let size = system_info().dwPageSize as u64;
    ok.then_some((pages.0 * size, pages.1 * size))
}

pub fn disk(path: &str) -> Option<(u64, u64)> {
    let path = wide(path);
    let (mut total, mut free) = (0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), null_mut(), &mut total, &mut free) } != 0;
    ok.then_some((total.saturating_sub(free), total))
}

pub fn battery() -> Option<String> {
    let mut s: SYSTEM_POWER_STATUS = unsafe { zeroed() };
    // Flag 128 is "no battery"; 255 means unknown for either field.
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 || s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
        return None;
    }
    let state = match (s.BatteryFlag & 8 != 0, s.ACLineStatus) {
        (true, _) => "Charging",
        (_, 1) => "Plugged in",
        _ => "Discharging",
    };
    Some(format!("{}% [{state}]", s.BatteryLifePercent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_11_name() {
        assert_eq!(product_name("Windows 10 Pro", 26100), "Windows 11 Pro");
        assert_eq!(product_name("Windows 10 Pro", 19045), "Windows 10 Pro");
        assert_eq!(product_name("Windows Server 2025 Datacenter", 26100), "Windows Server 2025 Datacenter");
    }
}
