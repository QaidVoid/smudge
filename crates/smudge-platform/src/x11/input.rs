//! The mice, touchpads, screens and pens of the server.

use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId, PointerKind};
use x11rb::protocol::xinput::{
    self, ButtonPressEvent, ConnectionExt as _, Device, DeviceClassData, EnterEvent, Fp3232,
    NotifyMode, PointerEventFlags, RawButtonPressEvent, ScrollType, TouchBeginEvent, XIDeviceInfo,
    XIEventMask,
};
use x11rb::protocol::xproto::{Atom, Window};

use super::Shell;
use super::control::Press;

/// How many logical pixels a notch of a wheel scrolls.
const NOTCH: f64 = 40.0;

/// The most that one event scrolls, which no wheel reaches.
const FASTEST: f64 = 100_000.0;

/// The most fingers that are followed at once.
const FINGERS: usize = 64;

/// What a person does in a window.
pub(super) struct Heard {
    pub(super) window: Window,
    pub(super) input: InputEvent,
}

/// The devices that point.
#[derive(Default)]
pub(super) struct Pointers {
    /// What is known of each device, which is asked for when the first one points at a
    /// window.
    devices: Vec<Known>,
    /// Where the pointer was last, in a window and with its look.
    last: Option<(Window, (f64, f64), Pointer)>,
    /// The fingers on a screen: the device, the number that it gave each and what the app
    /// knows it by.
    fingers: Vec<(u16, u32, PointerId)>,
    /// What the last finger got. The mouse is 0.
    last_finger: u64,
}

/// A device that points.
struct Known {
    id: u16,
    axes: Vec<Axis>,
    /// What it is, if it is a pen.
    pen: Option<PointerKind>,
}

/// A number that a device tells.
struct Axis {
    number: u16,
    tells: Tells,
}

/// What a number of a device is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tells {
    /// How far a wheel turned since the device came, with how much a notch is.
    Scroll {
        vertical: bool,
        notch: f64,
        last: f64,
    },
    /// How hard a pen presses, between two ends.
    Pressure(f64, f64),
    /// How far a pen leans to the right, in degrees.
    LeanX,
    /// How far a pen leans towards the user, in degrees.
    LeanY,
}

/// What to tell the server that this backend wants to hear about a window.
pub(super) fn wanted() -> xinput::EventMask {
    xinput::EventMask {
        deviceid: Device::ALL_MASTER.into(),
        mask: vec![
            pointing()
                | typing()
                | XIEventMask::DEVICE_CHANGED
                | XIEventMask::FOCUS_IN
                | XIEventMask::FOCUS_OUT,
        ],
    }
}

/// Returns what of it is about mice, pens and fingers.
pub(super) fn pointing() -> XIEventMask {
    XIEventMask::BUTTON_PRESS
        | XIEventMask::BUTTON_RELEASE
        | XIEventMask::MOTION
        | XIEventMask::ENTER
        | XIEventMask::LEAVE
        | XIEventMask::TOUCH_BEGIN
        | XIEventMask::TOUCH_UPDATE
        | XIEventMask::TOUCH_END
}

/// Returns what of it is about keys.
pub(super) fn typing() -> XIEventMask {
    XIEventMask::KEY_PRESS | XIEventMask::KEY_RELEASE
}

/// Returns `number` with its fraction.
fn whole(number: Fp3232) -> f64 {
    f64::from(number.integral) + f64::from(number.frac) / 4_294_967_296.0
}

/// Returns `place` in pixels.
fn pixels(place: i32) -> f64 {
    f64::from(place) / 65536.0
}

/// Returns the numbers that an event carries, each with that of its axis.
fn carried<'a>(mask: &'a [u32], values: &'a [Fp3232]) -> impl Iterator<Item = (u16, f64)> + 'a {
    let bits = mask.iter().enumerate();
    let bits = bits.flat_map(|(at, word)| {
        let set = (0..32).filter(move |bit| word >> bit & 1 == 1);
        set.map(move |bit| at as u32 * 32 + bit)
    });
    let numbers = bits.map(|bit| u16::try_from(bit).unwrap_or(u16::MAX));
    numbers.zip(values.iter().copied().map(whole))
}

