//! The mouse and the touchpad of each seat.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::geometry::Point;
use smudge_core::input::{GesturePhase, InputEvent, Pointer, PointerButton};
use wayland_client::protocol::wl_pointer::{self, Axis, ButtonState, WlPointer};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::cursor::Face;
use super::gestures::Gestures;
use super::keyboard::Keyboard;
use super::lock::Answer;
use super::pointer_lock::PointerLock;
use super::tablet::Tablets;
use super::text_input::{self, TextInput};
use super::touch::Screen;
use super::window::Shown;
use super::{Shell, State};

/// The newest version of a seat that this module knows.
const SEAT_VERSION: u32 = 9;

/// How many logical pixels a notch of the wheel scrolls.
const NOTCH: f32 = 40.0;

/// How many steps of the finest wheel make up a notch.
const NOTCH_STEPS: f32 = 120.0;

/// What somebody pressed, by which the compositor knows it.
#[derive(Clone)]
pub(super) struct Press {
    /// The seat of who pressed it.
    pub(super) seat: WlSeat,
    /// The number of the event.
    pub(super) serial: u32,
    /// Whether a menu got the pointer and the keyboard for it already.
    pub(super) used: Rc<Cell<bool>>,
    /// The button that it is, if a pen pressed it.
    pub(super) by_pen: Option<PointerButton>,
}

impl Press {
    /// Describes the press that the compositor told with `serial` on `seat`.
    pub(super) fn new(seat: &WlSeat, serial: u32) -> Press {
        Press {
            seat: seat.clone(),
            serial,
            used: Rc::default(),
            by_pen: None,
        }
    }

    /// Returns whether both are one press.
    pub(super) fn is(&self, other: &Press) -> bool {
        Rc::ptr_eq(&self.used, &other.used)
    }
}

/// Something that somebody did with a window.
pub(super) struct Heard {
    /// The name of the window.
    pub(super) window: u64,
    /// What they did.
    pub(super) input: InputEvent,
    /// The press that it belongs to, if there is one.
    pub(super) press: Option<Press>,
}

/// What the compositor said that counts from its place among the inputs on.
pub(super) enum Said {
    /// To the text input of the seat with this global.
    TextInput(u32, text_input::Said),
    /// About the lock of the session.
    Lock(Answer),
}

/// Somebody's devices.
pub(super) struct Seat {
    /// The number of the seat's global.
    pub(super) global: u32,
    pub(super) handle: WlSeat,
    pub(super) mouse: Option<Mouse>,
    /// Missing while the seat has none.
    pub(super) screen: Option<Screen>,
    /// Missing where the compositor tells of no graphics tablets.
    pub(super) tablets: Option<Tablets>,
    /// Missing while the seat has none.
    pub(super) keyboard: Option<Keyboard>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.mouse = None;
        self.screen = None;
        self.tablets = None;
        self.keyboard = None;
        if self.handle.version() >= wl_seat::REQ_RELEASE_SINCE {
            self.handle.release();
        }
    }
}

/// The pointer of a seat.
pub(super) struct Mouse {
    pub(super) pointer: WlPointer,
    /// What keeps it in place, once a window under it wants that.
    pub(super) lock: Option<PointerLock>,
    /// Missing where the compositor tells of no gestures.
    pub(super) gestures: Option<Gestures>,
    face: Face,
    /// The window under it.
    pub(super) over: Option<u64>,
    /// The serial of the event that put it there.
    entered: u32,
    position: Point,
    /// The part of the shadow of the window that it is over.
    part: Option<WlSurface>,
    /// The buttons that are down, in the order they went down, each with its
    /// press.
    pressed: Vec<(u32, Press)>,
    scrolled: Scrolled,
}

impl Drop for Mouse {
    fn drop(&mut self) {
        self.lock = None;
        self.gestures = None;
        self.face = Face::default();
        if self.pointer.version() >= wl_pointer::REQ_RELEASE_SINCE {
            self.pointer.release();
        }
    }
}

/// How far a wheel or a touchpad scrolled in one frame, to the right and down.
///
/// A wheel tells its way in notches and in pixels, which the compositor
/// chooses, so the notches count where there are any.
#[derive(Clone, Copy, Default)]
struct Scrolled {
    pixels: Point,
    notches: Point,
}

