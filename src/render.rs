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
        if self.color && !style.is_empty() {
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

pub fn text(cfg: &Config, os: &Os, info: &[Field], color: bool, width: Option<usize>) -> String {
    let accent = cfg.accent.unwrap_or_else(|| logo::accent(os));
    let bold = format!("1;{}", fg(accent));
    let palette = [accent, 7, 8, 9, 10, 11];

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
            rows.push(vec![
                (bold.clone(), label),
                (String::new(), cfg.separator.clone()),
                (String::new(), v.clone()),
            ]);
        }
    }
    if cfg.color_blocks && color {
        rows.push(Vec::new());
        for base in [40, 100] {
            rows.push((0..8).map(|i| (format!("{}", base + i), "   ".into())).collect());
        }
    }

    // Drop the logo rather than squeeze the text into a sliver of a column.
    let limit = width.unwrap_or(usize::MAX);
    let art = logo::load(cfg, os).filter(|l| limit >= l.width + cfg.gap + 30);
    let (art_lines, column) = match &art {
        Some(l) => (l.lines.as_slice(), l.width + cfg.gap),
        None => (&[][..], 0),
    };

    let mut out = String::new();
    if width.is_some() {
        out.push('\n');
    }
    for i in 0..art_lines.len().max(rows.len()) {
        let mut line = Line { text: String::new(), width: 0, limit, color };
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
        out.push('\n');
    }
    if width.is_some() {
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
    fn clips_and_strips_escapes() {
        let mut l = Line { text: String::new(), width: 0, limit: 5, color: false };
        l.push("", "ab\x1b[c");
        l.push("", "defgh");
        assert_eq!(l.text, "ab[cd");
        assert_eq!(l.width, 5);
    }
}
