//! Tests for the keys behind keysyms.

use smudge_core::input::Key;

use super::key_from_keysym;

fn character(text: &str) -> Option<Key> {
    Some(Key::Character(text.to_owned()))
}

#[test]
fn named_keys_and_their_keypad_twins_are_the_same_key() {
    for (keysyms, key) in [
        (&[0xff0d, 0xff8d, 0xfe34, 0xfd1e][..], Key::Enter),
        (&[0xff09, 0xff89, 0xfe20], Key::Tab),
        (&[0xff51, 0xff96], Key::ArrowLeft),
        (&[0xff56, 0xff9b], Key::PageDown),
        (&[0xffff, 0xff9f], Key::Delete),
        (&[0x20], Key::Space),
        (&[0xffbe, 0xff91], Key::Function(1)),
        (&[0xffd5], Key::Function(24)),
        (&[0xff67], Key::ContextMenu),
    ] {
        for &keysym in keysyms {
            assert_eq!(key_from_keysym(keysym, None), Some(key.clone()));
        }
    }
}

#[test]
fn a_character_comes_from_its_keysym_whatever_control_makes_of_the_text() {
    assert_eq!(key_from_keysym(0x63, Some("\u{3}")), character("c"));
    assert_eq!(key_from_keysym(0xe9, None), character("é"));
    assert_eq!(key_from_keysym(0x0100_0416, None), character("Ж"));
    assert_eq!(key_from_keysym(0xffb7, None), character("7"));
    assert_eq!(key_from_keysym(0xffab, None), character("+"));
    assert_eq!(key_from_keysym(0xff80, Some(" ")), character(" "));
}

#[test]
fn text_names_the_key_only_when_the_keysym_does_not() {
    assert_eq!(key_from_keysym(0x06d6, Some("ж")), character("ж"));
    assert_eq!(key_from_keysym(0xff0d, Some("\r")), Some(Key::Enter));
    assert_eq!(key_from_keysym(0, Some("ß")), character("ß"));
}

#[test]
fn keys_that_type_nothing_have_no_name_and_no_keysym_is_no_key() {
    assert_eq!(key_from_keysym(0xffe1, None), Some(Key::Other));
    assert_eq!(key_from_keysym(0xfe51, Some("´")), Some(Key::Other));
    assert_eq!(key_from_keysym(0xff63, Some("\u{7f}")), Some(Key::Other));
    assert_eq!(key_from_keysym(0, None), None);
    assert_eq!(key_from_keysym(0, Some("")), None);
}
