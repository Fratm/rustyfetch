//! Shell and terminal detection, by walking up the process tree.

use std::sync::OnceLock;
use std::time::Duration;

use crate::{platform, util};

const SHELLS: &[&str] = &[
    "bash", "zsh", "fish", "nu", "sh", "dash", "ash", "ksh", "ksh93", "mksh", "tcsh", "csh",
    "elvish", "xonsh", "pwsh", "powershell", "cmd", "busybox",
];

/// Programs that can sit between us, the shell and the terminal.
const WRAPPERS: &[&str] = &[
    "sudo", "su", "doas", "cargo", "make", "time", "env", "script", "watch", "hyperfine", "strace",
    "login", "timeout", "xargs", "rustyfetch",
];

/// Parent process names, nearest first, normalized.
fn ancestors() -> &'static [String] {
    static CACHE: OnceLock<Vec<String>> = OnceLock::new();
    CACHE.get_or_init(|| platform::ancestors().iter().map(|n| normalize(n)).collect())
}

/// "-bash" (login shell), "/usr/bin/bash" and "Bash.exe" all become "bash".
fn normalize(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    let base = base.strip_prefix('-').unwrap_or(base).to_ascii_lowercase();
    base.strip_suffix(".exe").map(str::to_string).unwrap_or(base)
}

pub fn shell() -> Option<String> {
    let name = ancestors()
        .iter()
        .find(|n| SHELLS.contains(&n.as_str()))
        .cloned()
        .or_else(|| util::env("SHELL").map(|s| normalize(&s)))?;
    let version = match name.as_str() {
        "bash" | "zsh" | "fish" | "nu" | "elvish" | "xonsh" => {
            util::run(&name, &["--version"], Duration::from_secs(1))
                .and_then(|out| util::find_version(&out))
        }
        "powershell" => platform::powershell_version(),
        _ => None,
    };
    let pretty = match name.as_str() {
        "powershell" => "Windows PowerShell",
        "pwsh" => "PowerShell",
        "nu" => "Nushell",
        other => other,
    };
    Some(match version {
        Some(v) => format!("{pretty} {v}"),
        None => pretty.to_string(),
    })
}

pub fn terminal() -> Option<String> {
    let chain = ancestors();
    // Multiplexers detach from the real terminal, so report them instead.
    if util::env("TMUX").is_some() {
        return Some("tmux".into());
    }
    if util::env("STY").is_some() {
        return Some("screen".into());
    }
    if util::env("SSH_TTY").is_some() || util::env("SSH_CONNECTION").is_some() {
        return Some(match util::env("SSH_TTY") {
            Some(tty) => format!("{tty} (SSH)"),
            None => "SSH".into(),
        });
    }
    if util::env("WT_SESSION").is_some() {
        return Some("Windows Terminal".into());
    }
    if let Some(program) = util::env("TERM_PROGRAM") {
        let name = pretty_terminal(&normalize(&program)).unwrap_or(program);
        return Some(match util::env("TERM_PROGRAM_VERSION") {
            Some(v) => format!("{name} {v}"),
            None => name,
        });
    }
    let candidate = chain
        .iter()
        .find(|n| !SHELLS.contains(&n.as_str()) && !WRAPPERS.contains(&n.as_str()))
        .filter(|n| !matches!(n.as_str(), "systemd" | "init" | "launchd" | "explorer"));
    if let Some(name) = candidate {
        return Some(pretty_terminal(name).unwrap_or_else(|| name.clone()));
    }
    platform::fallback_terminal()
}

fn pretty_terminal(name: &str) -> Option<String> {
    Some(
        match name {
            "gnome-terminal-server" | "gnome-terminal-" | "gnome-terminal" => "GNOME Terminal",
            "ptyxis" | "ptyxis-agent" => "Ptyxis",
            "kgx" | "gnome-console" => "GNOME Console",
            "konsole" => "Konsole",
            "xfce4-terminal" => "Xfce Terminal",
            "mate-terminal" => "MATE Terminal",
            "tilix" => "Tilix",
            "terminator" => "Terminator",
            "alacritty" => "Alacritty",
            "kitty" => "kitty",
            "wezterm" | "wezterm-gui" => "WezTerm",
            "ghostty" => "Ghostty",
            "foot" | "footclient" => "foot",
            "code" | "vscode" => "VS Code",
            "apple_terminal" | "terminal" => "Apple Terminal",
            "iterm.app" | "iterm2" | "itermserver" => "iTerm2",
            "windowsterminal" => "Windows Terminal",
            "conhost" | "openconsole" => "Windows Console",
            _ => return None,
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(normalize("-bash"), "bash");
        assert_eq!(normalize("/usr/bin/zsh"), "zsh");
        assert_eq!(normalize(r"C:\Windows\System32\CMD.EXE"), "cmd");
    }
}
