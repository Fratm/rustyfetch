//! Turning the gathered fields into text or JSON.

use crate::config::Config;
use crate::fields::Field;
use crate::logo;
use crate::platform::Os;

const RESET: &str = "\x1b[0m";

/// A line being built, tracking its visible width and clipping at a limit.
struct Line {
    text: String,
    width: usize,
    limit: usize,
    color: bool,
    ansi: bool,
}

impl Line {
    fn push(&mut self, style: &str, s: &str) {
        // Hostnames and firmware strings are not ours; never pass control codes on.
        let clean = s.chars().filter(|c| !c.is_control());
        let visible: String = clean.take(self.limit - self.width).collect();
        if visible.is_empty() {
            return;
        }
        self.width += visible.chars().count();
        if self.color && self.ansi && !style.is_empty() {
            self.text += &format!("\x1b[{}m{visible}{RESET}", bbs_style(style));
        } else if self.color && !style.is_empty() {
            self.text += &format!("\x1b[{style}m{visible}{RESET}");
        } else {
            self.text += &visible;
        }
    }

    fn pad_to(&mut self, col: usize) {
        if col > self.width {
            self.push("", &" ".repeat(col - self.width));
        }
    }
}

fn fg(color: u8) -> String {
    match color {
        0..=7 => format!("{}", 30 + color),
        8..=15 => format!("{}", 82 + color),
        _ => format!("38;5;{color}"),
    }
}

/// Rewrite a style for terminals that only know the original 16 colors, where
/// bright means bold: "1;94" becomes "0;1;34".
fn bbs_style(style: &str) -> String {
    let codes: Vec<u8> = style.split(';').filter_map(|c| c.parse().ok()).collect();
    let (mut bold, mut color) = (false, 7);
    let mut i = 0;
    while i < codes.len() {
        match codes[i] {
            1 => bold = true,
            c @ 30..=37 => color = c - 30,
            c @ 90..=97 => color = c - 82,
            38 => {
                color = nearest_16(codes.get(i + 2).copied().unwrap_or(7));
                i += 2;
            }
            _ => {}
        }
        i += 1;
    }
    let bold = if bold || color >= 8 { "1;" } else { "" };
    format!("0;{bold}{}", 30 + color % 8)
}

/// Closest of the 16 VGA colors to an entry in the 256-color palette.
fn nearest_16(color: u8) -> u8 {
    let level = |n: u8| if n == 0 { 0 } else { 55 + 40 * n as i32 };
    let rgb = match color {
        0..=15 => return color,
        16..=231 => {
            let c = color - 16;
            [level(c / 36), level(c / 6 % 6), level(c % 6)]
        }
        _ => [8 + 10 * (color as i32 - 232); 3],
    };
    let vga = |i: u8| {
        let high = if i >= 8 { 85 } else { 0 };
        let channel = |bit: u8| if i & bit != 0 { 170 + high } else { high };
        // Dark yellow was shown as brown.
        [channel(1), if i == 3 { 85 } else { channel(2) }, channel(4)]
    };
    (0..16)
        .min_by_key(|&i| vga(i).iter().zip(rgb).map(|(a, b)| (a - b).pow(2)).sum::<i32>())
        .unwrap_or(7)
}

/// Break text at spaces to fit `width` columns (`first` for the opening line),
/// indenting the lines after it.
fn wrap(text: &str, first: usize, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let (mut line, mut room) = (String::new(), first);
    for word in text.split_whitespace() {
        if line.is_empty() {
            line = word.to_string();
        } else if line.chars().count() + 1 + word.chars().count() <= room {
            line = format!("{line} {word}");
        } else {
            lines.push(std::mem::replace(&mut line, format!("  {word}")));
            room = width;
        }
    }
    lines.push(line);
    lines
}

