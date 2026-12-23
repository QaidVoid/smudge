//! The keys behind the keysyms of a keyboard layout.

use smudge_core::input::Key;

use crate::keysym;

/// Returns the key an XKB `keysym` stands for, as a native window reports it,
/// or `None` when there is neither a keysym nor text.
///
/// `keysym` is what the layout and the held modifiers make of the pressed key.
/// `text` is the character of the key, if the host knows it. It counts only for
/// a keysym that names none by itself, as the letters of many layouts do. Pass
/// it while Control is held as well, or a shortcut on such a layout has no
/// letter. [`KeyEvent::text`](smudge_core::input::KeyEvent::text) is another
/// matter: it stays empty for a key that types nothing.
///
/// ```
/// use smudge_core::input::Key;
/// use smudge_platform::embed::key_from_keysym;
///
/// assert_eq!(key_from_keysym(0xff0d, None), Some(Key::Enter));
/// assert_eq!(key_from_keysym(0x61, None), Some(Key::Character("a".to_owned())));
/// ```
pub fn key_from_keysym(keysym: u32, text: Option<&str>) -> Option<Key> {
    keysym::key(keysym, text)
}

#[cfg(test)]
#[path = "keysym_tests.rs"]
mod tests;
