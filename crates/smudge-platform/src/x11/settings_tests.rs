use proptest::prelude::*;

use super::*;

fn settings(is_little: bool) -> Vec<u8> {
    let half = |value: u16| match is_little {
        true => value.to_le_bytes(),
        false => value.to_be_bytes(),
    };
    let word = |value: u32| match is_little {
        true => value.to_le_bytes(),
        false => value.to_be_bytes(),
    };
    let head = |kind: u8, name: &[u8]| {
        let mut head = vec![kind, 0];
        head.extend(half(name.len() as u16));
        head.extend(name);
        head.resize(head.len().next_multiple_of(4), 0);
        head.extend(word(7));
        head
    };
    let mut all = vec![u8::from(!is_little), 0, 0, 0];
    all.extend(word(1));
    all.extend(word(3));
    all.extend(head(1, b"Net/ThemeName"));
    all.extend(word(5));
    all.extend(b"Plain\0\0\0");
    all.extend(head(2, b"Some/Color"));
    all.extend([0; 8]);
    all.extend(head(0, b"Xft/DPI"));
    all.extend(word(196_608));
    all
}

#[test]
fn a_number_is_found_behind_the_other_settings() {
    for is_little in [true, false] {
        let settings = settings(is_little);
        assert_eq!(number(&settings, b"Xft/DPI"), Some(196_608));
        assert_eq!(number(&settings, b"Net/ThemeName"), None);
        for end in 0..settings.len() {
            assert_eq!(number(&settings[..end], b"Xft/DPI"), None);
        }
    }
}

proptest! {
    #[test]
    fn no_settings_break_the_reader(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        number(&bytes, b"Xft/DPI");
    }

    #[test]
    fn no_changed_byte_breaks_the_reader(at in 0_usize..80, value in any::<u8>()) {
        let mut settings = settings(true);
        let at = at % settings.len();
        settings[at] = value;
        number(&settings, b"Xft/DPI");
    }
}
