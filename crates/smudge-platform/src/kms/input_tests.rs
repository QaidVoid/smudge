//! Tests for the words of devices as input of an app.

use smudge_core::input::{Key, PointerKind};

use super::super::tests::keys;
use super::*;

const PAD: Axis = Axis {
    least: 0,
    most: 1000,
    per_millimetre: Some(10.0),
};

/// Hands the words of one device to an app of 200 by 100 pixels.
struct Hearing {
    inputs: Inputs,
    device: Device,
    now: Duration,
}

impl Hearing {
    fn new(about: About) -> Hearing {
        let mut inputs = Inputs::new(keys());
        inputs.resize(Size::new(200.0, 100.0));
        Hearing {
            inputs,
            device: Device::new(about),
            now: Duration::from_secs(1),
        }
    }

    /// Reports `words`, some milliseconds after the last ones.
    fn hear(&mut self, after: u64, words: &[(u16, u16, i32)]) -> Vec<InputEvent> {
        self.now += Duration::from_millis(after);
        let mut heard = Vec::new();
        for &(kind, code, value) in words.iter().chain(&[(SYN, SYN_REPORT, 0)]) {
            let time = self.now;
            let raw = Raw {
                kind,
                code,
                value,
                time,
            };
            self.inputs.take(&mut self.device, raw, &mut heard);
        }
        heard
    }
}

fn pad() -> About {
    About {
        fingers: true,
        buttons: true,
        touch: true,
        places: Some([PAD; 2]),
        ..About::default()
    }
}

fn screen() -> About {
    About {
        direct: true,
        touch: true,
        places: Some([PAD; 2]),
        ..About::default()
    }
}

fn down(slot: i32, x: i32, y: i32) -> [(u16, u16, i32); 4] {
    [
        (ABS, ABS_MT_SLOT, slot),
        (ABS, ABS_MT_TRACKING_ID, slot + 7),
        (ABS, ABS_MT_POSITION_X, x),
        (ABS, ABS_MT_POSITION_Y, y),
    ]
}

fn up(slot: i32) -> [(u16, u16, i32); 2] {
    [(ABS, ABS_MT_SLOT, slot), (ABS, ABS_MT_TRACKING_ID, -1)]
}

fn buttons(heard: &[InputEvent]) -> Vec<(PointerButton, bool)> {
    let each = heard.iter().filter_map(|input| match input {
        InputEvent::PointerDown { button, .. } => Some((*button, true)),
        InputEvent::PointerUp { button, .. } => Some((*button, false)),
        _ => None,
    });
    each.collect()
}

#[test]
fn a_fast_mouse_goes_further_than_a_slow_one_and_stays_on_the_screen() {
    let mut slow = Hearing::new(About::default());
    let mut fast = Hearing::new(About::default());
    for _ in 0..10 {
        slow.hear(50, &[(REL, REL_X, 3)]);
        fast.hear(5, &[(REL, REL_X, 3)]);
    }
    assert_eq!(slow.inputs.position.x, 130.0);
    assert!(fast.inputs.position.x > 130.0);
    fast.hear(5, &[(REL, REL_X, 9000), (REL, REL_Y, -9000)]);
    assert_eq!(fast.inputs.position, Point { x: 199.0, y: 0.0 });
}

#[test]
fn a_locked_pointer_tells_its_way_and_stays() {
    let mut mouse = Hearing::new(About::default());
    mouse.inputs.locked = true;
    let heard = mouse.hear(5, &[(REL, REL_X, 40), (REL, REL_Y, 2)]);
    let delta = Point { x: 40.0, y: 2.0 };
    assert_eq!(heard, [InputEvent::PointerMotion { delta }]);
    assert_eq!(mouse.inputs.position, Point { x: 100.0, y: 50.0 });
}

#[test]
fn a_wheel_scrolls_once_for_a_notch_it_tells_twice() {
    let about = About {
        fine_wheel: true,
        ..About::default()
    };
    let notch = [(REL, REL_WHEEL, -1), (REL, REL_WHEEL_HI_RES, -120)];
    for (about, words) in [(about, &notch[..]), (About::default(), &notch[..1])] {
        let heard = Hearing::new(about).hear(5, words);
        let delta = Point { x: 0.0, y: NOTCH };
        assert_eq!(heard, [InputEvent::Wheel { delta }]);
    }
}

