use proptest::prelude::*;

use super::{
    CALL, DEEPEST, Head, In, LONGEST, LONGEST_ARRAY, Message, Out, Parsed, RETURN, SIGNAL,
};
use crate::bus::tests::fake::{Field, message, put_str, put_u32};

/// Reads the only message of `bytes`.
fn read(bytes: &[u8]) -> Message<'_> {
    match Message::parse(bytes) {
        Parsed::Message(message, length) => {
            assert_eq!(length, bytes.len());
            message
        }
        other => panic!("{other:?}"),
    }
}

fn is_broken(bytes: &[u8]) -> bool {
    Message::parse(bytes) == Parsed::Broken
}

#[test]
fn a_message_is_written_as_the_protocol_lays_it_out() {
    let mut body = Out::default();
    body.str("a");
    body.u32(7);
    let head = Head {
        kind: CALL,
        serial: 3,
        path: "/x",
        member: "Do",
        signature: "su",
        ..Head::default()
    };
    let mut bytes = vec![];
    head.write(&body.0, &mut bytes);
    let expected: &[u8] = b"l\x01\0\x01\x0c\0\0\0\x03\0\0\0\x28\0\0\0\
        \x01\x01o\0\x02\0\0\0/x\0\0\0\0\0\0\
        \x03\x01s\0\x02\0\0\0Do\0\0\0\0\0\0\
        \x08\x01g\0\x02su\0\
        \x01\0\0\0a\0\0\0\x07\0\0\0";
    assert_eq!(bytes, expected);
}

#[test]
fn a_message_is_read_in_the_byte_order_it_names() {
    for big in [false, true] {
        let mut body = vec![];
        put_str(&mut body, "text", big);
        put_u32(&mut body, 5, big);
        let fields = [
            (8, Field::Signature("su")),
            (5, Field::Number(77)),
            (1, Field::Path("/a/b")),
            (7, Field::Str(":1.2")),
        ];
        let bytes = message(RETURN, 6, &fields, &body, big);
        let message = read(&bytes);
        assert_eq!((message.serial, message.answers), (6, 77));
        assert_eq!((message.path, message.sender), ("/a/b", ":1.2"));
        assert_eq!(message.signature, "su");
        let mut body = message.body();
        assert_eq!((body.str(), body.u32()), (Some("text"), Some(5)));
        assert!(body.is_done());
        assert_eq!((body.u32(), body.str(), body.u8()), (None, None, None));
    }
}

#[test]
fn a_field_that_nobody_knows_is_passed_over() {
    let nested = b"\x02\0\0\0\x01u\0\0\x05\0\0\0";
    for unknown in [
        Field::Other("y", 1, &[1]),
        Field::Other("q", 2, &[1, 0]),
        Field::Other("t", 8, &[1, 0, 0, 0, 0, 0, 0, 0]),
        Field::Other("(yv)", 8, b"\x07\x01s\0\x02\0\0\0hi\0"),
        Field::Other("au", 4, &[4, 0, 0, 0, 9, 0, 0, 0]),
        Field::Other("a{sv}", 4, &[0, 0, 0, 0]),
        Field::Other("(uv)", 8, nested),
        Field::Number(1),
    ] {
        let fields = [(20, unknown.clone()), (5, Field::Number(4))];
        let bytes = message(RETURN, 1, &fields, &[], false);
        assert_eq!(read(&bytes).answers, 4, "after {unknown:?}");
    }
}

#[test]
fn a_known_field_of_another_type_breaks_the_message() {
    for (code, field) in [
        (5, Field::Str("4")),
        (1, Field::Str("/a")),
        (3, Field::Number(3)),
        (8, Field::Str("s")),
    ] {
        assert!(is_broken(&message(SIGNAL, 1, &[(code, field)], &[], false)));
    }
}

#[test]
fn a_head_that_lies_breaks_the_message() {
    let good = message(SIGNAL, 1, &[(3, Field::Str("Told"))], b"body", false);
    let with = |at: usize, bytes: &[u8]| {
        let mut bad = good.clone();
        bad[at..at + bytes.len()].copy_from_slice(bytes);
        bad
    };
    assert!(!is_broken(&good));
    assert!(is_broken(&with(0, b"L")), "no byte order");
    assert!(is_broken(&with(3, &[2])), "another version");
    assert!(is_broken(&with(8, &[0; 4])), "no serial");
    let length = |length: usize| (length as u32).to_le_bytes();
    assert!(is_broken(&with(4, &length(LONGEST + 1))), "a long body");
    assert!(is_broken(&with(4, &length(LONGEST))), "a long message");
    assert!(
        is_broken(&with(12, &length(LONGEST_ARRAY + 1))),
        "a long head"
    );
    assert_eq!(
        Message::parse(&with(12, &length(LONGEST_ARRAY))),
        Parsed::Part
    );
    assert!(is_broken(&with(20, &length(200))), "a text beyond the head");
    assert!(is_broken(&with(24, &[0xff])), "a text of no characters");
    assert!(is_broken(&with(28, &[1])), "a text without an end");
}