impl Known {
    /// Reads what `info` says about a device, whose axes have these labels.
    fn new(info: &XIDeviceInfo, [pressure, lean_x, lean_y]: [Atom; 3]) -> Known {
        let mut axes = Vec::new();
        let value_of = |number: u16| {
            info.classes.iter().find_map(|class| match &class.data {
                DeviceClassData::Valuator(one) if one.number == number => Some(whole(one.value)),
                _ => None,
            })
        };
        let mut presses = false;
        for class in &info.classes {
            let (number, tells) = match &class.data {
                DeviceClassData::Scroll(scroll) => {
                    let notch = whole(scroll.increment);
                    if notch == 0.0 {
                        continue;
                    }
                    let tells = Tells::Scroll {
                        vertical: scroll.scroll_type == ScrollType::VERTICAL,
                        notch,
                        last: value_of(scroll.number).unwrap_or_default(),
                    };
                    (scroll.number, tells)
                }
                DeviceClassData::Valuator(axis) => {
                    let (least, most) = (whole(axis.min), whole(axis.max));
                    let is = |atom: Atom| axis.label == atom;
                    let tells = if is(pressure) && most > least {
                        presses = true;
                        Tells::Pressure(least, most)
                    } else if is(lean_x) {
                        Tells::LeanX
                    } else if is(lean_y) {
                        Tells::LeanY
                    } else {
                        continue;
                    };
                    (axis.number, tells)
                }
                _ => continue,
            };
            axes.push(Axis { number, tells });
        }
        let is_screen = info
            .classes
            .iter()
            .any(|class| matches!(class.data, DeviceClassData::Touch(_)));
        let name = String::from_utf8_lossy(&info.name).to_lowercase();
        let kind = if name.contains("eraser") {
            PointerKind::Eraser
        } else {
            PointerKind::Pen
        };
        Known {
            id: info.deviceid,
            axes,
            pen: (presses && !is_screen).then_some(kind),
        }
    }
}

impl Pointers {
    /// Returns the device `id`, if it is known.
    fn device(&mut self, id: u16) -> Option<&mut Known> {
        self.devices.iter_mut().find(|device| device.id == id)
    }

    /// Takes the numbers that the device `id` told, and returns how it looks to the app
    /// and how far its wheel scrolled in logical pixels.
    fn take(&mut self, id: u16, mask: &[u32], values: &[Fp3232]) -> (Pointer, Option<Point>) {
        let last = self.last.as_ref().map(|(_, _, pointer)| *pointer);
        let Some(device) = self.device(id) else {
            return (Pointer::MOUSE, None);
        };
        let mut pointer = match device.pen {
            None => Pointer::MOUSE,
            Some(kind) => {
                let own = last.filter(|last| last.kind == kind);
                own.unwrap_or(match kind {
                    PointerKind::Eraser => Pointer::eraser(PointerId(0)),
                    _ => Pointer::pen(PointerId(0)),
                })
            }
        };
        let mut scrolled = None;
        for (number, value) in carried(mask, values) {
            for axis in device.axes.iter_mut().filter(|axis| axis.number == number) {
                match &mut axis.tells {
                    Tells::Scroll {
                        vertical,
                        notch,
                        last,
                    } => {
                        let turned = (value - std::mem::replace(last, value)) / *notch * NOTCH;
                        let turned = turned.clamp(-FASTEST, FASTEST) as f32;
                        let all: &mut Point = scrolled.get_or_insert_default();
                        if *vertical {
                            all.y += turned;
                        } else {
                            all.x += turned;
                        }
                    }
                    Tells::Pressure(least, most) if device.pen.is_some() => {
                        let part = (value - *least) / (*most - *least);
                        pointer.pressure = Some(part.clamp(0.0, 1.0) as f32);
                    }
                    Tells::LeanX if device.pen.is_some() => {
                        let own = pointer.tilt.unwrap_or_default();
                        pointer.tilt = Some((value.clamp(-90.0, 90.0) as f32, own.1));
                    }
                    Tells::LeanY if device.pen.is_some() => {
                        let own = pointer.tilt.unwrap_or_default();
                        pointer.tilt = Some((own.0, value.clamp(-90.0, 90.0) as f32));
                    }
                    _ => {}
                }
            }
        }
        (pointer, scrolled.filter(|by| *by != Point::default()))
    }

