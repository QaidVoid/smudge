use x11rb::protocol::xinput::{
    DeviceClass, DeviceClassDataScroll, DeviceClassDataTouch, DeviceClassDataValuator, DeviceType,
    ScrollFlags, TouchMode, ValuatorMode,
};

use super::*;

const MOUSE: u16 = 7;
const PEN: u16 = 9;

fn number(value: f64) -> Fp3232 {
    Fp3232 {
        integral: value.floor() as i32,
        frac: ((value - value.floor()) * 4_294_967_296.0) as u32,
    }
}

fn device(id: u16, name: &str, classes: Vec<DeviceClassData>) -> Known {
    let info = XIDeviceInfo {
        deviceid: id,
        name: name.into(),
        classes: classes
            .into_iter()
            .map(|data| DeviceClass {
                len: 0,
                sourceid: id,
                data,
            })
            .collect(),
        type_: DeviceType::SLAVE_POINTER,
        attachment: 2,
        enabled: true,
    };
    Known::new(&info, [1, 2, 3])
}

fn axis(number_of: u16, label: Atom, [min, max, value]: [f64; 3]) -> DeviceClassData {
    DeviceClassData::Valuator(DeviceClassDataValuator {
        number: number_of,
        label,
        min: number(min),
        max: number(max),
        value: number(value),
        resolution: 0,
        mode: ValuatorMode::ABSOLUTE,
    })
}

fn wheel_of(number_of: u16, scroll_type: ScrollType, increment: f64) -> DeviceClassData {
    DeviceClassData::Scroll(DeviceClassDataScroll {
        number: number_of,
        scroll_type,
        increment: number(increment),
        flags: ScrollFlags::default(),
    })
}

fn all() -> Pointers {
    Pointers {
        devices: vec![
            device(
                MOUSE,
                "a mouse",
                vec![
                    axis(2, 0, [0.0, 0.0, 30.0]),
                    axis(3, 0, [0.0, 0.0, 100.0]),
                    wheel_of(2, ScrollType::HORIZONTAL, 15.0),
                    wheel_of(3, ScrollType::VERTICAL, -120.0),
                ],
            ),
            device(
                PEN,
                "a tablet Pen eraser",
                vec![
                    axis(2, 1, [100.0, 1100.0, 0.0]),
                    axis(33, 2, [-64.0, 63.0, 0.0]),
                    axis(34, 3, [-64.0, 63.0, 0.0]),
                ],
            ),
        ],
        ..Pointers::default()
    }
}

#[test]
fn a_wheel_scrolls_by_what_it_turned_since_the_device_came() {
    let mut all = all();
    let by = |x, y| Some(Point { x, y });
    let values = [number(37.5), number(-20.0)];
    assert_eq!(all.take(MOUSE, &[0b1100], &values).1, by(20.0, 40.0));
    assert_eq!(all.take(MOUSE, &[0b1000], &[number(-20.0)]).1, None);
    assert_eq!(
        all.take(MOUSE, &[0b1000], &[number(100.0)]).1,
        by(0.0, -40.0)
    );
    let far = [number(f64::from(i32::MAX))];
    let scrolled = all.take(MOUSE, &[0b1000], &far).1.expect("it turned");
    assert_eq!(scrolled.y, -FASTEST as f32);
}

#[test]
fn a_pen_tells_how_hard_and_how_steep_it_is() {
    let mut all = all();
    let values = [number(600.0), number(-30.0), number(12.0)];
    let (pointer, scrolled) = all.take(PEN, &[1 << 2, 0b110], &values);
    assert_eq!(scrolled, None);
    assert_eq!(pointer.kind, PointerKind::Eraser);
    assert_eq!(pointer.pressure, Some(0.5));
    assert_eq!(pointer.tilt, Some((-30.0, 12.0)));
    all.moved(1, (0.0, 0.0), pointer, 1.0);
    let (later, _) = all.take(PEN, &[1 << 2], &[number(1e9)]);
    assert_eq!((later.pressure, later.tilt), (Some(1.0), pointer.tilt));
}

#[test]
fn numbers_without_an_axis_and_axes_without_a_number_say_nothing() {
    let mut all = all();
    let (pointer, scrolled) = all.take(MOUSE, &[u32::MAX; 70], &[]);
    assert_eq!((pointer, scrolled), (Pointer::MOUSE, None));
    let (pointer, scrolled) = all.take(MOUSE, &[], &[number(5.0)]);
    assert_eq!((pointer, scrolled), (Pointer::MOUSE, None));
    assert_eq!(all.take(99, &[u32::MAX], &[number(5.0)]).1, None);
    let still = device(
        5,
        "a wheel that never turns",
        vec![wheel_of(2, ScrollType::VERTICAL, 0.0)],
    );
    assert!(still.axes.is_empty());
}

#[test]
fn a_touchscreen_is_no_pen() {
    let touch = DeviceClassData::Touch(DeviceClassDataTouch {
        mode: TouchMode::DIRECT,
        num_touches: 10,
    });
    let screen = device(5, "a screen", vec![axis(2, 1, [0.0, 9.0, 0.0]), touch]);
    assert_eq!(screen.pen, None);
}

fn touch(event_type: u16, sourceid: u16, detail: u32) -> TouchBeginEvent {
    TouchBeginEvent {
        event_type,
        sourceid,
        detail,
        event_x: 30 << 16,
        event_y: 8 << 16,
        ..TouchBeginEvent::default()
    }
}

#[test]
fn each_finger_has_a_number_of_its_own() {
    let mut all = Pointers::default();
    let id = |input: Option<InputEvent>| match input.expect("an event") {
        InputEvent::PointerDown {
            pointer, position, ..
        } => {
            assert_eq!(position, Point { x: 15.0, y: 4.0 });
            ("down", pointer.id.0)
        }
        InputEvent::PointerMoved { pointer, .. } => ("moved", pointer.id.0),
        InputEvent::PointerUp { pointer, .. } => ("up", pointer.id.0),
        other => panic!("{other:?}"),
    };
    let (begin, update, end) = (
        xinput::TOUCH_BEGIN_EVENT,
        xinput::TOUCH_UPDATE_EVENT,
        xinput::TOUCH_END_EVENT,
    );
    assert_eq!(id(all.finger(&touch(begin, 4, 70), 2.0)), ("down", 1));
    assert_eq!(id(all.finger(&touch(begin, 5, 70), 2.0)), ("down", 2));
    assert_eq!(id(all.finger(&touch(update, 4, 70), 2.0)), ("moved", 1));
    assert_eq!(id(all.finger(&touch(end, 4, 70), 2.0)), ("up", 1));
    assert_eq!(all.finger(&touch(update, 4, 70), 2.0), None);
    assert_eq!(all.finger(&touch(end, 4, 70), 2.0), None);
    assert_eq!(id(all.finger(&touch(begin, 4, 70), 2.0)), ("down", 3));
    for number in 0..1000 {
        all.finger(&touch(begin, 6, number), 2.0);
    }
    assert_eq!(all.fingers.len(), FINGERS);
}
