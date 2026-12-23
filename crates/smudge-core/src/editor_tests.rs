use super::*;

#[test]
fn a_text_takes_offsets_between_its_characters_alone() {
    let text = "aé日😀";
    for byte in 0..=text.len() {
        let made = EditorText::new(text.into(), byte, 0);
        assert_eq!(made.is_ok(), text.is_char_boundary(byte), "{byte}");
        assert_eq!(made.map(|text| (text.anchor(), text.cursor())).ok(), {
            text.is_char_boundary(byte).then_some((0, byte))
        });
    }
    let inside = EditorText::new(text.into(), 0, 2);
    assert_eq!(inside, Err(EditorTextError::NotCharBoundary));
    let past = EditorText::new(text.into(), 0, text.len() + 1);
    assert_eq!(past, Err(EditorTextError::OutOfBounds));
}

#[test]
fn a_text_keeps_its_offsets_when_it_is_placed() {
    let text = EditorText::new("aé".into(), 3, 1).unwrap().with_start(10);
    assert_eq!(text.text(), "aé");
    assert_eq!((text.start(), text.cursor(), text.anchor()), (10, 3, 1));
}

#[test]
fn a_span_holds_only_positions_inside_the_text() {
    assert!(EditorSpan::new(3, (0, 3), Some(1..3)).is_ok());
    for (selection, composing) in [
        ((4, 0), None),
        ((0, 4), None),
        ((0, 0), Some(1..4)),
        ((0, 0), Some(Range { start: 2, end: 1 })),
    ] {
        let span = EditorSpan::new(3, selection, composing);
        assert_eq!(span, Err(EditorTextError::OutOfBounds));
    }
    let empty = EditorSpan::new(3, (0, 0), Some(2..2)).unwrap();
    assert_eq!(empty.composing(), None);
}
