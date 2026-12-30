//! Exercises the messages of a bus: whatever arrives, and what this side sends itself.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[expect(dead_code, reason = "the target needs only a part of it")]
#[path = "../../crates/smudge-platform/src/bus/wire.rs"]
mod wire;

use wire::{Head, In, Message, Out, Parsed};

fuzz_target!(|bytes: &[u8]| {
    let Some((big, rest)) = bytes.split_first() else {
        return;
    };
    let mut kinds = In::new(rest, big & 1 == 1);
    if let Some(kind) = kinds.signature() {
        let _ = kinds.skip(kind);
    }
    if let Parsed::Message(message, length) = Message::parse(rest) {
        assert!(length <= rest.len());
        let mut body = message.body();
        let _ = body.skip(message.signature);
        send_again(&message);
        assert_eq!(Message::parse(&rest[..length - 1]), Parsed::Part);
    }
});

/// Sends what `message` says and reads that again.
fn send_again(message: &Message<'_>) {
    if message.kind == 0 {
        return;
    }
    let head = Head {
        kind: message.kind,
        serial: message.serial,
        path: message.path,
        interface: message.interface,
        member: message.member,
        error: "",
        answers: message.answers,
        to: message.to,
        signature: message.signature,
    };
    let (mut body, mut sent) = (Out::default(), Vec::new());
    body.array(1, |out| message.bytes.iter().for_each(|byte| out.u8(*byte)));
    head.write(&body.0, &mut sent);
    let Parsed::Message(again, length) = Message::parse(&sent) else {
        panic!("nobody reads what this side sends");
    };
    assert_eq!(length, sent.len());
    assert_eq!((again.kind, again.serial), (message.kind, message.serial));
    assert_eq!(
        (again.path, again.interface),
        (message.path, message.interface)
    );
    assert_eq!((again.member, again.to), (message.member, message.to));
    assert_eq!(
        (again.answers, again.signature),
        (message.answers, message.signature)
    );
    assert_eq!(again.bytes[4..], *message.bytes);
}
