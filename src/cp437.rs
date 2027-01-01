//! Encoding text as code page 437, the character set of DOS and the BBS world.

/// Characters for bytes 0x80 to 0xFF.
const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»\
░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀\
αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

/// One byte per character, so the column layout survives.
/// ASCII, including escape codes and line endings, passes through untouched.
pub fn encode(text: &str) -> Vec<u8> {
    text.chars().map(byte).collect()
}

fn byte(c: char) -> u8 {
    if c.is_ascii() {
        return c as u8;
    }
    if let Some(i) = HIGH.chars().position(|h| h == c) {
        return 0x80 + i as u8;
    }
    // Close relatives of characters the code page lacks.
    match c {
        '╭' => byte('┌'),
        '╮' => byte('┐'),
        '╰' => byte('└'),
        '╯' => byte('┘'),
        '▪' | '●' => byte('■'),
        '◦' => byte('∙'),
        '▤' => byte('▒'),
        '╱' => b'/',
        '╲' => b'\\',
        '‘' | '’' => b'\'',
        '“' | '”' => b'"',
        '–' | '—' => b'-',
        _ => b'?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        assert_eq!(HIGH.chars().count(), 128);
        assert_eq!(encode("Ç█▄▀─│≡■╭"), [0x80, 0xdb, 0xdc, 0xdf, 0xc4, 0xb3, 0xf0, 0xfe, 0xda]);
        assert_eq!(encode("\x1b[0m\r\n日"), b"\x1b[0m\r\n?");
    }
}