impl Scrolled {
    /// Returns how far the content scrolls in logical pixels, if it does.
    fn delta(self) -> Option<Point> {
        let way = |pixels: f32, notches: f32| {
            if notches == 0.0 {
                pixels
            } else {
                notches * NOTCH
            }
        };
        let delta = Point {
            x: way(self.pixels.x, self.notches.x),
            y: way(self.pixels.y, self.notches.y),
        };
        (delta != Point::default()).then_some(delta)
    }
}

/// The seats that are connected, and what people did with them.
#[derive(Default)]
pub(super) struct Seats {
    /// Each seat that the compositor offers.
    pub(super) seats: Vec<Seat>,
    /// The number that the app knows the last finger or pen by, of all seats.
    pub(super) last_pointer: u64,
    /// The input since the run loop last looked, in order.
    inputs: Vec<Heard>,
    /// The text input of each seat, where the compositor has input methods.
    pub(super) text_inputs: Vec<TextInput>,
    /// What the compositor said meanwhile, each with the number of the `inputs`
    /// that came before it.
    said: Vec<(usize, Said)>,
}

impl Seats {
    /// Exchanges the input that waits for the empty `other`.
    pub(super) fn take_inputs(&mut self, other: &mut Vec<Heard>) {
        std::mem::swap(&mut self.inputs, other);
    }

    /// Notes what the compositor `said`.
    pub(super) fn hear_said(&mut self, said: Said) {
        self.said.push((self.inputs.len(), said));
    }

    /// Returns what the compositor said since the last time.
    pub(super) fn take_said(&mut self) -> Vec<(usize, Said)> {
        std::mem::take(&mut self.said)
    }

    /// Notes `input` of the window called `window`, which belongs to no press.
    pub(super) fn hear(&mut self, window: u64, input: InputEvent) {
        self.hear_pressed(window, input, None);
    }

    /// Notes `input` of the window called `window`, which belongs to `press`.
    pub(super) fn hear_pressed(&mut self, window: u64, input: InputEvent, press: Option<Press>) {
        self.inputs.push(Heard {
            window,
            input,
            press,
        });
    }

    /// Returns what the window called `key` hears after its first frame: who is
    /// there now, and the `keys` that waited for it. They take the focus from no
    /// other window that has got it since.
    pub(super) fn greet(&self, key: u64, keys: Vec<Heard>) -> Vec<Heard> {
        let heard = |input| Heard {
            window: key,
            input,
            press: None,
        };
        let mice = self.seats.iter().filter_map(|seat| seat.mouse.as_ref());
        let over = mice.filter(|mouse| mouse.over == Some(key));
        let mut inputs: Vec<_> = over
            .map(|mouse| heard(InputEvent::pointer_moved(mouse.position)))
            .collect();
        inputs.extend(self.pens_over(key).map(heard));
        let focused = self.has_keyboard(key);
        inputs.extend(focused.then(|| heard(InputEvent::WindowFocus(true))));
        inputs.extend(keys);
        inputs.push(heard(InputEvent::ModifiersChanged(self.modifiers(key))));
        inputs
    }

    /// Returns whether `seat` is there still.
    pub(super) fn has(&self, seat: &WlSeat) -> bool {
        self.seats.iter().any(|one| one.handle == *seat)
    }

    /// Drops the seat of the global numbered `global`, if it is one.
    pub(super) fn remove(&mut self, global: u32) {
        if let Some(at) = self.seats.iter().position(|seat| seat.global == global) {
            self.leave(global);
            self.cancel_fingers(global);
            self.take_pens(global, |_| true);
            self.unfocus(global);
            self.hear_said(Said::TextInput(global, text_input::Said::Gone));
            self.seats.remove(at);
        }
    }

    /// Takes the pointers, the keyboards, the fingers and the pens from the windows that
    /// `loses` names, which hear that they went.
    pub(super) fn take_from(&mut self, loses: impl Fn(u64) -> bool) {
        for at in 0..self.seats.len() {
            let seat = &self.seats[at];
            let global = seat.global;
            let over = seat.mouse.as_ref().and_then(|mouse| mouse.over);
            let types = seat.keyboard.as_ref().and_then(|keyboard| keyboard.over);
            if over.is_some_and(&loses) {
                self.leave(global);
            }
            if types.is_some_and(&loses) {
                self.unfocus(global);
            }
            self.cancel_fingers_on(global, &loses);
            self.take_pens(global, &loses);
        }
    }

    /// Shows the cursor of `window`, whose name is `key`, for every pointer and
    /// every pen over it.
    pub(super) fn show_cursor(&mut self, key: u64, window: &Shown) {
        self.show_pens(key, window);
        let mice = self.seats.iter_mut().filter_map(|seat| seat.mouse.as_mut());
        for mouse in mice.filter(|mouse| mouse.over == Some(key)) {
            mouse.show(window);
        }
    }

