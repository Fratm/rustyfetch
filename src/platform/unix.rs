//! Shared between Linux and macOS.

use std::ffi::CStr;
use std::os::raw::c_char;

use crate::util;

unsafe fn c_string(p: *const c_char) -> String {
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

/// (system name, release, machine)
pub fn uname() -> Option<(String, String, String)> {
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) != 0 {
            return None;
        }
        Some((
            c_string(u.sysname.as_ptr()),
            c_string(u.release.as_ptr()),
            c_string(u.machine.as_ptr()),
        ))
    }
}

/// The effective user, from the user database so that LDAP accounts work too.
pub fn user() -> String {
    unsafe {
        let pw = libc::getpwuid(libc::geteuid());
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            return c_string((*pw).pw_name);
        }
    }
    util::env("USER").unwrap_or_else(|| "user".into())
}

pub fn hostname() -> String {
    let mut buf = [0u8; 256];
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
    let name = String::from_utf8_lossy(&buf[..end]).into_owned();
    if ok && !name.is_empty() { name } else { "localhost".into() }
}

pub fn terminal_width() -> Option<usize> {
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        let ok = libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0;
        (ok && ws.ws_col > 0).then_some(ws.ws_col as usize)
    }
}

pub fn fallback_terminal() -> Option<String> {
    util::env("TERM").filter(|t| t != "dumb")
}

/// Homebrew keeps one directory per formula and per cask.
pub fn brew_packages() -> usize {
    ["/opt/homebrew", "/usr/local", "/home/linuxbrew/.linuxbrew"]
        .iter()
        .map(|p| util::count_dirs(format!("{p}/Cellar"), &[]) + util::count_dirs(format!("{p}/Caskroom"), &[]))
        .sum()
}
