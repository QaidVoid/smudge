//! The pointer: what it is over, and what its buttons belong to.

use smithay::backend::input::ButtonState;
use smithay::input::pointer::{ButtonEvent, MotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smudge::commands::SurfaceId;
use smudge::core::geometry::Point as AppPoint;
use smudge::core::input::{InputEvent, Pointer, PointerButton};

use crate::Compositor;

/// The code of the left mouse button.
pub const LEFT_BUTTON: u32 = 0x110;

/// What is under the pointer. Hovering, a press, and the window that a press
/// raises all follow from it.
#[derive(Clone, PartialEq)]
pub enum Target {
    /// The title bar of a window.
    Bar(SurfaceId),
    /// A surface in the window with this title bar, and where the surface is.
    Client(SurfaceId, WlSurface, Point<f64, Logical>),
}

/// What the buttons belong to, from the first that goes down until the last
/// comes up. It stays the same when a window closes in between.
pub enum Hold {
    /// A title bar, which the pointer pressed at this place of the output.
    Bar(SurfaceId, Point<f64, Logical>),
    /// A surface in the window with this title bar, and where the surface was
    /// when the pointer pressed it.
    Client(SurfaceId, WlSurface, Point<f64, Logical>),
    /// The window follows the pointer, which holds it at this place.
    Move(SurfaceId, Point<f64, Logical>),
    /// Nothing that hears of them.
    Nothing,
}

impl Target {
    /// The title bar of the window that this belongs to.
    fn window(&self) -> SurfaceId {
        match self {
            Target::Bar(bar) | Target::Client(bar, ..) => *bar,
        }
    }

    /// The title bar, if this is one.
    fn bar(&self) -> Option<SurfaceId> {
        match self {
            Target::Bar(bar) => Some(*bar),
            Target::Client(..) => None,
        }
    }
}

impl Compositor {
    /// Moves the pointer to a place on the output, at a time in milliseconds
    /// of the input device's clock.
    pub fn pointer_moved(&mut self, location: Point<f64, Logical>, time: u32) {
        self.pointer = location;
        self.pointer_time = time;
        match &self.hold {
            None => self.update_hover(true),
            Some(Hold::Bar(surface, _)) => self.move_on(*surface),
            Some(Hold::Client(..)) => self.move_on_client(None),
            Some(Hold::Move(..)) => self.pull_window(),
            Some(Hold::Nothing) => {}
        }
    }

    /// Presses or releases a button of the pointer. What the first button went
    /// down on hears of all of them until the last one comes up.
    pub fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        self.pointer_time = time;
        let pressed = state == ButtonState::Pressed;
        if pressed && self.hold.is_none() {
            self.update_hover(false);
            self.hold = Some(self.press());
        }
        self.buttons.retain(|held| *held != button);
        if pressed {
            self.buttons.push(button);
        }
        match &self.hold {
            Some(Hold::Bar(surface, _)) => self.button_on(*surface, button, pressed),
            Some(Hold::Client(..)) => self.button_on_client(button, state),
            Some(Hold::Move(..)) if !pressed && button == LEFT_BUTTON => {
                self.hold = Some(Hold::Nothing);
            }
            _ => {}
        }
        if self.buttons.is_empty() {
            self.hold = None;
            self.update_hover(true);
        }
    }

    /// Finds what is at a place, from the top down.
    fn under(&self, location: Point<f64, Logical>) -> Option<Target> {
        let mut shown = self.windows.iter().rev().filter(|framed| framed.is_mapped);
        shown.find_map(|framed| {
            let bar = framed.bar.id();
            if framed.bar_area().to_f64().contains(location) {
                return Some(Target::Bar(bar));
            }
            let (surface, place) = framed.surface_under(location)?;
            Some(Target::Client(bar, surface, place))
        })
    }

    /// Lets what is under the pointer know of it, unless buttons hold it
    /// elsewhere. Without a motion only a new target hears of it.
    pub fn update_hover(&mut self, moved: bool) {
        if self.hold.is_some() {
            return;
        }
        let target = self.under(self.pointer);
        if target == self.over && !moved {
            return;
        }
        let left = std::mem::replace(&mut self.over, target.clone());
        let bar = target.as_ref().and_then(Target::bar);
        if let Some(left) = left.as_ref().and_then(Target::bar)
            && bar != Some(left)
        {
            let pointer = Pointer::MOUSE;
            self.tell(left, InputEvent::PointerLeft { pointer });
        }
        if let Some(bar) = bar {
            self.move_on(bar);
        }
        self.move_on_client(match target {
            Some(Target::Client(_, surface, place)) => Some((surface, place)),
            _ => None,
        });
    }

    /// Decides what a press belongs to, and raises the window it is on.
    fn press(&mut self) -> Hold {
        let target = self.over.clone();
        if let Some(target) = &target {
            self.raise(target.window());
        }
        match target {
            Some(Target::Bar(bar)) => Hold::Bar(bar, self.pointer),
            Some(Target::Client(bar, surface, place)) => Hold::Client(bar, surface, place),
            None => Hold::Nothing,
        }
    }

    /// Lets a window follow the pointer after a press on its title. The press
    /// ends for the bar, because the compositor keeps the rest of it.
    pub fn start_move(&mut self, bar: SurfaceId) {
        let Some(Hold::Bar(held, pressed_at)) = self.hold else {
            return;
        };
        if let Some(framed) = self.window(bar).filter(|_| held == bar) {
            self.hold = Some(Hold::Move(bar, pressed_at - framed.location.to_f64()));
            let pointer = Pointer::MOUSE;
            self.tell(bar, InputEvent::PointerCancelled { pointer });
            self.pull_window();
        }
    }

    /// Moves the grabbed window to where the pointer is.
    fn pull_window(&mut self) {
        if let Some(Hold::Move(bar, held_at)) = self.hold {
            let location = (self.pointer - held_at).to_i32_round();
            if let Some(framed) = self.window_mut(bar) {
                framed.location = location;
                self.screen.changed = true;
            }
        }
    }

    /// Hands an event to a title bar, and does what it asks for.
    pub fn tell(&mut self, surface: SurfaceId, event: InputEvent) {
        self.bars.app.handle_event(surface, event);
        self.answer_requests();
    }

    fn move_on(&mut self, surface: SurfaceId) {
        let position = self.place_on(surface);
        let pointer = Pointer::MOUSE;
        self.tell(surface, InputEvent::PointerMoved { position, pointer });
    }

    fn button_on(&mut self, surface: SurfaceId, button: u32, pressed: bool) {
        if button != LEFT_BUTTON {
            return;
        }
        let button = PointerButton::Primary;
        let position = self.place_on(surface);
        let pointer = Pointer::MOUSE;
        let event = match pressed {
            true => InputEvent::PointerDown {
                position,
                button,
                pointer,
            },
            false => InputEvent::PointerUp {
                position,
                button,
                pointer,
            },
        };
        self.tell(surface, event);
    }

    /// Returns where the pointer is on a title bar.
    fn place_on(&self, bar: SurfaceId) -> AppPoint {
        let corner = self.window(bar).map(|framed| framed.location);
        let corner = corner.unwrap_or_default();
        let place = self.pointer - corner.to_f64();
        AppPoint {
            x: place.x as f32,
            y: place.y as f32,
        }
    }

    /// Returns how far the surface that holds the pointer moved since the
    /// press.
    fn moved_since_press(&self) -> Point<f64, Logical> {
        let Some(Hold::Client(bar, surface, pressed_at)) = &self.hold else {
            return Point::default();
        };
        let framed = self.window(*bar);
        let place = framed.and_then(|framed| framed.place_of(surface));
        place.map_or_else(Point::default, |place| place - *pressed_at)
    }

    /// Sends the pointer to a surface of a client, or to none. While a client
    /// holds the pointer, the seat keeps it on the surface that was pressed
    /// and takes that for being where it was then, so the place follows how
    /// the surface moved.
    fn move_on_client(&mut self, focus: Option<(WlSurface, Point<f64, Logical>)>) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let event = MotionEvent {
            location: self.pointer - self.moved_since_press(),
            serial: SERIAL_COUNTER.next_serial(),
            time: self.pointer_time,
        };
        pointer.motion(self, focus, &event);
        pointer.frame(self);
    }

    fn button_on_client(&mut self, button: u32, state: ButtonState) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let event = ButtonEvent {
            button,
            state,
            serial: SERIAL_COUNTER.next_serial(),
            time: self.pointer_time,
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }
}
