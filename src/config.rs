//! Command line and config file handling. The command line wins.

use std::path::{Path, PathBuf};

use crate::{fields, util};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ColorMode {
    Auto,
    Always,
    Never,
}

#[derive(Debug)]
pub struct Config {
    pub fields: Vec<String>,
    pub logo: String,
    pub accent: Option<u8>,
    pub color: ColorMode,
    pub separator: String,
    pub color_blocks: bool,
    pub gap: usize,
    pub disks: Vec<String>,
    pub json: bool,
    /// Classic BBS ANSI: CP437, CR LF, 16 colors, 80 columns.
    pub ansi: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            fields: fields::DEFAULT.iter().map(|s| s.to_string()).collect(),
            logo: "auto".into(),
            accent: None,
            color: ColorMode::Auto,
            separator: ": ".into(),
            color_blocks: true,
            gap: 3,
            disks: Vec::new(),
            json: false,
            ansi: false,
        }
    }
}

pub enum Action {
    Run(Config),
    Print(String),
}

const HELP: &str = "\
rustyfetch - system information at a glance

USAGE: rustyfetch [OPTIONS]

  -l, --logo <NAME|FILE>   auto, crt, laptop, server, none, or a text file
      --no-logo            same as --logo none
  -f, --fields <A,B,..>    show exactly these fields, in this order
      --add <A,B,..>       show these as well
      --hide <A,B,..>      leave these out
      --disk <A,B,..>      disks to report, e.g. /,/home or C:\\,D:\\
      --accent <COLOR>     red, green, blue, bright-cyan, ... or 0-255
      --color <WHEN>       auto, always, never
      --no-blocks          leave out the color blocks
      --stdout             plain text: no logo, no colors
      --ansi               BBS-style ANSI: CP437, 16 colors, 80 columns
  -j, --json               print the fields as JSON
  -c, --config <FILE>      use this config file
      --print-config       print a commented example config
      --list-fields        list every field name
  -h, --help
  -V, --version

A file named <config dir>/logos/<os id>.txt (fedora.txt, rocky.txt, macos.txt,
windows.txt, ...) replaces the logo on that system. neofetch-style ${c1} to
${c6} color markers work in logo files.
";

const EXAMPLE: &str = "\
# rustyfetch config. Every line is optional; these are the defaults.

# What to show, in order. See: rustyfetch --list-fields
fields = {FIELDS}

# auto, crt, laptop, server, none, or the path to a text file
logo = auto

# auto (picked per OS), a color name, or 0-255
accent = auto

# auto, always, never
color = auto

# Quote it to keep the spaces
separator = \": \"

color_blocks = true
gap = 3

# auto is the root filesystem (or system drive). Otherwise: /, /home
disks = auto
";

pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| Path::new(&d).join("rustyfetch"))
    } else {
        util::env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| util::home().map(|h| h.join(".config")))
            .map(|d| d.join("rustyfetch"))
    }
}

pub fn load(args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut config_file = None;
    let mut settings: Vec<(&'static str, String)> = Vec::new();
    let mut args = args;

    while let Some(arg) = args.next() {
        let (flag, mut inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };
        let mut value = |args: &mut dyn Iterator<Item = String>| {
            inline
                .take()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Action::Print(HELP.into())),
            "-V" | "--version" => {
                return Ok(Action::Print(format!("rustyfetch {}\n", env!("CARGO_PKG_VERSION"))))
            }
            "--print-config" => {
                return Ok(Action::Print(EXAMPLE.replace("{FIELDS}", &fields::DEFAULT.join(", "))))
            }
            "--list-fields" => return Ok(Action::Print(fields::describe())),
            "-c" | "--config" => config_file = Some(PathBuf::from(value(&mut args)?)),
            "-l" | "--logo" => settings.push(("logo", value(&mut args)?)),
            "-f" | "--fields" => settings.push(("fields", value(&mut args)?)),
            "--add" => settings.push(("add", value(&mut args)?)),
            "--hide" => settings.push(("hide", value(&mut args)?)),
            "--disk" => settings.push(("disks", value(&mut args)?)),
            "--accent" => settings.push(("accent", value(&mut args)?)),
            "--color" => settings.push(("color", value(&mut args)?)),
            "--no-logo" => settings.push(("logo", "none".into())),
            "--no-blocks" => settings.push(("color_blocks", "false".into())),
            "--ansi" => settings.push(("ansi", "true".into())),
            "-j" | "--json" => settings.push(("json", "true".into())),
            "--stdout" => {
                settings.push(("logo", "none".into()));
                settings.push(("color", "never".into()));
                settings.push(("color_blocks", "false".into()));
            }
            _ => return Err(format!("unknown option '{flag}'")),
        }
        if inline.is_some() {
            return Err(format!("{flag} does not take a value"));
        }
    }

    let mut cfg = Config::default();
    let explicit = config_file.is_some();
    if let Some(path) = config_file.or_else(|| config_dir().map(|d| d.join("config"))) {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                cfg.parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Err(e) if explicit || e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", path.display()));
            }
            Err(_) => {}
        }
    }
    for (key, value) in settings {
        cfg.set(key, &value)?;
    }
    if cfg.ansi && cfg.json {
        return Err("--ansi and --json cannot be combined".into());
    }
    Ok(Action::Run(cfg))
}