pub fn text(cfg: &Config, os: &Os, info: &[Field], color: bool, width: Option<usize>) -> String {
    let accent = cfg.accent.unwrap_or_else(|| logo::accent(os));
    let bold = format!("1;{}", fg(accent));
    let palette = [accent, 7, 8, 9, 10, 11];

    // Drop the logo rather than squeeze the text into a sliver of a column.
    let limit = width.unwrap_or(usize::MAX);
    let art = logo::load(cfg, os).filter(|l| limit >= l.width + cfg.gap + 30);
    let (art_lines, column) = match &art {
        Some(l) => (l.lines.as_slice(), l.width + cfg.gap),
        None => (&[][..], 0),
    };

    // Information column: each entry is a list of (style, text) spans.
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    for f in info {
        if f.key == "title" {
            let title = &f.values[0];
            let (user, host) = title.split_once('@').unwrap_or((title, ""));
            rows.push(vec![
                (bold.clone(), user.into()),
                (String::new(), "@".into()),
                (bold.clone(), host.into()),
            ]);
            rows.push(vec![(String::new(), "-".repeat(title.chars().count()))]);
            continue;
        }
        for (i, v) in f.values.iter().enumerate() {
            let label = if f.values.len() > 1 {
                format!("{} {}", f.label, i + 1)
            } else {
                f.label.to_string()
            };
            // A window can be widened, but a BBS screen cannot: wrap there.
            let mut lines = if cfg.ansi {
                let room = limit - column;
                let used = label.chars().count() + cfg.separator.chars().count();
                wrap(v, room.saturating_sub(used), room)
            } else {
                vec![v.clone()]
            }
            .into_iter();
            rows.push(vec![
                (bold.clone(), label),
                (String::new(), cfg.separator.clone()),
                (String::new(), lines.next().unwrap_or_default()),
            ]);
            rows.extend(lines.map(|l| vec![(String::new(), l)]));
        }
    }
    if cfg.color_blocks && color {
        rows.push(Vec::new());
        // Bright backgrounds are not in the original standard (they blink), so
        // BBS output draws solid blocks in the foreground color instead.
        let (bases, block) = if cfg.ansi { ([30, 90], "███") } else { ([40, 100], "   ") };
        for base in bases {
            rows.push((0..8).map(|i| (format!("{}", base + i), block.into())).collect());
        }
    }

    let newline = if cfg.ansi { "\r\n" } else { "\n" };
    let margin = width.is_some() && !cfg.ansi;
    let mut out = String::new();
    if margin {
        out.push('\n');
    }
    for i in 0..art_lines.len().max(rows.len()) {
        let mut line = Line { text: String::new(), width: 0, limit, color, ansi: cfg.ansi };
        for (slot, s) in art_lines.get(i).into_iter().flatten() {
            line.push(&fg(palette[*slot as usize - 1]), s);
        }
        if let Some(row) = rows.get(i).filter(|r| !r.is_empty()) {
            line.pad_to(column);
            for (style, s) in row {
                line.push(style, s);
            }
        }
        out += if color { &line.text } else { line.text.trim_end() };
        out.push_str(newline);
    }
    if margin {
        out.push('\n');
    }
    out
}

pub fn json(info: &[Field]) -> String {
    let body: Vec<String> = info
        .iter()
        .map(|f| {
            let key = quote(f.key);
            if f.is_list() {
                let items: Vec<String> = f.values.iter().map(|v| quote(v)).collect();
                format!("  {key}: [{}]", items.join(", "))
            } else {
                format!("  {key}: {}", quote(&f.values[0]))
            }
        })
        .collect();
    format!("{{\n{}\n}}\n", body.join(",\n"))
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            c if c.is_control() => out += &format!("\\u{:04x}", c as u32),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_escapes() {
        assert_eq!(quote("C:\\ \"x\"\n"), r#""C:\\ \"x\"\u000a""#);
    }

    #[test]
    fn bbs_colors() {
        assert_eq!(bbs_style("1;94"), "0;1;34");
        assert_eq!(bbs_style("37"), "0;37");
        assert_eq!(bbs_style("90"), "0;1;30");
        assert_eq!(bbs_style("38;5;196"), "0;31"); // pure red: dark red is closer
        assert_eq!(bbs_style("1;38;5;231"), "0;1;37");
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap("one two three four", 8, 12), ["one two", "  three four"]);
        assert_eq!(wrap("short", 10, 10), ["short"]);
        assert_eq!(wrap("unbreakableword", 4, 6), ["unbreakableword"]);
    }

    #[test]
    fn clips_and_strips_escapes() {
        let mut l = Line { text: String::new(), width: 0, limit: 5, color: false, ansi: false };
        l.push("", "ab\x1b[c");
        l.push("", "defgh");
        assert_eq!(l.text, "ab[cd");
        assert_eq!(l.width, 5);
    }
}
