//! Logos: a little computer with the OS name on its screen, drawn at run time
//! so that every distro gets one, or a text file supplied by the user.

use std::path::PathBuf;

use crate::config::{config_dir, Config};
use crate::platform::{self, Chassis, Os};

/// Piece of a line, with the palette slot (1-6) that colors it.
pub type Span = (u8, String);

pub struct Logo {
    pub lines: Vec<Vec<Span>>,
    pub width: usize,
}

const SCREEN: usize = 27;

pub fn load(cfg: &Config, os: &Os) -> Option<Logo> {
    let lines = match cfg.logo.as_str() {
        "none" => return None,
        "crt" => crt(os),
        "laptop" => laptop(os),
        "server" => server(os),
        "auto" => match custom(os) {
            Some(text) => parse(&text),
            None => match platform::chassis() {
                Chassis::Laptop => laptop(os),
                Chassis::Server => server(os),
                Chassis::Desktop => crt(os),
            },
        },
        path => match std::fs::read_to_string(expand(path)) {
            Ok(text) => parse(&text),
            Err(e) => {
                eprintln!("rustyfetch: logo '{path}': {e}");
                crt(os)
            }
        },
    };
    let width = lines
        .iter()
        .map(|l| l.iter().map(|(_, s)| s.chars().count()).sum())
        .max()
        .unwrap_or(0);
    Some(Logo { lines, width })
}

fn custom(os: &Os) -> Option<String> {
    // The id comes from os-release; keep it to a plain file name.
    let id: String = os.id.chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
    std::fs::read_to_string(config_dir()?.join("logos").join(format!("{id}.txt"))).ok()
}

fn expand(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), crate::util::home()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => path.into(),
    }
}

/// Parse a text logo with neofetch's ${c1}..${c6} color markers.
fn parse(text: &str) -> Vec<Vec<Span>> {
    let mut color = 1;
    text.lines()
        .map(|line| {
            // Tabs and escape codes would break the column math.
            let line: String = line
                .replace('\t', "    ")
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            let mut spans = Vec::new();
            let mut rest = line.as_str();
            while let Some(i) = rest.find("${c") {
                let marker = &rest.as_bytes()[i..];
                if marker.len() >= 5 && (b'1'..=b'6').contains(&marker[3]) && marker[4] == b'}' {
                    spans.push((color, rest[..i].to_string()));
                    color = marker[3] - b'0';
                    rest = &rest[i + 5..];
                } else {
                    spans.push((color, rest[..i + 3].to_string()));
                    rest = &rest[i + 3..];
                }
            }
            spans.push((color, rest.to_string()));
            spans
        })
        .collect()
}

// ---- built-in art ---------------------------------------------------------

const FRAME: u8 = 2;
const TEXT: u8 = 1;
const DIM: u8 = 3;

/// The inside of the screen: 7 rows, SCREEN columns.
fn screen(os: &Os) -> Vec<Vec<Span>> {
    let mut rows = vec![vec![(TEXT, " ".repeat(SCREEN))]];
    for row in big_text(&short_name(os)) {
        rows.push(vec![(TEXT, format!("{row:^SCREEN$}"))]);
    }
    rows.push(vec![(TEXT, " ".repeat(SCREEN))]);
    let version: String = os.version.chars().take(SCREEN - 6).collect();
    let version = if version.is_empty() { "ready".into() } else { version };
    rows.push(vec![(DIM, "  > ".into()), (FRAME, format!("{version:<w$}", w = SCREEN - 4))]);
    rows.push(vec![(DIM, "  > ".into()), (TEXT, format!("{:<w$}", "█", w = SCREEN - 4))]);
    rows
}

fn framed(os: &Os, left: &str, right: &str) -> Vec<Vec<Span>> {
    screen(os)
        .into_iter()
        .map(|row| {
            let mut line = vec![(FRAME, left.to_string())];
            line.extend(row);
            line.push((FRAME, right.to_string()));
            line
        })
        .collect()
}

fn frame(s: &str) -> Vec<Span> {
    vec![(FRAME, s.to_string())]
}

fn crt(os: &Os) -> Vec<Vec<Span>> {
    let mut art = vec![
        frame("╭─────────────────────────────────╮"),
        frame("│ ╭─────────────────────────────╮ │"),
    ];
    art.extend(framed(os, "│ │ ", " │ │"));
    art.extend([
        frame("│ ╰─────────────────────────────╯ │"),
        vec![(FRAME, "│  ".into()), (DIM, "≡≡≡≡≡≡".into()), (FRAME, "                 ◦ ◦  ".into()), (TEXT, "●".into()), (FRAME, "  │".into())],
        frame("╰────────┬───────────────┬────────╯"),
        frame("╭────────┴───────────────┴────────╮"),
        vec![(FRAME, "│ ".into()), (DIM, "▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪  ▪▪▪▪▪▪▪".into()), (FRAME, " │".into())],
        vec![(FRAME, "│ ".into()), (DIM, "▪▪▪ ▪▪▪▪▪▪▪▪▪▪▪▪▪▪ ▪▪▪  ▪▪▪▪▪▪▪".into()), (FRAME, " │".into())],
        frame("╰─────────────────────────────────╯"),
    ]);
    art
}