    /// Takes the place of the pointer, and returns what the app hears if that is news.
    fn moved(
        &mut self,
        window: Window,
        at: (f64, f64),
        pointer: Pointer,
        scale: f32,
    ) -> Option<InputEvent> {
        let now = Some((window, at, pointer));
        if self.last == now {
            return None;
        }
        self.last = now;
        let position = logical(at, scale);
        Some(InputEvent::PointerMoved { position, pointer })
    }

    /// Returns what the app hears of a finger, whose place `event` tells.
    fn finger(&mut self, event: &TouchBeginEvent, scale: f32) -> Option<InputEvent> {
        let key = (event.sourceid, event.detail);
        let mut each = self.fingers.iter();
        let known = each.position(|&(device, number, _)| (device, number) == key);
        let id = match (event.event_type, known) {
            (xinput::TOUCH_END_EVENT, known) => self.fingers.swap_remove(known?).2,
            (_, Some(at)) => self.fingers[at].2,
            (xinput::TOUCH_BEGIN_EVENT, None) if self.fingers.len() < FINGERS => {
                self.last_finger += 1;
                let id = PointerId(self.last_finger);
                self.fingers.push((key.0, key.1, id));
                id
            }
            _ => return None,
        };
        let position = logical((pixels(event.event_x), pixels(event.event_y)), scale);
        let pointer = Pointer::touch(id);
        let button = PointerButton::Primary;
        Some(match event.event_type {
            xinput::TOUCH_BEGIN_EVENT => InputEvent::PointerDown {
                position,
                button,
                pointer,
            },
            xinput::TOUCH_END_EVENT => InputEvent::PointerUp {
                position,
                button,
                pointer,
            },
            _ => InputEvent::PointerMoved { position, pointer },
        })
    }
}

/// Returns the place `at` in logical pixels.
fn logical(at: (f64, f64), scale: f32) -> Point {
    Point {
        x: at.0 as f32 / scale,
        y: at.1 as f32 / scale,
    }
}

/// Returns the button that the server numbers `number`.
fn button(number: u32) -> PointerButton {
    match number {
        1 => PointerButton::Primary,
        2 => PointerButton::Middle,
        3 => PointerButton::Secondary,
        8 => PointerButton::Back,
        9 => PointerButton::Forward,
        other => PointerButton::Other(other as u16),
    }
}

/// Returns how far a button scrolls that stands for a wheel, in logical pixels.
fn wheel(number: u32) -> Option<Point> {
    let notch = NOTCH as f32;
    let (x, y) = match number {
        4 => (0.0, -notch),
        5 => (0.0, notch),
        6 => (-notch, 0.0),
        7 => (notch, 0.0),
        _ => return None,
    };
    Some(Point { x, y })
}

impl Shell {
    /// Hands `input` to the window called `window` at the end of this round.
    pub(super) fn tell(&self, window: Window, input: InputEvent) {
        self.inputs.borrow_mut().push(Heard { window, input });
    }

    /// Asks the server which devices point and where their wheels are now, which turned
    /// also while the pointer was somewhere else.
    fn ask_for_devices(&self) {
        let answer = self.connection.xinput_xi_query_device(Device::ALL);
        let Some(answer) = answer.ok().and_then(|answer| answer.reply().ok()) else {
            return;
        };
        let atoms = &self.atoms;
        let labels = [atoms.ABS_PRESSURE, atoms.ABS_TILT_X, atoms.ABS_TILT_Y];
        let each = answer.infos.iter();
        self.pointers.borrow_mut().devices = each.map(|info| Known::new(info, labels)).collect();
    }

    /// Lets the next pointer that enters a window ask for the devices again.
    pub(super) fn forget_devices(&self) {
        self.pointers.borrow_mut().devices.clear();
    }

