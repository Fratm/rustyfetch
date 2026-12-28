//! rustyfetch: a neofetch-style system summary for Linux, Windows and macOS.

mod config;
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
        Ok(Action::Print(text)) => return emit(&text),
        Err(e) => {
            eprintln!("rustyfetch: {e}\nTry 'rustyfetch --help'.");
            return ExitCode::from(2);
        }
    };
    emit(&build(&cfg))
}

fn build(cfg: &Config) -> String {
    let os = platform::os();
    let info = fields::collect(cfg, &os);
    if cfg.json {
        return render::json(&info);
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
    render::text(cfg, &os, &info, color, width)
}

/// Write to stdout, treating a closed pipe (`rustyfetch | head`) as success.
fn emit(text: &str) -> ExitCode {
    platform::init_console();
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rustyfetch: {e}");
            ExitCode::FAILURE
        }
    }
}