impl Config {
    fn parse(&mut self, text: &str) -> Result<(), String> {
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", n + 1))?;
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            self.set(key.trim(), value)
                .map_err(|e| format!("line {}: {e}", n + 1))?;
        }
        Ok(())
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "fields" => self.fields = field_list(value)?,
            "add" => {
                for f in field_list(value)? {
                    if !self.fields.contains(&f) {
                        self.fields.push(f);
                    }
                }
            }
            "hide" => {
                let hide = field_list(value)?;
                self.fields.retain(|f| !hide.contains(f));
            }
            "logo" => self.logo = value.to_string(),
            "accent" => self.accent = parse_color(value)?,
            "color" => {
                self.color = match value {
                    "auto" => ColorMode::Auto,
                    "always" => ColorMode::Always,
                    "never" => ColorMode::Never,
                    _ => return Err(format!("color must be auto, always or never, not '{value}'")),
                }
            }
            "separator" => self.separator = value.to_string(),
            "color_blocks" => {
                self.color_blocks = value
                    .parse()
                    .map_err(|_| format!("color_blocks must be true or false, not '{value}'"))?
            }
            "gap" => {
                self.gap = value
                    .parse()
                    .ok()
                    .filter(|g| *g <= 40)
                    .ok_or_else(|| format!("gap must be 0 to 40, not '{value}'"))?
            }
            "disks" if value == "auto" => self.disks.clear(),
            "disks" => self.disks = split_list(value),
            "ansi" => self.ansi = value == "true",
            "json" => self.json = value == "true",
            _ => return Err(format!("unknown setting '{key}'")),
        }
        Ok(())
    }
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn field_list(value: &str) -> Result<Vec<String>, String> {
    let list: Vec<String> = split_list(value).iter().map(|s| s.to_ascii_lowercase()).collect();
    match list.iter().find(|f| !fields::ALL.iter().any(|(k, _, _)| k == f)) {
        Some(bad) => Err(format!("unknown field '{bad}' (see --list-fields)")),
        None => Ok(list),
    }
}

fn parse_color(value: &str) -> Result<Option<u8>, String> {
    const NAMES: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
    let v = value.to_ascii_lowercase();
    if v == "auto" {
        return Ok(None);
    }
    if let Ok(n) = v.parse::<u8>() {
        return Ok(Some(n));
    }
    let (base, offset) = match v.strip_prefix("bright-") {
        Some(rest) => (rest, 8),
        None => (v.as_str(), 0),
    };
    NAMES
        .iter()
        .position(|n| *n == base)
        .map(|i| Some(i as u8 + offset))
        .ok_or_else(|| format!("unknown color '{value}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Config, String> {
        // Point at an empty file so a real user config cannot affect the tests.
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let args = ["-c", null].into_iter().chain(args.iter().copied()).map(|s| s.to_string());
        match load(args)? {
            Action::Run(c) => Ok(c),
            Action::Print(_) => Err("printed".into()),
        }
    }

    #[test]
    fn flags() {
        let c = run(&["--fields=os,cpu", "--add", "localip", "--hide", "os", "--accent", "bright-cyan"]).unwrap();
        assert_eq!(c.fields, ["cpu", "localip"]);
        assert_eq!(c.accent, Some(14));
        assert!(run(&["--fields", "bogus"]).is_err());
        assert!(run(&["--json=yes"]).is_err());
        assert!(run(&["--logo"]).is_err());
        assert!(run(&["--ansi"]).unwrap().ansi);
        assert!(run(&["--ansi", "--json"]).is_err());
    }

    #[test]
    fn example_config_is_the_default() {
        let mut c = Config::default();
        c.parse(&EXAMPLE.replace("{FIELDS}", &fields::DEFAULT.join(", "))).unwrap();
        assert_eq!(format!("{c:?}"), format!("{:?}", Config::default()));
    }
}