    /// Takes what a mouse or a pen did over a window.
    pub(super) fn hear_pointer(&self, event: &ButtonPressEvent) {
        if self.hear_dragging(event) {
            return;
        }
        let Some(window) = self.window(event.event) else {
            return;
        };
        if self.pointers.borrow_mut().device(event.sourceid).is_none() {
            self.ask_for_devices();
        }
        let (scale, id) = (window.scale(), event.event);
        let mut pointers = self.pointers.borrow_mut();
        let (pointer, scrolled) =
            pointers.take(event.sourceid, &event.valuator_mask, &event.axisvalues);
        let is_emulated = event.flags.contains(PointerEventFlags::POINTER_EMULATED);
        let is_motion = event.event_type == xinput::MOTION_EVENT;
        if is_emulated && !is_motion {
            return;
        }
        let at = (pixels(event.event_x), pixels(event.event_y));
        let root = (pixels(event.root_x) as i32, pixels(event.root_y) as i32);
        self.move_press(event.deviceid, root);
        if let Some(window) = self.keeps_pointer() {
            if let Some(shown) = self.window(window).filter(|shown| shown.is(id)) {
                self.hold_pointer(id, shown.size(), at);
            }
        } else if let Some(moved) = pointers.moved(id, at, pointer, scale) {
            self.tell(id, moved);
        }
        if let Some(delta) = scrolled {
            self.tell(id, InputEvent::Wheel { delta });
        }
        if is_motion {
            return;
        }
        let presses = event.event_type == xinput::BUTTON_PRESS_EVENT;
        if let Some(delta) = wheel(event.detail) {
            if presses {
                self.tell(id, InputEvent::Wheel { delta });
            }
            return;
        }
        let (position, button) = (logical(at, scale), button(event.detail));
        self.time.set(event.time);
        self.press.set(presses.then_some(Press {
            window: id,
            device: event.deviceid,
            button: event.detail,
            at: root,
        }));
        if presses {
            window.pressed();
            let down = InputEvent::PointerDown {
                position,
                button,
                pointer,
            };
            self.tell(id, down);
        } else {
            let up = InputEvent::PointerUp {
                position,
                button,
                pointer,
            };
            self.tell(id, up);
        }
    }

    /// Takes that the pointer came over a window or left it.
    pub(super) fn hear_crossing(&self, event: &EnterEvent) {
        let Some(window) = self.window(event.event) else {
            return;
        };
        if event.event_type == xinput::LEAVE_EVENT {
            // The pointer that a menu grabs is still where it was.
            if self.grabbed.get().is_some() && event.mode == NotifyMode::GRAB {
                return;
            }
            let last = self.pointers.borrow_mut().last.take();
            let pointer = last.map_or(Pointer::MOUSE, |(_, _, pointer)| pointer);
            let left = InputEvent::PointerLeft { pointer };
            return self.tell(event.event, left);
        }
        window.entered();
        self.ask_for_devices();
        let at = (pixels(event.event_x), pixels(event.event_y));
        let mut pointers = self.pointers.borrow_mut();
        if self.keeps_pointer().is_none()
            && let Some(moved) = pointers.moved(event.event, at, Pointer::MOUSE, window.scale())
        {
            self.tell(event.event, moved);
        }
    }

    /// Takes what a finger on a screen did over a window.
    pub(super) fn hear_finger(&self, event: &TouchBeginEvent) {
        if let Some(window) = self.window(event.event) {
            let finger = self.pointers.borrow_mut().finger(event, window.scale());
            if let Some(input) = finger {
                self.time.set(event.time);
                let lifts = event.event_type == xinput::TOUCH_END_EVENT;
                if event.event_type == xinput::TOUCH_BEGIN_EVENT {
                    window.pressed();
                }
                self.press.set((!lifts).then_some(Press {
                    window: event.event,
                    device: event.deviceid,
                    button: 0,
                    at: (pixels(event.root_x) as i32, pixels(event.root_y) as i32),
                }));
                self.tell(event.event, input);
            }
        }
    }

    /// Takes how far the mouse itself moved, for the window that keeps the pointer.
    pub(super) fn hear_raw_motion(&self, event: &RawButtonPressEvent) {
        let Some(window) = self.keeps_pointer() else {
            return;
        };
        let mut delta = Point::default();
        for (number, by) in carried(&event.valuator_mask, &event.axisvalues) {
            let by = by.clamp(-FASTEST, FASTEST) as f32;
            match number {
                0 => delta.x = by,
                1 => delta.y = by,
                _ => {}
            }
        }
        if delta != Point::default() {
            self.tell(window, InputEvent::PointerMotion { delta });
        }
    }

    /// Forgets the fingers that are down, which nobody hears of anymore
    /// once the window `id` is gone.
    pub(super) fn forget_pointers(&self, id: Window) {
        let mut pointers = self.pointers.borrow_mut();
        pointers.last.take_if(|(window, ..)| *window == id);
        pointers.fingers.clear();
        drop(pointers);
        if self.press.get().is_some_and(|press| press.window == id) {
            self.press.set(None);
        }
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
