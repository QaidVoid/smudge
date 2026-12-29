//! The fingers on the touch screens of each seat.

use std::time::Duration;

use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use web_time::Instant;

use super::pointer::{Press, Seats, point_on};
use super::{Shell, State};

/// The touch screens of a seat, which count as one.
pub(super) struct Screen {
    touch: WlTouch,
    /// The fingers that are down, in the order they went down.
    fingers: Vec<Finger>,
    clock: Clock,
}

/// The clock of the compositor, from the first event that counts on.
#[derive(Default)]
pub(super) struct Clock {
    /// When that event came, in the milliseconds of the compositor and here.
    first: Option<(u32, Instant)>,
}

impl Clock {
    /// Returns the moment that the compositor calls `time`. A frame can take
    /// longer than the way from one event to the next, so what counts is the time
    /// between the events and not when they came.
    pub(super) fn moment(&mut self, time: u32) -> Instant {
        let (first, here) = *self.first.get_or_insert_with(|| (time, Instant::now()));
        let since = time.wrapping_sub(first) as i32;
        here + Duration::from_millis(since.max(0) as u64)
    }
}

/// A finger that is down.
struct Finger {
    /// The number the compositor gives it, which the next one can have again.
    number: i32,
    /// The number the app knows it by.
    id: PointerId,
    /// The window it went down on, which hears of it until it is up.
    window: u64,
    position: Point,
    /// The corner of the surface that it went down on, on the window.
    corner: (i32, i32),
    press: Press,
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.touch.version() >= wl_touch::REQ_RELEASE_SINCE {
            self.touch.release();
        }
    }
}

impl Screen {
    /// Describes what `touch` tells of, before any finger is down.
    pub(super) fn new(touch: WlTouch) -> Screen {
        Screen {
            touch,
            fingers: Vec::new(),
            clock: Clock::default(),
        }
    }
}

impl Seats {
    fn screen(&mut self, global: u32) -> Option<&mut Screen> {
        self.seat(global)?.screen.as_mut()
    }

    /// Takes the finger that the seat `global` calls `number`, if it is down.
    fn lift(&mut self, global: u32, number: i32) -> Option<Finger> {
        let fingers = &mut self.screen(global)?.fingers;
        let at = fingers.iter().position(|finger| finger.number == number)?;
        Some(fingers.remove(at))
    }

    /// Ends what every finger of the seat `global` does. The windows hear of no
    /// release then.
    pub(super) fn cancel_fingers(&mut self, global: u32) {
        self.cancel_fingers_on(global, |_| true);
    }

    /// Does what [`Seats::cancel_fingers`] does with the fingers on the windows that
    /// `loses` names.
    pub(super) fn cancel_fingers_on(&mut self, global: u32, loses: impl Fn(u64) -> bool) {
        let Some(screen) = self.screen(global) else {
            return;
        };
        let lost = screen.fingers.extract_if(.., |finger| loses(finger.window));
        for finger in lost.collect::<Vec<_>>() {
            self.cancel(&finger);
        }
    }

    fn cancel(&mut self, finger: &Finger) {
        let pointer = Pointer::touch(finger.id);
        self.hear(finger.window, InputEvent::PointerCancelled { pointer });
    }
}

impl Shell {
    /// Returns the press of the finger that went down last and is down still, with
    /// the window it is on, unless the app handles input right now. What happens
    /// after a finger has rested, such as a long press, belongs to it.
    pub(super) fn resting(&self) -> Option<(u64, Press)> {
        if self.handing.get() {
            return None;
        }
        let seats = self.seats.borrow();
        let screens = seats.seats.iter().filter_map(|seat| seat.screen.as_ref());
        let fingers = screens.flat_map(|screen| &screen.fingers);
        let last = fingers
            .filter(|finger| self.hearing(finger.window).is_some())
            .max_by_key(|finger| finger.id.0)?;
        Some((last.window, last.press.clone()))
    }
}

impl Dispatch<WlTouch, u32> for State {
    fn event(
        state: &mut Self,
        touch: &WlTouch,
        event: wl_touch::Event,
        &global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let shell = &state.0;
        let mut seats = shell.seats.borrow_mut();
        let screen = seats.screen(global);
        let Some(screen) = screen.filter(|screen| screen.touch == *touch) else {
            return;
        };
        let button = PointerButton::Primary;
        match event {
            wl_touch::Event::Down {
                serial,
                time,
                surface,
                id: number,
                x,
                y,
            } => {
                if let Some(data) = &shell.data {
                    data.pressed(global, serial);
                }
                if let Some(before) = seats.lift(global, number) {
                    seats.cancel(&before);
                }
                let id = PointerId(seats.last_pointer + 1);
                let (Some((window, corner)), Some(seat)) =
                    (shell.under(&surface), seats.seat(global))
                else {
                    return;
                };
                let press = Press::new(&seat.handle, serial);
                let Some(screen) = &mut seat.screen else {
                    return;
                };
                if screen.fingers.is_empty() {
                    screen.clock = Clock::default();
                }
                let position = point_on(corner, x, y);
                let pointer = Pointer::touch(id).with_time(screen.clock.moment(time));
                screen.fingers.push(Finger {
                    number,
                    id,
                    window,
                    position,
                    corner,
                    press: press.clone(),
                });
                seats.last_pointer = id.0;
                let input = InputEvent::PointerDown {
                    position,
                    button,
                    pointer,
                };
                seats.hear_pressed(window, input, Some(press));
            }
            wl_touch::Event::Motion {
                time,
                id: number,
                x,
                y,
            } => {
                let time = screen.clock.moment(time);
                let mut each = screen.fingers.iter_mut();
                let Some(finger) = each.find(|finger| finger.number == number) else {
                    return;
                };
                finger.position = point_on(finger.corner, x, y);
                let input = InputEvent::PointerMoved {
                    position: finger.position,
                    pointer: Pointer::touch(finger.id).with_time(time),
                };
                let (window, press) = (finger.window, finger.press.clone());
                seats.hear_pressed(window, input, Some(press));
            }
            wl_touch::Event::Up {
                time, id: number, ..
            } => {
                let time = screen.clock.moment(time);
                let Some(finger) = seats.lift(global, number) else {
                    return;
                };
                let input = InputEvent::PointerUp {
                    position: finger.position,
                    button,
                    pointer: Pointer::touch(finger.id).with_time(time),
                };
                seats.hear_pressed(finger.window, input, Some(finger.press));
            }
            wl_touch::Event::Cancel => seats.cancel_fingers(global),
            _ => {}
        }
    }
}