    /// Returns the seat of the global numbered `global`, while it is there.
    pub(super) fn seat(&mut self, global: u32) -> Option<&mut Seat> {
        let mut each = self.seats.iter_mut();
        each.find(|seat| seat.global == global)
    }

    /// Returns the pointer of the seat `global`, while it has one.
    pub(super) fn mouse(&mut self, global: u32) -> Option<&mut Mouse> {
        self.seat(global)?.mouse.as_mut()
    }

    /// Notes that the pointer of the seat `global` is over no window anymore.
    /// The window hears of no release then, so what is held ends.
    fn leave(&mut self, global: u32) {
        self.end_gesture(global, GesturePhase::Cancelled);
        let Some(mouse) = self.mouse(global) else {
            return;
        };
        let held = !mouse.pressed.is_empty();
        mouse.pressed.clear();
        mouse.scrolled = Scrolled::default();
        let Some(key) = mouse.over.take() else {
            return;
        };
        if held {
            let pointer = Pointer::MOUSE;
            self.hear(key, InputEvent::PointerCancelled { pointer });
        }
        self.hear(key, InputEvent::pointer_left());
    }

    /// Reports what the pointer of the seat `global` scrolled in this frame.
    fn end_frame(&mut self, global: u32) {
        let Some(mouse) = self.mouse(global) else {
            return;
        };
        let delta = std::mem::take(&mut mouse.scrolled).delta();
        if let (Some(key), Some(delta)) = (mouse.over, delta) {
            self.hear(key, InputEvent::Wheel { delta });
        }
    }
}

impl Mouse {
    /// Shows the cursor of `window`, or none if it hides or the pointer is locked there.
    pub(super) fn show(&mut self, window: &Shown) {
        let holds = |lock: &PointerLock| lock.holds && self.over == Some(lock.window);
        let locked = self.lock.as_ref().is_some_and(holds);
        let cursor = window.cursor().filter(|_| !locked);
        let entered = self.entered;
        let pointer = &self.pointer;
        self.face.show(window, cursor, entered, |surface, x, y| {
            pointer.set_cursor(entered, surface, x, y);
        });
    }
}

impl Shell {
    /// Starts to follow the seat of the global numbered `global`.
    pub(super) fn add_seat(&self, global: u32, version: u32) {
        let version = version.min(SEAT_VERSION);
        let handle: WlSeat = self.registry.bind(global, version, &self.queue, global);
        self.add_text_input(&handle, global);
        let tablets = self.tablets.as_ref();
        let tablets = tablets.map(|all| Tablets::new(all, &handle, &self.queue, global));
        self.seats.borrow_mut().seats.push(Seat {
            global,
            handle,
            mouse: None,
            screen: None,
            tablets,
            keyboard: None,
        });
    }
}

/// Returns the button that Linux numbers `code`.
pub(super) fn button(code: u32) -> PointerButton {
    match code {
        0x110 => PointerButton::Primary,
        0x111 => PointerButton::Secondary,
        0x112 => PointerButton::Middle,
        0x113 | 0x116 => PointerButton::Back,
        0x114 | 0x115 => PointerButton::Forward,
        other => PointerButton::Other(other as u16),
    }
}

/// Returns where `x` and `y` of a surface are on its window, on which the surface has
/// this `corner`.
pub(super) fn point_on(corner: (i32, i32), x: f64, y: f64) -> Point {
    point(x + f64::from(corner.0), y + f64::from(corner.1))
}

pub(super) fn point(x: f64, y: f64) -> Point {
    Point {
        x: x as f32,
        y: y as f32,
    }
}