fn laptop(os: &Os) -> Vec<Vec<Span>> {
    let mut art = vec![frame("  ╭─────────────────────────────╮  ")];
    art.extend(framed(os, "  │ ", " │  "));
    art.extend([
        frame("  ╰─────────────────────────────╯  "),
        vec![(FRAME, " ╱ ".into()), (DIM, "▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪▪".into()), (FRAME, " ╲ ".into())],
        frame("╱             ╭─────╮             ╲"),
        frame("╰─────────────┴─────┴─────────────╯"),
    ]);
    art
}

fn server(os: &Os) -> Vec<Vec<Span>> {
    let bay = |led: u8| {
        vec![
            (FRAME, "│ ".to_string()),
            (led, "●".into()),
            (DIM, " ▤▤▤▤▤▤ ▤▤▤▤▤▤ ▤▤▤▤▤▤ ▤▤▤".into()),
            (TEXT, "   ▪▪".into()),
            (FRAME, " │".into()),
        ]
    };
    let rule = || frame("├─────────────────────────────────┤");
    let mut art = vec![frame("╭─────────────────────────────────╮"), bay(TEXT), rule()];
    art.extend(framed(os, "│   ", "   │"));
    art.extend([rule(), bay(TEXT), rule(), bay(DIM), frame("╰─┬─┬─────────────────────────┬─┬─╯")]);
    art
}

/// At most seven characters, so it fits the screen.
fn short_name(os: &Os) -> String {
    let id = os.id.to_ascii_lowercase();
    let name = match id.as_str() {
        "windows" => return if os.version.starts_with("11") { "WIN 11" } else { "WINDOWS" }.into(),
        "almalinux" => "alma",
        "opensuse-tumbleweed" | "opensuse-leap" | "opensuse" | "sles" => "suse",
        "raspbian" => "pi os",
        "linuxmint" => "mint",
        "endeavouros" => "endeavr",
        "archarm" => "arch",
        "elementary" => "element",
        "postmarketos" => "pmos",
        "" => "linux",
        other => other,
    };
    name.to_ascii_uppercase().chars().take(7).collect()
}

/// Render text in a 3x5 pixel font, two pixels per character cell.
fn big_text(text: &str) -> Vec<String> {
    let glyphs: Vec<[u8; 5]> = text.chars().map(glyph).collect();
    (0..3)
        .map(|row| {
            let cells: Vec<String> = glyphs
                .iter()
                .map(|g| {
                    let top = g[row * 2];
                    let bottom = g.get(row * 2 + 1).copied().unwrap_or(0);
                    (0..3)
                        .map(|x| {
                            let bit = 4 >> x;
                            match (top & bit != 0, bottom & bit != 0) {
                                (true, true) => '█',
                                (true, false) => '▀',
                                (false, true) => '▄',
                                _ => ' ',
                            }
                        })
                        .collect()
                })
                .collect();
            cells.join(" ")
        })
        .collect()
}

fn glyph(c: char) -> [u8; 5] {
    match c {
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [6, 1, 2, 4, 7],
        '3' => [6, 1, 2, 1, 6],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 6, 1, 6],
        '6' => [3, 4, 7, 5, 7],
        '7' => [7, 1, 2, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 6],
        '-' | '_' => [0, 0, 7, 0, 0],
        '.' => [0, 0, 0, 0, 2],
        _ => [0; 5],
    }
}

/// Accent color for an OS, as an ANSI index so it follows the terminal's theme.
pub fn accent(os: &Os) -> u8 {
    match os.id.as_str() {
        "fedora" | "alpine" | "gentoo" | "slackware" => 12,
        "rocky" | "manjaro" | "opensuse-leap" | "opensuse-tumbleweed" | "linuxmint" | "void" => 10,
        "almalinux" | "centos" => 11,
        "debian" | "rhel" | "raspbian" => 9,
        "ubuntu" => 208,
        "nixos" | "windows" => 12,
        "macos" => 13,
        _ => 14,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_art_is_rectangular() {
        for id in ["fedora", "manjaro", "windows", "a-very-long-distro-name", "", "ünïcode"] {
            let os = Os { id: id.into(), version: "11 with a very long version string".into(), pretty: String::new() };
            for art in [crt(&os), laptop(&os), server(&os)] {
                for line in art {
                    let w: usize = line.iter().map(|(_, s)| s.chars().count()).sum();
                    assert_eq!(w, 35, "{id}: {line:?}");
                }
            }
        }
    }

    #[test]
    fn neofetch_markers() {
        let p = parse("a${c2}b\nc${c9}d");
        assert_eq!(p[0], [(1, "a".to_string()), (2, "b".to_string())]);
        let text: String = p[1].iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(text, "c${c9}d");
    }
}
