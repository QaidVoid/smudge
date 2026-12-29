//! The pointer: what it is over, and what its buttons belong to.

use smithay::backend::input::ButtonState;
use smithay::desktop::PopupKind;
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Size};
use smudge::commands::SurfaceId;
use smudge::core::geometry::Point as AppPoint;
use smudge::core::input::{InputEvent, Pointer, PointerButton};

use crate::Compositor;
use crate::layers::{ABOVE, BELOW};
use crate::windows::{Pull, surface_in};

/// The code of the left mouse button.
pub const LEFT_BUTTON: u32 = 0x110;

/// The code of the right mouse button.
pub const RIGHT_BUTTON: u32 = 0x111;

/// What is under the pointer. Hovering, a press, and the window that a press
/// raises all follow from it.
#[derive(Clone, PartialEq)]
pub enum Target {
    /// The window menu or the launcher.
    Menu(SurfaceId),
    /// The panel.
    Panel(SurfaceId),
    /// The title bar of a window.
    Bar(SurfaceId),
    /// An edge of the window with this title bar.
    Edge(SurfaceId, Pull),
    /// A surface of a client, and where it is. The title bar is that of its
    /// window, which a layer surface does not have.
    Client(Option<SurfaceId>, WlSurface, Point<f64, Logical>),
}

/// What the buttons belong to, from the first that goes down until the last
/// comes up.
///
/// A press, the moves after it and its release all go to one surface, wherever
/// the pointer is meanwhile. Once that surface is gone, nothing hears of the
/// rest. The one exception is [`Popup`](Hold::Popup), where the client asks for
/// it with the serial of this press. A popup that answers a key leaves a held
/// press where it is.
///
/// When the screen loses the mouse, the press ends. A client hears of a release,
/// because Wayland has nothing else for it. A title bar or the menu hears that
/// the press is cancelled, so that it takes it for no click.
///
/// [`pointer_moved`](Compositor::pointer_moved),
/// [`pointer_button`](Compositor::pointer_button) and
/// [`release_buttons`](Compositor::release_buttons) are the only places that
/// decide by this who hears of the pointer.
pub enum Hold {
    /// A title bar or the menu, which the pointer pressed at this place of the
    /// output.
    Drawn(SurfaceId, Point<f64, Logical>),
    /// A surface of a client, and where it was when the pointer pressed it.
    Client(WlSurface, Point<f64, Logical>),
    /// The press that opened a popup, which took the pointer over. The client
    /// named the serial of the press for it. Each surface of the client hears
    /// of the pointer while that is over it, so that the press can end on a
    /// choice. The next press belongs to one surface again.
    Popup,
    /// The window follows the pointer, and did so up to this place.
    Move(SurfaceId, Point<f64, Logical>),
    /// What is dragged from one program to another goes along with the pointer.
    /// Whatever is below that hears of the drag, and of nothing else.
    Drag,
    /// An edge follows the pointer from the place and the size it had.
    Resize(SurfaceId, Pull, Point<f64, Logical>, Size<i32, Logical>),
    /// Nothing that hears of them.
    Nothing,
}

impl Target {
    /// The title bar of the window that this belongs to.
    fn window(&self) -> Option<SurfaceId> {
        match self {
            Target::Menu(_) | Target::Panel(_) => None,
            Target::Bar(bar) | Target::Edge(bar, _) => Some(*bar),
            Target::Client(bar, ..) => *bar,
        }
    }

    /// The surface of the app, if this is one.
    pub fn drawn(&self) -> Option<SurfaceId> {
        match self {
            Target::Menu(drawn) | Target::Panel(drawn) | Target::Bar(drawn) => Some(*drawn),
            Target::Edge(..) | Target::Client(..) => None,
        }
    }
}

