use proptest::prelude::*;

use super::*;

fn start() -> Activation {
    let mut start = Activation::new(["notes.txt".into(), OsString::new(), "ä b".into()]);
    start.cwd = Some("/home/ada".into());
    start.token = Some("token-1".into());
    start
}

#[test]
fn a_message_brings_what_the_start_was_given() {
    for start in [start(), Activation::new([])] {
        let bytes = encode(&start).expect("it is short");
        let length = u32::from_be_bytes(bytes[..4].try_into().expect("four bytes"));
        assert_eq!(length as usize, bytes.len() - 4);
        assert_eq!(decode(&bytes[4..]), Some(start));
    }
}

#[cfg(unix)]
#[test]
fn names_that_are_no_text_arrive_as_they_are() {
    let odd = from_bytes(&[0xff, b'/', 0xfe]).expect("any bytes are a name");
    let bytes = encode(&Activation::new([odd.clone()])).expect("it is short");
    assert_eq!(decode(&bytes[4..]).map(|start| start.args), Some(vec![odd]));
}

#[test]
fn a_message_with_a_part_missing_or_left_over_is_refused() {
    let bytes = encode(&start()).expect("it is short");
    for end in 4..bytes.len() {
        assert_eq!(decode(&bytes[4..end]), None, "{end} bytes");
    }
    let longer = [&bytes[4..], &[0]].concat();
    assert_eq!(decode(&longer), None);
}

#[test]
fn a_message_of_another_version_is_refused() {
    let mut bytes = encode(&start()).expect("it is short");
    bytes[4] = VERSION + 1;
    assert_eq!(decode(&bytes[4..]), None);
}

#[test]
fn a_token_that_no_compositor_gives_is_refused() {
    let mut long = Activation::new([]);
    long.token = Some("x".repeat(MAX_TOKEN + 1));
    let bytes = encode(&long).expect("it is short enough for a message");
    assert_eq!(decode(&bytes[4..]), None);
}

#[test]
fn arguments_over_the_limit_are_not_sent() {
    let long = Activation::new(["x".repeat(MAX_LENGTH).into()]);
    let error = encode(&long).expect_err("it is too long");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

proptest! {
    #[test]
    fn any_bytes_are_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..256)) {
        if let Some(start) = decode(&bytes) {
            let again = encode(&start).expect("it is short");
            prop_assert_eq!(&again[4..], &bytes[..]);
        }
    }

    #[test]
    fn a_changed_message_is_read_or_refused(at in 0_usize..64, byte in any::<u8>()) {
        let mut bytes = encode(&start()).expect("it is short").split_off(4);
        let at = at % bytes.len();
        bytes[at] = byte;
        decode(&bytes);
    }
}