#[test]
fn types_nest_only_so_deep() {
    let deep = |count: usize| {
        let mut bytes = b"\x01v\0".repeat(count);
        bytes.extend(b"\x01y\0\x09");
        In::new(&bytes, false).skip("v").is_some()
    };
    assert!(deep(usize::from(DEEPEST) - 2));
    assert!(!deep(usize::from(DEEPEST) - 1));
    assert!(!deep(100_000));
    let kinds = |count: usize| "(".repeat(count) + "y" + &")".repeat(count);
    let body = [1; 8];
    assert!(In::new(&body, false).skip(&kinds(60)).is_some());
    assert!(In::new(&body, false).skip(&kinds(120)).is_none());
}

#[test]
fn a_type_that_is_none_has_no_value() {
    let body = [0; 64];
    for kind in [
        "", "z", "(", ")", "a", "a{", "a(s", "(ss", "yy", "{sv}", "a)", "e",
    ] {
        assert!(In::new(&body, false).skip(kind).is_none(), "{kind:?}");
    }
}

#[test]
fn an_array_ends_before_the_body_does() {
    let mut body = vec![];
    put_u32(&mut body, 8, false);
    body.extend([0; 8]);
    assert_eq!(In::new(&body, false).array(4), Some(12));
    assert_eq!(In::new(&body[..11], false).array(4), None);
    let huge = u32::MAX.to_le_bytes();
    assert_eq!(In::new(&huge, false).array(8), None);
}

#[test]
fn a_text_ends_before_its_first_zero() {
    let mut out = Out::default();
    out.str("a\0b");
    assert_eq!(In::new(&out.0, false).str(), Some("a"));
}

proptest! {
    #[test]
    fn what_is_written_is_read_again(
        text in "\\PC*", number: u32, serial in 1u32.., answers: u32,
        member in "[A-Za-z]{0,12}",
    ) {
        let mut body = Out::default();
        body.str(&text);
        body.u32(number);
        let head = Head {
            kind: RETURN, serial, answers, member: &member, signature: "su",
            ..Head::default()
        };
        let mut bytes = vec![];
        head.write(&body.0, &mut bytes);
        let message = read(&bytes);
        prop_assert_eq!((message.serial, message.answers), (serial, answers));
        prop_assert_eq!((message.member, message.signature), (&*member, "su"));
        let mut body = message.body();
        prop_assert_eq!((body.str(), body.u32()), (Some(&*text), Some(number)));
        prop_assert!(body.is_done());
    }

    #[cfg(all(feature = "a11y", feature = "_window", target_os = "linux"))]
    #[test]
    fn a_list_is_read_to_its_end(items: Vec<(i32, f64, bool)>) {
        let mut out = Out::default();
        out.array(8, |out| {
            for (number, float, is) in &items {
                out.align(8);
                out.i32(*number);
                out.f64(*float);
                out.bool(*is);
            }
        });
        let mut body = In::new(&out.0, false);
        let end = body.array(8).expect("an array");
        let mut read = vec![];
        while body.is_before(end) {
            body.align(8);
            read.push((body.i32(), body.f64().map(f64::to_bits), body.u32()));
        }
        let items = items.iter().map(|(number, float, is)| {
            (Some(*number), Some(float.to_bits()), Some(u32::from(*is)))
        });
        prop_assert_eq!(read, items.collect::<Vec<_>>());
        prop_assert!(body.is_done());
    }

    #[test]
    fn a_part_of_a_message_waits_for_the_rest(cut: prop::sample::Index) {
        let fields = [(3, Field::Str("Told")), (8, Field::Signature("s"))];
        let bytes = message(SIGNAL, 1, &fields, b"\x01\0\0\0a\0", false);
        let part = &bytes[..cut.index(bytes.len())];
        prop_assert_eq!(Message::parse(part), Parsed::Part);
    }

    #[test]
    fn no_bytes_do_harm(mut bytes: Vec<u8>, kind in "[a-z(){}]{0,20}", honest: bool) {
        if honest && bytes.len() >= 16 {
            bytes[..4].copy_from_slice(b"l\x04\0\x01");
            for at in [6, 7, 14, 15] {
                bytes[at] = 0;
            }
        }
        if let Parsed::Message(message, length) = Message::parse(&bytes) {
            prop_assert!(length <= bytes.len());
            let _ = message.body().skip(message.signature);
        }
        let _ = In::new(&bytes, false).skip(&kind);
    }
}