impl Hold {
    /// Whether the pointer moves or resizes the window with a title bar.
    pub fn grabs(&self, bar: SurfaceId) -> bool {
        match self {
            Hold::Move(grabbed, _) | Hold::Resize(grabbed, ..) => *grabbed == bar,
            Hold::Drawn(..) | Hold::Client(..) | Hold::Popup | Hold::Drag | Hold::Nothing => false,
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
            None | Some(Hold::Popup) => self.update_hover(true),
            Some(Hold::Drag) => self.drag_moved(),
            Some(Hold::Drawn(surface, _)) => self.move_on(*surface),
            Some(Hold::Client(..)) => self.move_on_client(self.held()),
            Some(Hold::Move(..) | Hold::Resize(..)) => self.pull_window(),
            Some(Hold::Nothing) => {}
        }
        self.screen.changed |= self.cursor_picture().is_some();
    }

    /// Presses or releases a button of the pointer. What the first button went
    /// down on hears of all of them until the last one comes up. The release of
    /// a button that is not down does nothing.
    pub fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        self.pointer_time = time;
        let pressed = state == ButtonState::Pressed;
        if !pressed && !self.buttons.contains(&button) {
            return;
        }
        if pressed {
            self.clicks.clear();
        }
        match (&self.hold, &self.over) {
            (None, _) if pressed => {
                self.update_hover(false);
                self.hold = Some(self.press(button));
            }
            (Some(Hold::Popup), Some(Target::Client(_, surface, place)))
                if pressed && self.is_of_popup(self.over.as_ref()) =>
            {
                self.hold = Some(Hold::Client(surface.clone(), *place));
            }
            (Some(Hold::Popup), _) if pressed => self.end_popup_grab(),
            _ => {}
        }
        self.buttons.retain(|held| *held != button);
        if pressed {
            self.buttons.push(button);
        }
        match &self.hold {
            Some(Hold::Drawn(surface, _)) => self.button_on(*surface, button, pressed),
            Some(Hold::Client(..) | Hold::Popup | Hold::Nothing) => {
                self.button_on_client(button, state);
            }
            Some(Hold::Move(..) | Hold::Resize(..)) if !pressed && button == LEFT_BUTTON => {
                self.end_grab();
            }
            Some(Hold::Drag) if self.buttons.is_empty() => self.drop_drag(),
            _ => {}
        }
        if self.buttons.is_empty() {
            self.hold = None;
            self.update_hover(true);
        }
    }

    /// Whether a button is down.
    pub fn is_pressed(&self) -> bool {
        !self.buttons.is_empty()
    }

    /// Lets go of every button that is down. The screen calls it when it cannot
    /// say any more whether they are, for example because another program has
    /// the mouse now. A press on a title bar or the menu ends without a click,
    /// and a drag without a drop.
    pub fn release_buttons(&mut self, time: u32) {
        self.cancel_drag();
        if let Some(Hold::Drawn(surface, _)) = self.hold {
            self.hold = Some(Hold::Nothing);
            let pointer = Pointer::MOUSE;
            self.tell(surface, InputEvent::PointerCancelled { pointer });
        }
        for button in self.buttons.clone() {
            self.pointer_button(button, ButtonState::Released, time);
        }
    }

    /// Scrolls the client below the pointer.
    pub fn pointer_scrolled(&mut self, turn: AxisFrame) {
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.axis(self, turn);
            pointer.frame(self);
        }
    }

    /// Finds what is at a place, from the top down. The strip around a window
    /// comes before the shadow of its client, which may take input too.
    pub fn under(&self, location: Point<f64, Logical>) -> Option<Target> {
        if let Some(menu) = &self.menu
            && Rectangle::new(menu.place, menu.drawn.size())
                .to_f64()
                .contains(location)
        {
            return Some(Target::Menu(menu.drawn.id()));
        }
        let of_layer = |(surface, place)| Target::Client(None, surface, place);
        let mut popups = self.layers.popups().into_iter();
        let in_popup =
            |(popup, origin): (PopupKind, _)| surface_in(popup.wl_surface(), origin, location);
        if let Some(found) = popups.find_map(in_popup) {
            return Some(of_layer(found));
        }
        if let Some(found) = self.layer_under(ABOVE, location) {
            return Some(of_layer(found));
        }
        if let Some(panel) = &self.panel
            && Rectangle::new(self.panel_place(), panel.drawn.size())
                .to_f64()
                .contains(location)
        {
            return Some(Target::Panel(panel.drawn.id()));
        }
        let mut shown = self.windows.iter().rev().filter(|framed| framed.is_mapped);
        let of_window = shown.find_map(|framed| {
            let bar = framed.bar.id();
            if let Some((surface, place)) = framed.popup_under(location) {
                return Some(Target::Client(Some(bar), surface, place));
            }
            if framed.bar_area().to_f64().contains(location) {
                return Some(Target::Bar(bar));
            }
            if !framed.content_area().to_f64().contains(location)
                && let Some(pull) = framed.edge_at(location)
            {
                return Some(Target::Edge(bar, pull));
            }
            let (surface, place) = framed.surface_under(location)?;
            Some(Target::Client(Some(bar), surface, place))
        });
        of_window.or_else(|| self.layer_under(BELOW, location).map(of_layer))
    }

    /// Lets what is under the pointer know of it, unless buttons hold it
    /// elsewhere. Without a motion only a new target hears of it.
    pub fn update_hover(&mut self, moved: bool) {
        if matches!(self.hold, Some(Hold::Drag)) && self.under(self.pointer) != self.over {
            return self.drag_moved();
        }
        if !matches!(self.hold, None | Some(Hold::Popup)) {
            return;
        }
        let target = self.under(self.pointer);
        if target == self.over && !moved {
            return;
        }
        let left = std::mem::replace(&mut self.over, target.clone());
        let drawn = target.as_ref().and_then(Target::drawn);
        if let Some(left) = left.as_ref().and_then(Target::drawn)
            && drawn.is_none()
        {
            self.tell(left, InputEvent::pointer_left());
        }
        if let Some(drawn) = drawn {
            self.move_on(drawn);
        }
        self.move_on_client(match target {
            Some(Target::Client(_, surface, place)) => Some((surface, place)),
            _ => None,
        });
    }

    /// Decides what a press belongs to, and raises the window it is on. While
    /// a popup has the keyboard, the windows of its client stay in their order.
    fn press(&mut self, button: u32) -> Hold {
        let is_of_popup = self.is_of_popup(self.over.as_ref());
        if !is_of_popup {
            self.end_popup_grab();
            self.give_keys();
        }
        let target = self.over.clone();
        if !matches!(target, Some(Target::Menu(_))) {
            self.close_menu();
            self.press_layer(match &target {
                Some(Target::Client(_, surface, _)) => Some(surface),
                _ => None,
            });
        }
        if let Some(bar) = target.as_ref().and_then(Target::window)
            && !is_of_popup
        {
            self.raise(bar);
        }
        match target {
            Some(Target::Menu(drawn) | Target::Panel(drawn) | Target::Bar(drawn)) => {
                Hold::Drawn(drawn, self.pointer)
            }
            Some(Target::Client(_, surface, place)) => Hold::Client(surface, place),
            Some(Target::Edge(bar, pull)) if button == LEFT_BUTTON => {
                let from = self.pointer;
                let size = self.window_mut(bar).map(|one| one.start_resize(pull));
                size.map_or(Hold::Nothing, |size| Hold::Resize(bar, pull, from, size))
            }
            Some(Target::Edge(..)) | None => Hold::Nothing,
        }
    }

    /// Lets a window follow the pointer after a drag began on its title. The
    /// press ends for the bar, because the compositor keeps the rest of it. A
    /// maximized window stays where it is.
    pub fn start_move(&mut self, bar: SurfaceId) {
        let Some(Hold::Drawn(held, pressed_at)) = self.hold else {
            return;
        };
        let framed = self.window(bar);
        if held == bar && framed.is_some_and(|framed| !framed.is_maximizing()) {
            self.hold = Some(Hold::Move(bar, pressed_at));
            let pointer = Pointer::MOUSE;
            self.tell(bar, InputEvent::PointerCancelled { pointer });
            self.pull_window();
        }
    }

    /// Moves or resizes the grabbed window to where the pointer is.
    fn pull_window(&mut self) {
        match self.hold {
            Some(Hold::Move(bar, from)) => {
                let moved = (self.pointer - from).to_i32_round();
                self.hold = Some(Hold::Move(bar, from + moved.to_f64()));
                if let Some(framed) = self.window_mut(bar) {
                    framed.move_by(moved);
                    self.screen.changed = true;
                    self.report(bar);
                }
            }
            Some(Hold::Resize(bar, pull, from, size)) => {
                let moved = (self.pointer - from).to_i32_round();
                if let Some(framed) = self.window(bar) {
                    framed.resize(pull, size, moved);
                }
            }
            _ => {}
        }
    }

    /// Lets go of the grabbed window.
    fn end_grab(&mut self) {
        if let Some(Hold::Resize(bar, ..)) = self.hold.replace(Hold::Nothing)
            && let Some(framed) = self.window_mut(bar)
        {
            framed.end_resize();
        }
    }

    /// Hands an event to a title bar or the menu, and does what it asks for.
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
        let button = match button {
            LEFT_BUTTON => PointerButton::Primary,
            RIGHT_BUTTON => PointerButton::Secondary,
            _ => return,
        };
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

    /// Returns where the pointer is on a title bar or the menu.
    pub fn place_on(&self, surface: SurfaceId) -> AppPoint {
        let menu = self.menu.as_ref().filter(|menu| menu.drawn.id() == surface);
        let panel = self.panel.as_ref();
        let corner = match menu {
            Some(menu) => Some(menu.place),
            None if panel.is_some_and(|panel| panel.drawn.id() == surface) => {
                Some(self.panel_place())
            }
            None => self.window(surface).map(|framed| framed.location),
        };
        let corner = corner.unwrap_or_default();
        let place = self.pointer - corner.to_f64();
        AppPoint {
            x: place.x as f32,
            y: place.y as f32,
        }
    }

    /// The surface of a client that was pressed, and where it was then. There
    /// is none once the surface is gone.
    fn held(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        let Some(Hold::Client(surface, pressed_at)) = &self.hold else {
            return None;
        };
        surface.is_alive().then(|| (surface.clone(), *pressed_at))
    }

    /// Lets go of what the popups held, after they closed. A press on another
    /// surface of their client still belongs to that one.
    pub fn release_from_popups(&mut self) {
        let is_over = match &self.hold {
            Some(Hold::Popup) => true,
            Some(Hold::Client(surface, _)) => self.place_of(surface).is_none(),
            _ => false,
        };
        if is_over {
            self.hold = Some(Hold::Nothing);
        }
        self.move_on_client(self.held());
    }

    /// Returns how far the surface that holds the pointer moved since the
    /// press.
    fn moved_since_press(&self) -> Point<f64, Logical> {
        let Some(Hold::Client(surface, pressed_at)) = &self.hold else {
            return Point::default();
        };
        let place = self.place_of(surface);
        place.map_or_else(Point::default, |place| place - *pressed_at)
    }

    /// Sends the pointer to a surface of a client, or to none. The seat takes a
    /// surface that was pressed for being where it was then, so the place
    /// follows how the surface moved.
    pub fn move_on_client(&mut self, focus: Option<(WlSurface, Point<f64, Logical>)>) {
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

    pub fn button_on_client(&mut self, button: u32, state: ButtonState) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        let focus = pointer.current_focus();
        self.clicks.extend(focus.map(|client| (serial, client)));
        let event = ButtonEvent {
            button,
            state,
            serial,
            time: self.pointer_time,
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }
}
