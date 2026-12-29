//! The pens on the graphics tablets of each seat.
//!
//! The compositor tells what a tool does in parts, and a frame says that they
//! belong together. So a tool keeps them until then, and a window hears of one move
//! and of the button that changed after it.

use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId, PointerKind};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, event_created_child};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::ZwpTabletManagerV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_group_v2::{
    self, ZwpTabletPadGroupV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_v2::{self, ZwpTabletPadV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::{self, ZwpTabletSeatV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::{
    self, ButtonState, Capability, Type, ZwpTabletToolV2,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_v2::{self, ZwpTabletV2};

use super::State;
use super::cursor::Face;
use super::pointer::{Press, Seats, button, point_on};
use super::touch::Clock;
use super::window::Shown;

/// The pressure of a tool that presses as hard as it can tell.
const FULL: f32 = 65535.0;

/// The graphics tablets of a seat, and the tools that were near them.
pub(super) struct Tablets {
    seat: ZwpTabletSeatV2,
    tablets: Vec<ZwpTabletV2>,
    tools: Vec<Tool>,
}

/// One end of a pen, or another tool of a tablet.
struct Tool {
    object: ZwpTabletToolV2,
    face: Face,
    /// The window it is over, and the tablet that it is near.
    over: Option<(u64, ZwpTabletV2)>,
    /// The serial of the event that put it there.
    entered: u32,
    /// What the app knows it by, with its last pressure and tilt.
    pointer: Pointer,
    position: Point,
    /// The corner of the surface under it on the window.
    corner: (i32, i32),
    /// The buttons that are down, of which the tip is one, in the order they went
    /// down.
    pressed: Vec<(PointerButton, Press)>,
    /// Whether it moved, or pressed or leaned in another way, in this frame.
    moved: bool,
    /// The button that changed in this frame, with the serial if it went down.
    change: Option<(PointerButton, Option<u32>)>,
    clock: Clock,
}

/// The place of a seat and of a tool of it.
type Place = (usize, usize);

impl Drop for Tablets {
    fn drop(&mut self) {
        self.tools.clear();
        for tablet in &self.tablets {
            tablet.destroy();
        }
        self.seat.destroy();
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        self.face = Face::default();
        self.object.destroy();
    }
}

impl Tablets {
    /// Follows the tablets of `seat`, whose global is numbered `global`.
    pub(super) fn new(
        all: &ZwpTabletManagerV2,
        seat: &WlSeat,
        queue: &QueueHandle<State>,
        global: u32,
    ) -> Tablets {
        Tablets {
            seat: all.get_tablet_seat(seat, queue, global),
            tablets: Vec::new(),
            tools: Vec::new(),
        }
    }
}

impl Tool {
    fn is_over(&self, window: u64) -> bool {
        self.over.as_ref().is_some_and(|(over, _)| *over == window)
    }

    /// Returns what tells the app where it is.
    fn place(&self) -> InputEvent {
        InputEvent::PointerMoved {
            position: self.position,
            pointer: self.pointer,
        }
    }

    /// Shows the cursor of `window`, which it is over.
    fn show(&mut self, window: &Shown) {
        let (object, entered) = (&self.object, self.entered);
        self.face
            .show(window, window.cursor(), entered, |surface, x, y| {
                object.set_cursor(entered, surface, x, y);
            });
    }

    /// Notes that `button` changed in this frame, and returns the window that hears of
    /// it with the press. A button that is down already goes down no second time, and
    /// one that is up comes up no second time.
    fn turn(
        &mut self,
        seat: &WlSeat,
        button: PointerButton,
        serial: Option<u32>,
    ) -> Option<(InputEvent, Press)> {
        let (position, pointer) = (self.position, self.pointer);
        let at = self.pressed.iter().position(|(held, _)| *held == button);
        match (serial, at) {
            (Some(serial), None) => {
                let press = Press {
                    by_pen: Some(button),
                    ..Press::new(seat, serial)
                };
                self.pressed.push((button, press.clone()));
                let input = InputEvent::PointerDown {
                    position,
                    button,
                    pointer,
                };
                Some((input, press))
            }
            (None, Some(at)) => {
                let input = InputEvent::PointerUp {
                    position,
                    button,
                    pointer,
                };
                Some((input, self.pressed.remove(at).1))
            }
            _ => None,
        }
    }
}

impl Seats {
    fn tablets(&mut self, global: u32) -> Option<&mut Tablets> {
        self.seat(global)?.tablets.as_mut()
    }

    /// Finds the tool that `is_it`.
    fn place_of(&self, is_it: impl Fn(&Tool) -> bool) -> Option<Place> {
        let mut seats = self.seats.iter().enumerate();
        seats.find_map(|(seat, one)| {
            let mut tools = one.tablets.as_ref()?.tools.iter();
            Some((seat, tools.position(&is_it)?))
        })
    }

    fn tool(&mut self, (seat, tool): Place) -> Option<&mut Tool> {
        self.seats[seat].tablets.as_mut()?.tools.get_mut(tool)
    }

    /// Tells what the tool at `place` did in the frame that ends at `time`, or up to
    /// now without one.
    fn end_pen_frame(&mut self, place: Place, time: Option<u32>) {
        let seat = &mut self.seats[place.0];
        let tools = seat.tablets.as_mut().map(|tablets| &mut tablets.tools);
        let Some(tool) = tools.and_then(|tools| tools.get_mut(place.1)) else {
            return;
        };
        tool.pointer.time = time.map(|time| tool.clock.moment(time));
        let (moved, change) = (std::mem::take(&mut tool.moved), tool.change.take());
        let Some((window, _)) = tool.over else {
            return;
        };
        let held = tool.pressed.last().map(|(_, press)| press.clone());
        let moved = moved.then(|| (tool.place(), held));
        let turned = change.and_then(|(button, serial)| tool.turn(&seat.handle, button, serial));
        let turned = turned.map(|(input, press)| (input, Some(press)));
        for (input, press) in [moved, turned].into_iter().flatten() {
            self.hear_pressed(window, input, press);
        }
    }

    /// Notes that `button` of the tool at `place` went down with `serial`, or up
    /// without one.
    fn turn_pen(&mut self, place: Place, button: PointerButton, serial: Option<u32>) {
        if self.tool(place).is_some_and(|tool| tool.change.is_some()) {
            self.end_pen_frame(place, None);
        }
        if let Some(tool) = self.tool(place) {
            tool.change = Some((button, serial));
        }
    }

    /// Notes that the tool at `place` is over no window anymore. What it still holds
    /// ends without a release.
    fn take_pen(&mut self, place: Place) {
        self.end_pen_frame(place, None);
        let Some(tool) = self.tool(place) else {
            return;
        };
        let pointer = tool.pointer;
        let held = !tool.pressed.is_empty();
        tool.pressed.clear();
        let Some((window, _)) = tool.over.take() else {
            return;
        };
        if held {
            self.hear(window, InputEvent::PointerCancelled { pointer });
        }
        self.hear(window, InputEvent::PointerLeft { pointer });
    }

    /// Takes the pens of the seat `global` from the windows that `loses` names.
    pub(super) fn take_pens(&mut self, global: u32, loses: impl Fn(u64) -> bool) {
        let Some(seat) = self.seats.iter().position(|seat| seat.global == global) else {
            return;
        };
        let mut place = (seat, 0);
        while let Some(tool) = self.tool(place) {
            if tool.over.as_ref().is_some_and(|(over, _)| loses(*over)) {
                self.take_pen(place);
            }
            place.1 += 1;
        }
    }

    /// Returns what tells the window called `window` which pens are over it.
    pub(super) fn pens_over(&self, window: u64) -> impl Iterator<Item = InputEvent> {
        let tablets = self.seats.iter().filter_map(|seat| seat.tablets.as_ref());
        let tools = tablets.flat_map(|tablets| &tablets.tools);
        tools
            .filter(move |tool| tool.is_over(window))
            .map(Tool::place)
    }

    /// Shows the cursor of `window`, whose name is `key`, for every pen over it.
    pub(super) fn show_pens(&mut self, key: u64, window: &Shown) {
        let tablets = self
            .seats
            .iter_mut()
            .filter_map(|seat| seat.tablets.as_mut());
        let tools = tablets.flat_map(|tablets| &mut tablets.tools);
        for tool in tools.filter(|tool| tool.is_over(key)) {
            tool.show(window);
        }
    }
}

impl Dispatch<ZwpTabletSeatV2, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpTabletSeatV2,
        event: zwp_tablet_seat_v2::Event,
        &global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut seats = state.0.seats.borrow_mut();
        let tablets = seats.tablets(global);
        match (event, tablets) {
            (zwp_tablet_seat_v2::Event::TabletAdded { id }, Some(tablets)) => {
                tablets.tablets.push(id);
            }
            (zwp_tablet_seat_v2::Event::TabletAdded { id }, None) => id.destroy(),
            (zwp_tablet_seat_v2::Event::ToolAdded { id }, Some(tablets)) => {
                let shapes = state.0.shapes.as_ref();
                let shapes = shapes.map(|all| all.get_tablet_tool_v2(&id, &state.0.queue, ()));
                tablets.tools.push(Tool {
                    face: Face::new(shapes),
                    object: id,
                    over: None,
                    entered: 0,
                    pointer: Pointer::pen(PointerId(0)),
                    position: Point::default(),
                    corner: (0, 0),
                    pressed: Vec::new(),
                    moved: false,
                    change: None,
                    clock: Clock::default(),
                });
            }
            (zwp_tablet_seat_v2::Event::ToolAdded { id }, None) => id.destroy(),
            _ => {}
        }
    }

    event_created_child!(State, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletV2, ()> for State {
    /// Ends what the pens near a tablet hold that is taken away, because nobody
    /// can lift them from it anymore.
    fn event(
        state: &mut Self,
        tablet: &ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !matches!(event, zwp_tablet_v2::Event::Removed) {
            return;
        }
        let mut seats = state.0.seats.borrow_mut();
        let is_near = |tool: &Tool| tool.over.as_ref().is_some_and(|(_, near)| near == tablet);
        while let Some(place) = seats.place_of(is_near) {
            seats.take_pen(place);
        }
        let each = seats.seats.iter_mut();
        for tablets in each.filter_map(|seat| seat.tablets.as_mut()) {
            tablets.tablets.retain(|one| one != tablet);
        }
        tablet.destroy();
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for State {
    fn event(
        state: &mut Self,
        object: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event;
        let shell = &state.0;
        let mut seats = shell.seats.borrow_mut();
        let Some(place) = seats.place_of(|tool| tool.object == *object) else {
            return;
        };
        match event {
            Event::ProximityOut => return seats.take_pen(place),
            Event::Removed => {
                seats.take_pen(place);
                if let Some(tablets) = &mut seats.seats[place.0].tablets {
                    tablets.tools.remove(place.1);
                }
                return;
            }
            Event::ProximityIn {
                serial,
                tablet,
                surface,
            } => {
                seats.take_pen(place);
                let id = PointerId(seats.last_pointer + 1);
                seats.last_pointer = id.0;
                let Some(tool) = seats.tool(place) else {
                    return;
                };
                let under = shell.under(&surface);
                tool.over = under.map(|(window, _)| (window, tablet));
                tool.corner = under.map(|(_, corner)| corner).unwrap_or_default();
                tool.entered = serial;
                tool.pointer.id = id;
                tool.position = Point::default();
                tool.moved = true;
                tool.clock = Clock::default();
                let window = tool.over.as_ref().map(|(window, _)| *window);
                if let Some(window) = window.and_then(|key| shell.window(key)) {
                    tool.show(&window);
                }
                return;
            }
            Event::Down { serial } => {
                return seats.turn_pen(place, PointerButton::Primary, Some(serial));
            }
            Event::Up => return seats.turn_pen(place, PointerButton::Primary, None),
            Event::Button {
                serial,
                button: code,
                state: WEnum::Value(state),
            } => {
                let serial = (state == ButtonState::Pressed).then_some(serial);
                return seats.turn_pen(place, barrel(code), serial);
            }
            Event::Frame { time } => return seats.end_pen_frame(place, Some(time)),
            _ => {}
        }
        let Some(tool) = seats.tool(place) else {
            return;
        };
        match event {
            Event::Type {
                tool_type: WEnum::Value(kind),
            } => {
                tool.pointer.kind = match kind {
                    Type::Eraser => PointerKind::Eraser,
                    Type::Mouse | Type::Lens => PointerKind::Mouse,
                    _ => PointerKind::Pen,
                };
            }
            Event::Capability {
                capability: WEnum::Value(Capability::Pressure),
            } => tool.pointer.pressure = Some(0.0),
            Event::Capability {
                capability: WEnum::Value(Capability::Tilt),
            } => tool.pointer.tilt = Some((0.0, 0.0)),
            Event::Motion { x, y } => {
                tool.position = point_on(tool.corner, x, y);
                tool.moved = true;
            }
            Event::Pressure { pressure } => {
                tool.pointer.pressure = Some((pressure as f32 / FULL).min(1.0));
                tool.moved = true;
            }
            Event::Tilt { tilt_x, tilt_y } => {
                let lean = |degrees: f64| degrees.clamp(-90.0, 90.0) as f32;
                tool.pointer.tilt = Some((lean(tilt_x), lean(tilt_y)));
                tool.moved = true;
            }
            _ => {}
        }
    }
}

/// Returns the button that Linux numbers `code` on the side of a pen, or on another
/// tool.
fn barrel(code: u32) -> PointerButton {
    match code {
        0x14b => PointerButton::Secondary,
        0x14c => PointerButton::Middle,
        0x149 => PointerButton::Back,
        other => button(other),
    }
}

/// No app hears of the buttons, the rings and the strips beside a tablet, so their
/// objects go at once. A pad and its groups go once the compositor has named what
/// belongs to them, because an object that is gone could not take the names.
impl Dispatch<ZwpTabletPadV2, ()> for State {
    fn event(
        _: &mut Self,
        pad: &ZwpTabletPadV2,
        event: zwp_tablet_pad_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwp_tablet_pad_v2::Event::Done) {
            pad.destroy();
        }
    }

    event_created_child!(State, ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<ZwpTabletPadGroupV2, ()> for State {
    fn event(
        _: &mut Self,
        group: &ZwpTabletPadGroupV2,
        event: zwp_tablet_pad_group_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_pad_group_v2::Event::Ring { ring } => ring.destroy(),
            zwp_tablet_pad_group_v2::Event::Strip { strip } => strip.destroy(),
            zwp_tablet_pad_group_v2::Event::Done => group.destroy(),
            _ => {}
        }
    }

    event_created_child!(State, ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (ZwpTabletPadStripV2, ()),
    ]);
}
