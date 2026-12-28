//! One module per OS, each exposing the same set of functions.

pub struct Os {
    /// Lowercase id: "fedora", "windows", "macos", ...
    pub id: String,
    pub version: String,
    pub pretty: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Chassis {
    Desktop,
    Laptop,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Server,
}

#[cfg(unix)]
mod unix;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod pci;
#[cfg(target_os = "linux")]
mod rpmdb;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
compile_error!("rustyfetch supports Linux, macOS and Windows");