impl Dispatch<WlSeat, u32> for State {
    fn event(
        state: &mut Self,
        handle: &WlSeat,
        event: wl_seat::Event,
        global: &u32,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        else {
            return;
        };
        let types = has.contains(Capability::Keyboard);
        let touches = has.contains(Capability::Touch);
        let has = has.contains(Capability::Pointer);
        let mut seats = state.0.seats.borrow_mut();
        let data = state.0.data.as_ref();
        if !has {
            seats.leave(*global);
            data.inspect(|data| data.lose_pointer(*global));
        }
        if !types {
            seats.unfocus(*global);
            data.inspect(|data| data.lose_keyboard(*global));
        }
        if !touches {
            seats.cancel_fingers(*global);
        }
        let Some(seat) = seats.seat(*global) else {
            return;
        };
        if !touches {
            seat.screen = None;
        } else if seat.screen.is_none() {
            seat.screen = Some(Screen::new(handle.get_touch(queue, *global)));
        }
        if !types {
            seat.keyboard = None;
        } else if seat.keyboard.is_none() {
            seat.keyboard = Some(Keyboard::new(handle.get_keyboard(queue, *global), handle));
        }
        if !has {
            seat.mouse = None;
        } else if seat.mouse.is_none() {
            let pointer = handle.get_pointer(queue, *global);
            let shapes = state.0.shapes.as_ref();
            let gestures = state.0.gestures.as_ref();
            seat.mouse = Some(Mouse {
                gestures: gestures.map(|all| Gestures::new(all, &pointer, queue, *global)),
                face: Face::new(shapes.map(|all| all.get_pointer(&pointer, queue, ()))),
                pointer,
                lock: None,
                over: None,
                entered: 0,
                position: Point::default(),
                part: None,
                pressed: Vec::new(),
                scrolled: Scrolled::default(),
            });
        }
    }
}

impl Dispatch<WlPointer, u32> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let shell = &state.0;
        let mut seats = shell.seats.borrow_mut();
        let seats = &mut *seats;
        let mut each = seats.seats.iter_mut();
        let Some(seat) = each.find(|seat| seat.global == *global) else {
            return;
        };
        let mouse = seat.mouse.as_mut();
        let Some(mouse) = mouse.filter(|mouse| mouse.pointer == *pointer) else {
            return;
        };
        if let Some(data) = &shell.data {
            data.hear_pointer(*global, &event);
        }
        let framed = pointer.version() >= wl_pointer::EVT_FRAME_SINCE;
        let press;
        let input = match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                let under = shell.under(&surface);
                mouse.over = under.map(|(key, _)| key);
                mouse.part = shell.owner(&surface).is_none().then_some(surface);
                mouse.entered = serial;
                let corner = under.map(|(_, corner)| corner).unwrap_or_default();
                mouse.position = point_on(corner, surface_x, surface_y);
                let (over, position) = (mouse.over, mouse.position);
                if let Some((key, window)) = over.and_then(|key| Some((key, shell.window(key)?))) {
                    mouse.show(&window);
                    seats.follow_pointer_lock(key, &window);
                }
                return over.into_iter().for_each(|key| {
                    seats.hear(key, InputEvent::pointer_moved(position));
                });
            }
            wl_pointer::Event::Leave { .. } => return seats.leave(*global),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                let under = mouse.part.as_ref().and_then(|part| shell.under(part));
                let corner = under.map(|(_, corner)| corner).unwrap_or_default();
                mouse.position = point_on(corner, surface_x, surface_y);
                press = mouse.pressed.last().map(|(_, press)| press.clone());
                InputEvent::pointer_moved(mouse.position)
            }
            wl_pointer::Event::Button {
                serial,
                button: code,
                state: WEnum::Value(state),
                ..
            } => {
                if state == ButtonState::Pressed {
                    let new = Press::new(&seat.handle, serial);
                    mouse.pressed.push((code, new.clone()));
                    press = Some(new);
                    InputEvent::pointer_down(mouse.position, button(code))
                } else {
                    let mut each = mouse.pressed.iter();
                    let at = each.position(|(pressed, _)| *pressed == code);
                    press = at.map(|at| mouse.pressed.remove(at).1);
                    InputEvent::pointer_up(mouse.position, button(code))
                }
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => {
                *along(&mut mouse.scrolled.pixels, axis) += value as f32;
                if !framed {
                    seats.end_frame(*global);
                }
                return;
            }
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(axis),
                discrete,
            } => {
                *along(&mut mouse.scrolled.notches, axis) += discrete as f32;
                return;
            }
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(axis),
                value120,
            } => {
                *along(&mut mouse.scrolled.notches, axis) += value120 as f32 / NOTCH_STEPS;
                return;
            }
            wl_pointer::Event::Frame => return seats.end_frame(*global),
            _ => return,
        };
        if let Some(key) = mouse.over {
            seats.hear_pressed(key, input, press);
        }
    }
}

/// Returns the part of `way` along `axis`.
fn along(way: &mut Point, axis: Axis) -> &mut f32 {
    if axis == Axis::HorizontalScroll {
        &mut way.x
    } else {
        &mut way.y
    }
}