#[test]
fn fingers_on_a_screen_press_where_they_are() {
    let mut touch = Hearing::new(screen());
    let heard = touch.hear(5, &[down(0, 500, 500), down(1, 1000, 0)].concat());
    let places = |heard: &[InputEvent]| -> Vec<(u64, Point)> {
        let each = heard.iter().filter_map(|input| match input {
            InputEvent::PointerDown {
                position, pointer, ..
            }
            | InputEvent::PointerUp {
                position, pointer, ..
            }
            | InputEvent::PointerMoved { position, pointer } => {
                assert_eq!(pointer.kind, PointerKind::Touch);
                Some((pointer.id.0, *position))
            }
            _ => None,
        });
        each.collect()
    };
    let (middle, corner) = (Point { x: 100.0, y: 50.0 }, Point { x: 200.0, y: 0.0 });
    assert_eq!(places(&heard), [(1, middle), (2, corner)]);
    let heard = touch.hear(5, &[(ABS, ABS_MT_SLOT, 0), (ABS, ABS_MT_POSITION_X, 250)]);
    assert_eq!(places(&heard), [(1, Point { x: 50.0, y: 50.0 })]);
    let heard = touch.hear(5, &up(1));
    assert_eq!(buttons(&heard), [(PointerButton::Primary, false)]);
    assert_eq!(places(&heard), [(2, corner)]);
}

#[test]
fn fingers_end_when_a_screen_loses_words() {
    let mut touch = Hearing::new(screen());
    touch.hear(5, &down(0, 500, 500));
    let heard = touch.hear(5, &[(SYN, SYN_DROPPED, 0), (ABS, ABS_MT_POSITION_X, 3)]);
    assert!(matches!(heard[..], [InputEvent::PointerCancelled { pointer }] if pointer.id.0 == 1));
    assert!(touch.hear(5, &[(ABS, ABS_MT_POSITION_X, 9)]).is_empty());
    assert_eq!(buttons(&touch.hear(5, &down(0, 1, 1))).len(), 1);
}

#[test]
fn a_screen_for_one_finger_takes_it_for_a_finger() {
    let mut touch = Hearing::new(About {
        touch: true,
        place: Some([PAD; 2]),
        ..About::default()
    });
    let words = [(ABS, ABS_X, 500), (ABS, ABS_Y, 0), (KEY, BTN_TOUCH, 1)];
    let heard = touch.hear(5, &words);
    let [InputEvent::PointerDown { position, .. }] = heard[..] else {
        panic!("{heard:?}");
    };
    assert_eq!(position, Point { x: 100.0, y: 0.0 });
    assert_eq!(touch.hear(5, &[(KEY, BTN_TOUCH, 0)]).len(), 1);
}

#[test]
fn a_touchpad_moves_scrolls_and_clicks() {
    let mut pad = Hearing::new(pad());
    assert!(pad.hear(5, &down(0, 500, 500)).is_empty());
    let heard = pad.hear(40, &[(ABS, ABS_MT_POSITION_X, 510)]);
    assert!(matches!(heard[..], [InputEvent::PointerMoved { position, .. }] if position.x > 100.0));
    pad.hear(5, &down(1, 700, 500));
    let words = [
        (ABS, ABS_MT_SLOT, 0),
        (ABS, ABS_MT_POSITION_Y, 520),
        (ABS, ABS_MT_SLOT, 1),
        (ABS, ABS_MT_POSITION_Y, 520),
    ];
    let heard = pad.hear(5, &words);
    let delta = Point { x: 0.0, y: 20.0 };
    assert_eq!(heard, [InputEvent::Wheel { delta }]);
    let heard = pad.hear(5, &[(KEY, BTN_LEFT, 1)]);
    assert_eq!(buttons(&heard), [(PointerButton::Secondary, true)]);
    let heard = pad.hear(5, &[(KEY, BTN_LEFT, 0)]);
    assert_eq!(buttons(&heard), [(PointerButton::Secondary, false)]);
    assert!(buttons(&pad.hear(5, &[up(0), up(1)].concat())).is_empty());
}

#[test]
fn a_tap_on_a_touchpad_clicks_and_a_long_touch_does_not() {
    for (fingers, wait, expected) in [
        (1, 50, Some(PointerButton::Primary)),
        (2, 50, Some(PointerButton::Secondary)),
        (3, 50, Some(PointerButton::Middle)),
        (1, 900, None),
    ] {
        let mut pad = Hearing::new(pad());
        let all: Vec<_> = (0..fingers).flat_map(|slot| down(slot, 9, 9)).collect();
        pad.hear(5, &all);
        let all: Vec<_> = (0..fingers).flat_map(up).collect();
        let clicked = buttons(&pad.hear(wait, &all));
        let expected = expected.map(|button| vec![(button, true), (button, false)]);
        assert_eq!(clicked, expected.unwrap_or_default());
    }
}

