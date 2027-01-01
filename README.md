# rustyfetch

A neofetch-style system summary in 100% Rust, for Linux, Windows and macOS.

No C code to compile. The only dependencies are `libc` (Linux, macOS) and
`windows-sys` (Windows), which are plain bindings to the OS.

## Build

    cargo build --release      # target/release/rustyfetch(.exe)
    cargo install --path .     # or put it in ~/.cargo/bin

Build on the OS you want to run it on. Needs Rust 1.80 or newer. macOS also
needs the Xcode command line tools (`xcode-select --install`), and Windows the
Visual Studio Build Tools, both only for the linker.

To cross-compile the Windows version from Fedora:

    sudo dnf install mingw64-gcc
    rustup target add x86_64-pc-windows-gnu
    cargo build --release --target x86_64-pc-windows-gnu

## Use

    rustyfetch                              # auto-detect everything
    rustyfetch --logo laptop --accent green
    rustyfetch --fields os,kernel,memory
    rustyfetch --add localip --disk /,/home
    rustyfetch --json
    rustyfetch --ansi > system.ans          # for a BBS: CP437, 16 colors, 80 columns
    rustyfetch --help

## Configure

    mkdir -p ~/.config/rustyfetch
    rustyfetch --print-config > ~/.config/rustyfetch/config

On Windows the directory is `%APPDATA%\rustyfetch`.

The logo is drawn at run time: a desktop, laptop or server with the OS name on
its screen. To use your own art, save it as `logos/<os id>.txt` in the config
directory (`fedora.txt`, `rocky.txt`, `macos.txt`, `windows.txt`). neofetch's
`${c1}` to `${c6}` color markers work.

## Good to know

- RPMs are counted by reading rpm's SQLite database directly. EL8 and older
  use a different format, so there it runs `rpm -qa` instead.
- Other programs are only run for the shell version, the GNOME, Cinnamon or
  MATE version, and `gsettings` for the theme.
- On Linux, Display shows each monitor's preferred mode, which the kernel
  exposes, and not a lower resolution you may have picked.
- GPU names come from `pci.ids` (package `hwdata` on Fedora and Rocky).
- The local IP is off by default, so screenshots are safe to post.

## Layout

    src/main.rs        entry point
    src/config.rs      command line and config file
    src/fields.rs      field list; gathers them in parallel
    src/session.rs     shell and terminal detection
    src/logo.rs        built-in and custom logos
    src/render.rs      text and JSON output
    src/platform/      one file per OS, all exposing the same functions
