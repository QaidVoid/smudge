//! Colors as text.

use smudge::prelude::Color;

/// Reads `#rrggbb` or `#rrggbbaa`, with or without the `#`.
///
/// ```
/// use smudge::prelude::Color;
///
/// assert_eq!(dialog::color::read("#336699"), Some(Color::rgb(0x33, 0x66, 0x99)));
/// assert_eq!(dialog::color::read("blue"), None);
/// ```
pub fn read(text: &str) -> Option<Color> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
    let alpha = part(6).unwrap_or(255);
    Some(Color::rgba(part(0)?, part(2)?, part(4)?, alpha))
}

/// Writes `color` as `#rrggbb`, or as `#rrggbbaa` if it lets something through.
pub fn write(color: Color) -> String {
    let Color { r, g, b, a } = color;
    match a {
        255 => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
    }
}
