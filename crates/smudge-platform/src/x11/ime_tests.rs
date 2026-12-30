use proptest::prelude::*;

use super::*;

fn preedit(composed: &Composed) -> (String, Option<(usize, usize)>) {
    match composed.input() {
        InputEvent::ImePreedit { text, cursor } => (text, cursor),
        other => panic!("{other:?} is no composed text"),
    }
}

#[test]
fn the_variable_names_the_input_method() {
    let cases = [
        ("@im=fcitx", Some("fcitx")),
        ("@im=ibus@other=1", Some("ibus")),
        ("@other=1@im=ibus", Some("ibus")),
        ("@im=none", None),
        ("@im=local", None),
        ("@im=", None),
        ("fcitx", None),
        ("", None),
    ];
    for (value, wanted) in cases {
        assert_eq!(named(value), wanted, "{value}");
    }
}

#[test]
fn composed_text_changes_by_characters() {
    let mut composed = Composed::default();
    composed.replace(0, 0, "かな", &[], 1);
    assert_eq!(preedit(&composed), ("かな".into(), Some((3, 3))));
    composed.replace(1, 1, "んa", &[], 3);
    assert_eq!(preedit(&composed), ("かんa".into(), Some((7, 7))));
    assert_eq!(composed.move_caret(0, Step::Backward), 2);
    assert_eq!(preedit(&composed), ("かんa".into(), Some((6, 6))));
    composed.replace(0, 3, "", &[], 0);
    assert_eq!(preedit(&composed), (String::new(), None));
}

#[test]
fn the_cursor_is_around_the_first_part_that_stands_out() {
    let mut composed = Composed::default();
    composed.replace(0, 0, "かなab", &[false, true, true], 0);
    assert_eq!(preedit(&composed), ("かなab".into(), Some((3, 7))));
    composed.replace(0, 1, "", &[true], 1);
    assert_eq!(preedit(&composed), ("なab".into(), Some((0, 4))));
    composed.hides_caret = true;
    assert_eq!(preedit(&composed), ("なab".into(), Some((0, 4))));
    composed.replace(0, 2, "", &[], 0);
    assert_eq!(preedit(&composed), ("b".into(), None));
}

#[test]
fn a_change_outside_of_the_composed_text_stays_inside() {
    let mut composed = Composed::default();
    composed.replace(i32::MAX, i32::MAX, "ab", &[], i32::MAX);
    composed.replace(-5, i32::MIN, "c", &[], -1);
    assert_eq!(preedit(&composed), ("cab".into(), Some((0, 0))));
    composed.replace(1, i32::MAX, &"é".repeat(COMPOSED * 2), &[], i32::MAX);
    assert_eq!(composed.text.len(), COMPOSED);
    assert_eq!(composed.move_caret(i32::MAX, Step::Forward), 4096);
}

#[test]
fn text_in_each_set_of_characters_is_read() {
    let cases: [(&[u8], &str); 6] = [
        (b"plain \xe9", "plain é"),
        ("\x1b%Gかé\x1b%@".as_bytes(), "かé"),
        (b"\x1b$(B$+$J", "かな"),
        (b"\x1b$(A\x56\x50", "中"),
        (b"\x1b$(C\x47\x51", "한"),
        (b"\x1b$(B$+\x1b(Bab", "かab"),
    ];
    for (bytes, wanted) in cases {
        assert_eq!(decode(bytes).as_deref(), Some(wanted));
    }
}

#[test]
fn text_that_breaks_the_encoding_is_dropped() {
    for bytes in [&b"\x1b$(A\xd6\xd0"[..], b"\x1b$(C\x80", b"\x1b%G\xff"] {
        assert_eq!(decode(bytes), None);
    }
}

proptest! {
    #[test]
    fn text_in_no_encoding_does_no_harm(bytes in proptest::collection::vec(
        prop_oneof![Just(0x1b), Just(b'$'), Just(b'('), Just(b'%'), 0x40..0x48_u8, any::<u8>()],
        0..200,
    )) {
        let _ = decode(&bytes);
    }
}
