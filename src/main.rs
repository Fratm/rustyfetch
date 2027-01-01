//! rustyfetch: a neofetch-style system summary for Linux, Windows and macOS.

mod config;
mod cp437;
mod fields;
mod logo;
mod platform;
mod render;
mod session;
mod util;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use config::{Action, ColorMode, Config};

fn main() -> ExitCode {
    let cfg = match config::load(std::env::args().skip(1)) {
        Ok(Action::Run(cfg)) => cfg,
        Ok(Action::Print(text)) => return emit(text.as_bytes()),
        Err(e) => {
            eprintln!("rustyfetch: {e}\nTry 'rustyfetch --help'.");
            return ExitCode::from(2);
        }
    };
    emit(&build(&cfg))
}

fn build(cfg: &Config) -> Vec<u8> {
    let os = platform::os();
    let info = fields::collect(cfg, &os);
    if cfg.json {
        return render::json(&info).into_bytes();
    }
    if cfg.ansi {
        // Meant for a file or a caller, so our own terminal has no say in it.
        // Stop at 79: filling column 80 makes many terminals add a blank line.
        let color = cfg.color != ColorMode::Never;
        return cp437::encode(&render::text(cfg, &os, &info, color, Some(79)));
    }
    let tty = io::stdout().is_terminal();
    let color = match cfg.color {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => {
            tty && std::env::var_os("NO_COLOR").map_or(true, |v| v.is_empty())
                && std::env::var("TERM").map_or(true, |t| t != "dumb")
        }
    };
    // Only fit to the window when there is one; piped output is never cut.
    let width = if tty { platform::terminal_width() } else { None };
    render::text(cfg, &os, &info, color, width).into_bytes()
}

/// Write to stdout, treating a closed pipe (`rustyfetch | head`) as success.
fn emit(bytes: &[u8]) -> ExitCode {
    platform::init_console();
    let mut out = io::stdout().lock();
    match out.write_all(bytes).and_then(|_| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rustyfetch: {e}");
            ExitCode::FAILURE
        }
    }
}