#[test]
fn a_pen_and_the_pointer_of_a_virtual_machine_point_at_a_place() {
    let mut pen = Hearing::new(About {
        buttons: true,
        touch: true,
        place: Some([PAD; 2]),
        ..About::default()
    });
    let words = [(ABS, ABS_X, 250), (ABS, ABS_Y, 250), (KEY, BTN_TOUCH, 1)];
    let heard = pen.hear(5, &words);
    assert_eq!(buttons(&heard), [(PointerButton::Primary, true)]);
    assert_eq!(pen.inputs.position, Point { x: 50.0, y: 25.0 });
}

#[test]
fn keys_type_with_their_modifiers_and_repeat() {
    const SHIFT: u16 = 42;
    const A: u16 = 30;
    let mut keyboard = Hearing::new(About::default());
    let typed = |heard: Vec<InputEvent>| -> Vec<(Key, bool, bool, Option<String>)> {
        let each = heard.into_iter().filter_map(|input| match input {
            InputEvent::Key(key) => Some((key.key, key.pressed, key.repeat, key.text)),
            _ => None,
        });
        each.collect()
    };
    let key = |text: &str| Key::Character(text.to_owned());
    let heard = keyboard.hear(
        5,
        &[(KEY, SHIFT, 1), (KEY, A, 1), (KEY, A, 2), (KEY, SHIFT, 2)],
    );
    let changed = |input: &&InputEvent| matches!(input, InputEvent::ModifiersChanged(_));
    assert_eq!(heard.iter().filter(changed).count(), 1);
    let expected = [
        (Key::Other, true, false, None),
        (key("A"), true, false, Some("A".into())),
        (key("A"), true, true, Some("A".into())),
    ];
    assert_eq!(typed(heard), expected);
    let heard = keyboard.hear(5, &[(SYN, SYN_DROPPED, 0)]);
    assert_eq!(typed(heard).len(), 2, "both keys are let go");
    let heard = keyboard.hear(5, &[(KEY, A, 1)]);
    assert_eq!(typed(heard)[0].3.as_deref(), Some("a"));
}

/// Runs the test `name` of this module again in a process with a compose file.
fn again_with_compose(name: &str) -> bool {
    const FILE: &str = "XCOMPOSEFILE";
    if std::env::var_os(FILE).is_some() {
        return true;
    }
    let path = std::env::temp_dir().join(format!("smudge-compose-{}", std::process::id()));
    std::fs::write(&path, "<dead_acute> <e> : \"é\" eacute\n").expect("it can be written");
    let program = std::env::current_exe().expect("it runs");
    let ran = std::process::Command::new(program)
        .args(["--exact", name])
        .env(FILE, &path)
        .output()
        .expect("it runs again");
    let _ = std::fs::remove_file(&path);
    let said = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    false
}

#[test]
fn a_dead_key_and_a_letter_make_one_character_and_escape_forgets_it() {
    if !again_with_compose(concat!(
        "kms::input::tests::",
        "a_dead_key_and_a_letter_make_one_character_and_escape_forgets_it"
    )) {
        return;
    }
    const TEXT: &str = include_str!("../../tests/support/keymap.xkb");
    const ACUTE: u16 = 16;
    const E: u16 = 18;
    const ESCAPE: u16 = 1;
    let layout = TEXT.replace("[ q, Q ]", "[ dead_acute, Q ]");
    let context = kbvm::xkb::Context::builder().build();
    let keymap = context.keymap_from_bytes(&mut Vec::new(), None, layout.as_bytes());
    let mut keyboard = Hearing::new(About::default());
    keyboard.inputs.keys = Keys::new(&keymap.expect("it is whole"));
    let mut text = |code| {
        let heard = keyboard.hear(5, &[(KEY, code, 1), (KEY, code, 0)]);
        let each = heard.into_iter().filter_map(|input| match input {
            InputEvent::Key(key) if key.pressed => key.text,
            _ => None,
        });
        each.collect::<String>()
    };
    assert_eq!([text(ACUTE), text(E)], ["", "é"]);
    assert_eq!([text(ACUTE), text(ESCAPE), text(E)], ["", "", "e"]);
}
