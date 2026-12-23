//! Tests for what the keys of a keyboard mean.

use proptest::prelude::*;
use smudge_core::input::Key;

use super::{BrokenKeymap, Held, Keymap, LONGEST, plain};

/// A keymap with an English and a Russian layout.
const TEXT: &str = include_str!("../tests/support/keymap.xkb");

const E: u32 = 18;
const A: u32 = 30;
const SHIFT: u32 = 42;
const F12: u32 = 88;

#[test]
fn a_key_means_what_its_layout_and_its_modifiers_make_of_it() {
    let keymap = Keymap::parse(TEXT.as_bytes()).expect("it is whole");
    let (shift, caps, control, alt_gr) = (1, 1 << 1, 1 << 2, 1 << 7);
    for (code, held, key, text) in [
        (A, Held::default(), "a", "a"),
        (A, Held::new(shift, 0, 0, 0), "A", "A"),
        (A, Held::new(0, shift, 0, 0), "A", "A"),
        (A, Held::new(0, 0, caps, 0), "A", "A"),
        (E, Held::new(0, 0, caps, 0), "E", "E"),
        (A, Held::new(control, 0, 0, 0), "a", "a"),
        (E, Held::new(alt_gr, 0, 0, 0), "€", "€"),
        (A, Held::new(0, 0, 0, 1), "ф", "ф"),
        (A, Held::new(shift, 0, 0, 1), "Ф", "Ф"),
        (E, Held::new(0, 0, 0, 1), "e", "e"),
        (A, Held::new(0, 0, 0, 2), "a", "a"),
    ] {
        let (is, types) = plain(keymap.keysym(code, &held));
        assert_eq!(is, Key::Character(key.to_owned()));
        assert_eq!(types.as_deref(), Some(text));
    }
    let named = |code| plain(keymap.keysym(code, &Held::default()));
    assert_eq!(named(F12), (Key::Function(12), None));
    assert_eq!(named(SHIFT), (Key::Other, None));
    assert_eq!(named(u32::MAX), (Key::Other, None));
    assert!(keymap.repeats(A) && !keymap.repeats(SHIFT) && !keymap.repeats(u32::MAX));
}

#[test]
fn a_keymap_that_takes_too_much_work_is_refused() {
    let read = |count: usize| {
        let text = TEXT.replace("key <ESC>", &format!("{} key <ESC>", "a=1;".repeat(count)));
        assert!(text.len() < LONGEST as usize);
        Keymap::parse(text.as_bytes())
    };
    assert!(read(1_000).is_ok());
    assert!(matches!(read(200_000), Err(BrokenKeymap::Text(_))));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn no_text_breaks_the_reader(
        cuts in prop::collection::vec((any::<prop::sample::Index>(), 0..40_usize, ".{0,6}"), 1..4),
        code in any::<u32>(),
        held in any::<[u32; 4]>(),
    ) {
        let mut text = TEXT.as_bytes().to_vec();
        for (at, length, other) in cuts {
            let from = at.index(text.len().max(1)).min(text.len());
            let to = (from + length).min(text.len());
            text.splice(from..to, other.bytes());
        }
        if let Ok(keymap) = Keymap::parse(&text) {
            let [pressed, latched, locked, layout] = held;
            let held = Held::new(pressed, latched, locked, layout);
            plain(keymap.keysym(code % 256, &held));
            keymap.repeats(code);
        }
    }
}
