use proptest::prelude::*;
use xim_parser::{InputStyle, InputStyleList, write_to_vec};

use super::*;

#[test]
fn messages_in_one_property_come_one_by_one() {
    let one = agree((1, 2));
    let mut bytes = [&one[..], &one].concat();
    assert_eq!(messages(&bytes).collect::<Vec<_>>(), [&one[..], &one]);
    bytes.pop();
    assert_eq!(messages(&bytes).count(), 1);
    assert_eq!(messages(&[0; 20]).count(), 0);
}

#[test]
fn the_app_draws_the_composed_text_where_the_input_method_lets_it() {
    let answer = |styles: Vec<InputStyle>| best_style(&write_to_vec(InputStyleList { styles }));
    let callbacks = InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING;
    let nothing = InputStyle::PREEDIT_NOTHING | InputStyle::STATUS_NOTHING;
    let none = InputStyle::PREEDIT_NONE | InputStyle::STATUS_NONE;
    let position = InputStyle::PREEDIT_POSITION | InputStyle::STATUS_AREA;
    assert_eq!(answer(vec![position, nothing, callbacks]), callbacks.bits());
    assert_eq!(answer(vec![none]), none.bits());
    assert_eq!(answer(vec![position]), nothing.bits());
    assert_eq!(best_style(&[1]), nothing.bits());
}

#[test]
fn a_name_that_the_app_does_not_know_is_skipped() {
    let list = |names: &[(u16, &str)]| {
        let write = |all: Writer, (number, name): &(u16, &str)| {
            let one = all.short(*number).short(0).short(name.len() as u16);
            one.bytes(name.as_bytes()).fill()
        };
        names.iter().fold(Writer(Vec::new()), write).0
    };
    let own = list(&[(4, "other"), (5, "queryInputStyle")]);
    let contexts = list(&[(1, "a name from later"), (2, "spotLocation")]);
    let message = Writer::new(31).short(7).short(own.len() as u16).bytes(&own);
    let message = message
        .short(contexts.len() as u16)
        .short(0)
        .bytes(&contexts);
    let names = Names {
        spot: Some(2),
        ..Names::default()
    };
    let opened = Said::Opened {
        method: 7,
        styles: Some(5),
        names,
    };
    assert_eq!(read(&message.end()), Some(opened));
}

proptest! {
    #[test]
    fn a_broken_message_does_no_harm(
        kind in prop_oneof![Just(20), Just(31), Just(45), Just(60), Just(63), Just(75), Just(76)],
        body in proptest::collection::vec(prop_oneof![0..12_u8, any::<u8>()], 0..100),
    ) {
        let _ = read(&[&[kind, 0, 0, 0], &body[..]].concat());
        for message in messages(&body) {
            let _ = read(message);
        }
    }
}
