//! The table of the keys behind keysyms.

use smudge_core::input::Key;

/// Returns the key that `keysym` stands for, as an ordinary window reports it,
/// or `None` when there is neither a keysym nor text. `text` is the character
/// of the key, which counts only where the keysym names none by itself.
pub(crate) fn key(keysym: u32, text: Option<&str>) -> Option<Key> {
    Some(match keysym {
        0x0020 => Key::Space,
        0xfe20 | 0xff09 | 0xff89 => Key::Tab,
        0xff08 => Key::Backspace,
        0xfd1e | 0xfe34 | 0xff0d | 0xff8d => Key::Enter,
        0xff1b => Key::Escape,
        0xff50 | 0xff95 => Key::Home,
        0xff51 | 0xff96 => Key::ArrowLeft,
        0xff52 | 0xff97 => Key::ArrowUp,
        0xff53 | 0xff98 => Key::ArrowRight,
        0xff54 | 0xff99 => Key::ArrowDown,
        0xff55 | 0xff9a => Key::PageUp,
        0xff56 | 0xff9b => Key::PageDown,
        0xff57 | 0xff9c => Key::End,
        0xff67 => Key::ContextMenu,
        0xff91..=0xff94 => Key::Function((keysym - 0xff90) as u8),
        0xffbe..=0xffd5 => Key::Function((keysym - 0xffbd) as u8),
        0xff9f | 0xffff => Key::Delete,
        0xfe50..=0xfe93 => Key::Other,
        _ => {
            let character = match keysym {
                0x0021..=0x007e | 0x00a0..=0x00ff => char::from_u32(keysym),
                0xff80 => Some(' '),
                0xffaa..=0xffb9 | 0xffbd => char::from_u32(keysym & 0x7f),
                0x0100_0100..=0x0110_ffff => char::from_u32(keysym - 0x0100_0000),
                _ => None,
            };
            let typed = text.filter(|text| !text.is_empty() && !text.contains(char::is_control));
            match (character, typed) {
                (Some(character), _) => Key::Character(character.to_string()),
                (None, Some(text)) => Key::Character(text.to_owned()),
                (None, None) if keysym == 0 => return None,
                (None, None) => Key::Other,
            }
        }
    })
}
