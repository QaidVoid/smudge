//! The mouse and the touchpad of each seat.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::geometry::Point;
use smudge_core::input::{GesturePhase, InputEvent, Pointer, PointerButton};
use smudge_core::window::{Cursor, ResizeEdge};
use wayland_client::protocol::wl_pointer::{self, Axis, ButtonState, WlPointer};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    self, Shape, WpCursorShapeDeviceV1,
};

use super::gestures::Gestures;
use super::keyboard::Keyboard;
use super::lock::Answer;
use super::pointer_lock::PointerLock;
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
}

impl Press {
    /// Describes the press that the compositor told with `serial` on `seat`.
    pub(super) fn new(seat: &WlSeat, serial: u32) -> Press {
        Press {
            seat: seat.clone(),
            serial,
            used: Rc::default(),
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
    /// Missing while the seat has none.
    pub(super) keyboard: Option<Keyboard>,
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.mouse = None;
        self.screen = None;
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
    /// What shows a cursor by its name, from a compositor that can.
    shapes: Option<WpCursorShapeDeviceV1>,
    /// What shows a picture of the cursor otherwise.
    picture: Option<WlSurface>,
    /// The window under it.
    pub(super) over: Option<u64>,
    /// The serial of the event that put it there.
    entered: u32,
    position: Point,
    /// The buttons that are down, in the order they went down, each with its
    /// press.
    pressed: Vec<(u32, Press)>,
    scrolled: Scrolled,
}

impl Drop for Mouse {
    fn drop(&mut self) {
        self.lock = None;
        self.gestures = None;
        if let Some(shapes) = &self.shapes {
            shapes.destroy();
        }
        if let Some(picture) = &self.picture {
            picture.destroy();
        }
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
    /// The number that the app knows the last finger by, of all seats.
    pub(super) last_finger: u64,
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
            self.unfocus(global);
            self.hear_said(Said::TextInput(global, text_input::Said::Gone));
            self.seats.remove(at);
        }
    }

    /// Takes the pointers, the keyboards and the fingers from the windows that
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
        }
    }

    /// Shows the cursor of `window`, whose name is `key`, for every pointer over
    /// it.
    pub(super) fn show_cursor(&mut self, key: u64, window: &Shown) {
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
    /// Without names and without a theme the compositor decides what shows, and
    /// nothing hides, because no picture could bring the cursor back.
    pub(super) fn show(&mut self, window: &Shown) {
        let shell = &*window.shell;
        let holds = |lock: &PointerLock| lock.holds && self.over == Some(lock.window);
        let locked = self.lock.as_ref().is_some_and(holds);
        let cursor = window.cursor().filter(|_| !locked);
        if let Some(shapes) = &self.shapes {
            return match cursor {
                Some(cursor) => shapes.set_shape(self.entered, shape(cursor)),
                None => self.pointer.set_cursor(self.entered, None, 0, 0),
            };
        }
        let mut theme = shell.theme.borrow_mut();
        let picture = theme.picture(shell, cursor.unwrap_or_default(), window.cursor_scale());
        let Some(picture) = picture else {
            return;
        };
        if cursor.is_none() {
            return self.pointer.set_cursor(self.entered, None, 0, 0);
        }
        let surface = self
            .picture
            .get_or_insert_with(|| shell.compositor.create_surface(&shell.queue, 0));
        let tip = |pixel: u32| (pixel / picture.scale) as i32;
        let (width, height) = (picture.size.0 as i32, picture.size.1 as i32);
        surface.set_buffer_scale(picture.scale as i32);
        surface.attach(Some(&picture.buffer), 0, 0);
        surface.damage_buffer(0, 0, width, height);
        surface.commit();
        let (x, y) = (tip(picture.tip.0), tip(picture.tip.1));
        self.pointer.set_cursor(self.entered, Some(surface), x, y);
    }
}

impl Shell {
    /// Starts to follow the seat of the global numbered `global`.
    pub(super) fn add_seat(&self, global: u32, version: u32) {
        let version = version.min(SEAT_VERSION);
        let handle: WlSeat = self.registry.bind(global, version, &self.queue, global);
        self.add_text_input(&handle, global);
        self.seats.borrow_mut().seats.push(Seat {
            global,
            handle,
            mouse: None,
            screen: None,
            keyboard: None,
        });
    }
}

/// Returns the button that Linux numbers `code`.
fn button(code: u32) -> PointerButton {
    match code {
        0x110 => PointerButton::Primary,
        0x111 => PointerButton::Secondary,
        0x112 => PointerButton::Middle,
        0x113 | 0x116 => PointerButton::Back,
        0x114 | 0x115 => PointerButton::Forward,
        other => PointerButton::Other(other as u16),
    }
}

/// Returns the name of `cursor`.
fn shape(cursor: Cursor) -> Shape {
    match cursor {
        Cursor::Pointer => Shape::Pointer,
        Cursor::Text => Shape::Text,
        Cursor::ColumnResize => Shape::ColResize,
        Cursor::RowResize => Shape::RowResize,
        Cursor::Resize(edge) => match edge {
            ResizeEdge::North => Shape::NResize,
            ResizeEdge::South => Shape::SResize,
            ResizeEdge::East => Shape::EResize,
            ResizeEdge::West => Shape::WResize,
            ResizeEdge::NorthEast => Shape::NeResize,
            ResizeEdge::NorthWest => Shape::NwResize,
            ResizeEdge::SouthEast => Shape::SeResize,
            ResizeEdge::SouthWest => Shape::SwResize,
        },
        _ => Shape::Default,
    }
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
        if !has {
            seats.leave(*global);
        }
        if !types {
            seats.unfocus(*global);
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
                shapes: shapes.map(|all| all.get_pointer(&pointer, queue, ())),
                picture: None,
                pointer,
                lock: None,
                over: None,
                entered: 0,
                position: Point::default(),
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
        let framed = pointer.version() >= wl_pointer::EVT_FRAME_SINCE;
        let press;
        let input = match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                mouse.over = shell.owner(&surface);
                mouse.entered = serial;
                mouse.position = point(surface_x, surface_y);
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
                mouse.position = point(surface_x, surface_y);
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

impl Dispatch<WpCursorShapeDeviceV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &WpCursorShapeDeviceV1,
        _: wp_cursor_shape_device_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
