//! Pens on graphics tablets, on a compositor that a check scripts.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::input::{ButtonEvent, Handled};
use smudge_core::style::pct;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::WindowAttributes;
use smudge_platform::{RendererChoice, run_with};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_manager_v2::{self, ZwpTabletManagerV2};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_group_v2::{
    self, ZwpTabletPadGroupV2,
};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_ring_v2::{
    self, ZwpTabletPadRingV2,
};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_strip_v2::{
    self, ZwpTabletPadStripV2,
};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_pad_v2::{self, ZwpTabletPadV2};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_seat_v2::{self, ZwpTabletSeatV2};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_tool_v2::{
    self, ButtonState, Capability, Type, ZwpTabletToolV2,
};
use wayland_protocols::wp::tablet::zv2::server::zwp_tablet_v2::{self, ZwpTabletV2};
use wayland_server::backend::protocol::{Argument, Message};
use wayland_server::backend::smallvec::smallvec;
use wayland_server::protocol::wl_data_device_manager::DndAction;
use wayland_server::protocol::wl_pointer::ButtonState as MouseState;
use wayland_server::protocol::wl_seat::WlSeat;
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{
    Client as Peer, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use crate::data::{app, ask, compositor};
use crate::keys::skip_to;
use crate::layers::{
    PLAIN, WIDE, assert_says, exit, hidden, listen_for, offer, said, settle, shown, start_with,
    strips, strips_on_each_monitor,
};
use crate::linux::Check;
use crate::locks::{self, cover_on, covered};
use crate::popups::{close_menu, grab, grabs};
use crate::scripted::{Desk, Offer, Scripted};
use crate::server::{BACKEND, Client};
use crate::toplevels::asked;
use crate::widgets::first_row;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_pen_tells_what_it_does_and_how",
        a_pen_tells_what_it_does_and_how,
    ),
    (
        "the_parts_of_a_pen_frame_belong_together",
        the_parts_of_a_pen_frame_belong_together,
    ),
    (
        "the_ends_of_a_pen_are_two_pointers",
        the_ends_of_a_pen_are_two_pointers,
    ),
    (
        "a_pen_that_goes_lets_go_of_what_it_holds",
        a_pen_that_goes_lets_go_of_what_it_holds,
    ),
    (
        "no_sequence_of_a_pen_leaves_anything_held",
        no_sequence_of_a_pen_leaves_anything_held,
    ),
    (
        "the_buttons_beside_a_tablet_change_nothing",
        the_buttons_beside_a_tablet_change_nothing,
    ),
    (
        "a_pen_shows_the_cursor_of_the_app",
        a_pen_shows_the_cursor_of_the_app,
    ),
    (
        "a_menu_opens_on_the_pen_that_asked_for_it",
        a_menu_opens_on_the_pen_that_asked_for_it,
    ),
    (
        "a_menu_names_the_seat_of_its_pen",
        a_menu_names_the_seat_of_its_pen,
    ),
    (
        "a_pen_works_the_menus_of_the_widgets",
        a_pen_works_the_menus_of_the_widgets,
    ),
    (
        "a_pen_moves_and_resizes_a_window",
        a_pen_moves_and_resizes_a_window,
    ),
    (
        "a_pen_reaches_an_ordinary_first_window",
        a_pen_reaches_an_ordinary_first_window,
    ),
    (
        "a_press_of_a_pen_lets_a_copy_count",
        a_press_of_a_pen_lets_a_copy_count,
    ),
    (
        "a_drag_with_a_pen_leaves_the_app_once_it_is_taken",
        a_drag_with_a_pen_leaves_the_app_once_it_is_taken,
    ),
    (
        "a_drag_with_a_pen_that_nobody_takes_stays_in_the_app",
        a_drag_with_a_pen_that_nobody_takes_stays_in_the_app,
    ),
    (
        "a_drag_that_ends_with_its_tablet_is_over_once_a_pen_is_back",
        a_drag_that_ends_with_its_tablet_is_over_once_a_pen_is_back,
    ),
    (
        "a_pen_behind_the_lock_is_let_go",
        a_pen_behind_the_lock_is_let_go,
    ),
];

const STYLUS: u32 = 0x14b;
const STYLUS_2: u32 = 0x14c;

/// The graphics tablets of the compositor.
#[derive(Default)]
pub(crate) struct Pens {
    /// What tells the clients of tablets, each with the number of its seat.
    seats: Vec<(usize, ZwpTabletSeatV2)>,
    tablets: Vec<ZwpTabletV2>,
    /// The tools, each with the tablet that it is used on.
    tools: Vec<(ZwpTabletToolV2, ZwpTabletV2)>,
    /// The parts of tablets that the clients gave up.
    given_up: Vec<&'static str>,
}

impl GlobalDispatch<ZwpTabletManagerV2, ()> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Peer,
        new: New<ZwpTabletManagerV2>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        init.init(new, ());
    }
}

impl Dispatch<ZwpTabletManagerV2, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &ZwpTabletManagerV2,
        request: zwp_tablet_manager_v2::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Desk>,
    ) {
        use zwp_tablet_manager_v2::Request;
        if let Request::GetTabletSeat { tablet_seat, seat } = request {
            let seat: &usize = WlSeat::data(&seat).expect("a seat of the check");
            desk.pens.seats.push((*seat, init.init(tablet_seat, ())));
        }
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &ZwpTabletToolV2,
        request: zwp_tablet_tool_v2::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        if let zwp_tablet_tool_v2::Request::SetCursor {
            serial,
            surface,
            hotspot_x,
            hotspot_y,
        } = request
        {
            desk.set_cursor(serial, surface, (hotspot_x, hotspot_y));
        }
    }
}

/// Notes when a client gives up each of these parts of a tablet.
macro_rules! parts {
    ($($object:ty, $request:ty, $name:literal;)*) => {$(
        impl Dispatch<$object, ()> for Desk {
            fn request(
                desk: &mut Desk,
                _: &Peer,
                _: &$object,
                request: $request,
                (): &(),
                _: &DisplayHandle,
                _: &mut DataInit<'_, Desk>,
            ) {
                if matches!(request, <$request>::Destroy) {
                    desk.pens.given_up.push($name);
                }
            }
        }
    )*};
}

parts! {
    ZwpTabletSeatV2, zwp_tablet_seat_v2::Request, "seat";
    ZwpTabletV2, zwp_tablet_v2::Request, "tablet";
    ZwpTabletPadV2, zwp_tablet_pad_v2::Request, "pad";
    ZwpTabletPadGroupV2, zwp_tablet_pad_group_v2::Request, "group";
    ZwpTabletPadRingV2, zwp_tablet_pad_ring_v2::Request, "ring";
    ZwpTabletPadStripV2, zwp_tablet_pad_strip_v2::Request, "strip";
}

/// Something that a tool does on its tablet, over a surface.
type Step = Box<dyn Fn(&ZwpTabletToolV2, &ZwpTabletV2, &WlSurface) + Send>;

impl Desk {
    /// Connects a tablet to each client on the seat numbered `seat`, and returns the
    /// number of the last one.
    fn plug_tablet(&mut self, seat: usize) -> usize {
        for (_, all) in self.pens.seats.iter().filter(|(of, _)| *of == seat) {
            let client = all.client().expect("the client is there");
            let tablet = client.create_resource::<ZwpTabletV2, (), Desk>(&self.display, 1, ());
            let tablet = tablet.expect("the client is there");
            all.tablet_added(&tablet);
            tablet.name(String::from("A tablet"));
            tablet.id(0x56a, 0x357);
            tablet.done();
            self.pens.tablets.push(tablet);
        }
        self.pens.tablets.len() - 1
    }

    /// Brings a tool of `kind`, which tells its pressure and its tilt, to the tablet
    /// numbered `tablet` of the seat numbered `seat`. Returns the number of the tool.
    fn bring(&mut self, seat: usize, tablet: usize, kind: Type) -> usize {
        let tablet = self.pens.tablets[tablet].clone();
        let mut each = self.pens.seats.iter();
        let theirs = |(of, all): &&(usize, ZwpTabletSeatV2)| {
            *of == seat && all.is_alive() && all.client() == tablet.client()
        };
        let (_, all) = each.find(theirs).expect("a client that knows tablets");
        let client = all.client().expect("the client is there");
        let tool = client.create_resource::<ZwpTabletToolV2, (), Desk>(&self.display, 1, ());
        let tool = tool.expect("the client is there");
        all.tool_added(&tool);
        tool._type(kind);
        tool.capability(Capability::Pressure);
        tool.capability(Capability::Tilt);
        tool.done();
        self.pens.tools.push((tool, tablet));
        self.pens.tools.len() - 1
    }

    /// Tells of a kind and of an ability of the tool numbered `tool` that no protocol
    /// knows.
    fn name_oddly(&self, tool: usize) {
        let handle = self.display.backend_handle();
        for opcode in [
            zwp_tablet_tool_v2::EVT_TYPE_OPCODE,
            zwp_tablet_tool_v2::EVT_CAPABILITY_OPCODE,
        ] {
            let message = Message {
                sender_id: self.pens.tools[tool].0.id(),
                opcode,
                args: smallvec![Argument::Uint(9999)],
            };
            handle.send_event(message).expect("the client is there");
        }
    }

    /// Lets the tool numbered `tool` do `steps` over the surface numbered `at` in one
    /// frame.
    fn pen(&mut self, tool: usize, at: usize, steps: &[Step]) {
        self.pen_parts(tool, at, steps);
        self.pens.tools[tool].0.frame(0);
    }

    /// Does what [`Desk::pen`] does, without the end of the frame.
    fn pen_parts(&mut self, tool: usize, at: usize, steps: &[Step]) {
        let (tool, tablet) = &self.pens.tools[tool];
        for step in steps {
            step(tool, tablet, &self.surfaces[at].object);
        }
    }
}

fn enter(serial: u32, x: f64, y: f64) -> Step {
    Box::new(move |tool, tablet, surface| {
        tool.proximity_in(serial, tablet, surface);
        tool.motion(x, y);
    })
}

fn go(x: f64, y: f64) -> Step {
    Box::new(move |tool, _, _| tool.motion(x, y))
}

fn down(serial: u32) -> Step {
    Box::new(move |tool, _, _| tool.down(serial))
}

fn up() -> Step {
    Box::new(|tool, _, _| tool.up())
}

fn press(pressure: u32) -> Step {
    Box::new(move |tool, _, _| tool.pressure(pressure))
}

fn lean(x: f64, y: f64) -> Step {
    Box::new(move |tool, _, _| tool.tilt(x, y))
}

fn button(serial: u32, code: u32, state: ButtonState) -> Step {
    Box::new(move |tool, _, _| tool.button(serial, code, state))
}

fn out() -> Step {
    Box::new(|tool, _, _| tool.proximity_out())
}

/// Starts the client `name`, once its seats know of tablets, with a pen on a tablet of
/// the first seat. Both have the number 0.
fn start(compositor: &Scripted, name: &str) -> Client {
    let mut client = start_with(compositor, name, |_| {});
    let screens = compositor.with(|desk| desk.screens());
    for at in 0..screens {
        shown(compositor, at);
    }
    settle(compositor, &mut client);
    equip(compositor);
    settle(compositor, &mut client);
    client
}

/// Gives the first seat a tablet with a pen.
fn equip(compositor: &Scripted) {
    compositor.with(|desk| {
        let tablet = desk.plug_tablet(0);
        desk.bring(0, tablet, Type::Pen);
    });
}

/// Hovers with the first pen over the surface numbered `on` at `x`, and taps with
/// `serial`.
fn tap(desk: &mut Desk, on: usize, x: f64, serial: u32) {
    tap_with(desk, 0, on, x, serial);
}

/// Does what [`tap`] does with the pen numbered `pen`.
fn tap_with(desk: &mut Desk, pen: usize, on: usize, x: f64, serial: u32) {
    desk.pen(pen, on, &[enter(serial - 1, x, 5.0)]);
    desk.pen(pen, on, &[down(serial)]);
    desk.pen(pen, on, &[up()]);
    desk.pen(pen, on, &[out()]);
}

fn a_pen_tells_what_it_does_and_how() -> Result<(), String> {
    let compositor = Scripted::start("pen", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "pens");
    let names = strips(&compositor, 2);
    assert_eq!(names.len(), 2);
    compositor.with(|desk| {
        desk.pen(0, 0, &[enter(1, 5.5, 6.0)]);
        desk.pen(0, 0, &[go(6.0, 6.0), press(100)]);
        desk.pen(0, 0, &[press(32768), lean(30.0, -45.5), down(2)]);
        desk.pen(0, 0, &[go(900.0, 7.0), press(65535)]);
        desk.pen(0, 0, &[lean(200.0, -200.0)]);
        desk.pen(0, 0, &[press(70000)]);
        desk.pen(0, 0, &[press(0), up()]);
        desk.pen(0, 0, &[go(7.0, 7.0)]);
        desk.pen(0, 0, &[button(3, STYLUS, ButtonState::Pressed)]);
        desk.pen(0, 0, &[button(4, STYLUS, ButtonState::Released)]);
        desk.pen(0, 0, &[button(5, STYLUS_2, ButtonState::Pressed)]);
        desk.pen(0, 0, &[button(6, STYLUS_2, ButtonState::Released)]);
        desk.pen(0, 0, &[out()]);
        desk.pen(0, 1, &[enter(7, 8.0, 9.0)]);
        desk.pen(0, 1, &[down(8)]);
        desk.pen(0, 1, &[up()]);
        desk.pen(0, 1, &[out()]);
    });
    let heard = said(&compositor, &mut client);
    let wanted = [
        "over true",
        "down Pen 1 Primary at 6 6, 0.50 by (30.0, -45.5)",
        "move Pen 1 Primary at 900 7, 1.00 by (30.0, -45.5)",
        "move Pen 1 Primary at 900 7, 1.00 by (90.0, -90.0)",
        "move Pen 1 Primary at 900 7, 1.00 by (90.0, -90.0)",
        "move Pen 1 Primary at 900 7, 0.00 by (90.0, -90.0)",
        "up Pen 1 Primary at 900 7, 0.00 by (90.0, -90.0)",
        "over false",
        "over true",
        "down Pen 1 Secondary at 7 7, 0.00 by (90.0, -90.0)",
        "up Pen 1 Secondary at 7 7, 0.00 by (90.0, -90.0)",
        "down Pen 1 Middle at 7 7, 0.00 by (90.0, -90.0)",
        "up Pen 1 Middle at 7 7, 0.00 by (90.0, -90.0)",
        "over false",
        "over true",
        "down Pen 1 Primary at 8 9, 0.00 by (90.0, -90.0)",
        "up Pen 1 Primary at 8 9, 0.00 by (90.0, -90.0)",
        "over false",
    ];
    assert_eq!(heard, wanted);
    assert!(client.finish());
    Ok(())
}

fn the_parts_of_a_pen_frame_belong_together() -> Result<(), String> {
    let compositor = Scripted::start("pen-frames", offer(&[PLAIN]));
    let mut client = start(&compositor, "pens");
    compositor.with(|desk| {
        desk.pen_parts(0, 0, &[enter(1, 5.0, 6.0), press(65535), down(2)]);
    });
    assert_eq!(said(&compositor, &mut client), [""; 0], "half a frame");
    compositor.with(|desk| {
        desk.pen(0, 0, &[go(7.0, 6.0)]);
        desk.pen(0, 0, &[down(3)]);
        desk.pen(0, 0, &[]);
        desk.pen(0, 0, &[up(), up(), out()]);
    });
    let heard = said(&compositor, &mut client);
    let wanted = [
        "over true",
        "down Pen 1 Primary at 7 6, 1.00 by (0.0, 0.0)",
        "up Pen 1 Primary at 7 6, 1.00 by (0.0, 0.0)",
        "over false",
    ];
    assert_eq!(heard, wanted);

    compositor.with(|desk| {
        desk.pen(
            0,
            0,
            &[
                enter(4, 8.0, 6.0),
                down(5),
                button(6, STYLUS, ButtonState::Pressed),
                button(7, STYLUS, ButtonState::Released),
                up(),
                out(),
            ],
        );
    });
    let heard = said(&compositor, &mut client);
    let wanted = [
        "over true",
        "down Pen 2 Primary at 8 6, 1.00 by (0.0, 0.0)",
        "down Pen 2 Secondary at 8 6, 1.00 by (0.0, 0.0)",
        "up Pen 2 Secondary at 8 6, 1.00 by (0.0, 0.0)",
        "up Pen 2 Primary at 8 6, 1.00 by (0.0, 0.0)",
        "over false",
    ];
    assert_eq!(heard, wanted, "one frame with everything");
    assert!(client.finish());
    Ok(())
}

/// The two ends are over the strip at the same time, on two tablets, and both have
/// their tip down in turn.
fn the_ends_of_a_pen_are_two_pointers() -> Result<(), String> {
    let compositor = Scripted::start("pen-ends", offer(&[PLAIN]));
    let mut client = start(&compositor, "pens");
    compositor.with(|desk| {
        let other = desk.plug_tablet(0);
        let eraser = desk.bring(0, other, Type::Eraser);
        let odd = desk.bring(0, other, Type::Airbrush);
        desk.name_oddly(odd);
        desk.pen(0, 0, &[enter(1, 5.0, 6.0)]);
        desk.pen(eraser, 0, &[enter(2, 9.0, 6.0)]);
        for (tool, serial) in [(0, 3), (eraser, 4)] {
            desk.pen(tool, 0, &[down(serial)]);
            desk.pen(tool, 0, &[up()]);
        }
        desk.pen(0, 0, &[out()]);
        desk.pen(eraser, 0, &[out()]);
        desk.pen(odd, 0, &[enter(5, 1e6, -1e6)]);
        desk.pen(odd, 0, &[enter(6, 11.0, 6.0)]);
        desk.pen(odd, 0, &[button(7, u32::MAX, ButtonState::Pressed)]);
        desk.pen(odd, 0, &[button(8, u32::MAX, ButtonState::Released)]);
        desk.pen(odd, 0, &[out(), out()]);
    });
    let mut heard = said(&compositor, &mut client);
    heard.retain(|line| !line.starts_with("over"));
    let wanted = [
        "down Pen 1 Primary at 5 6, 0.00 by (0.0, 0.0)",
        "up Pen 1 Primary at 5 6, 0.00 by (0.0, 0.0)",
        "down Eraser 2 Primary at 9 6, 0.00 by (0.0, 0.0)",
        "up Eraser 2 Primary at 9 6, 0.00 by (0.0, 0.0)",
        "down Pen 3 Other(65535) at 11 6, 0.00 by (0.0, 0.0)",
        "up Pen 3 Other(65535) at 11 6, 0.00 by (0.0, 0.0)",
    ];
    assert_eq!(heard, wanted);
    assert!(client.finish());
    Ok(())
}

/// The pen goes out of reach, its tablet or the pen itself is gone, or its seat is.
fn a_pen_that_goes_lets_go_of_what_it_holds() -> Result<(), String> {
    for how in ["leaves", "tablet", "tool", "seat"] {
        let offer = Offer {
            seats: 2,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start(&format!("pen-{how}"), offer);
        let mut client = start(&compositor, "pens");
        let other = compositor.with(|desk| {
            let tablet = desk.plug_tablet(1);
            desk.pen(0, 0, &[enter(1, 5.0, 6.0)]);
            desk.pen(0, 0, &[down(2)]);
            desk.pen(0, 0, &[button(3, STYLUS, ButtonState::Pressed)]);
            desk.bring(1, tablet, Type::Pen)
        });
        assert_eq!(said(&compositor, &mut client).len(), 3, "it holds two");
        compositor.with(move |desk| match how {
            "leaves" => desk.pen(0, 0, &[out()]),
            "tablet" => desk.pens.tools[0].1.removed(),
            "tool" => desk.pens.tools[0].0.removed(),
            _ => desk.unplug_seat(),
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, ["cancelled", "over false"], "{how}");
        compositor.with(move |desk| tap_with(desk, other, 0, 7.0, 10));
        let heard = said(&compositor, &mut client);
        assert_eq!(heard.len(), 4, "after {how}: {heard:#?}");
        assert!(client.finish());
    }
    Ok(())
}

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    /// Returns what a tool does next, whether that makes sense or not.
    fn step(&mut self, serial: u32) -> Step {
        let code = [STYLUS, STYLUS_2, 0x149, 7][self.roll(4) as usize];
        let (x, y) = (self.roll(2000) as f64 - 500.0, self.roll(60) as f64 - 10.0);
        match self.roll(10) {
            0 | 1 => enter(serial, x, y),
            2 => out(),
            3 | 4 => down(serial),
            5 => up(),
            6 => button(serial, code, ButtonState::Pressed),
            7 => button(serial, code, ButtonState::Released),
            8 => press(self.roll(1 << 32) as u32),
            _ => go(x, y),
        }
    }
}

/// Checks that each button in `heard` goes down once and ends once, and that no pen
/// leaves with one.
fn ends_all(heard: &[String], seed: u64) {
    let mut held: Vec<&str> = Vec::new();
    for line in heard {
        let words: Vec<_> = line.split(' ').collect();
        match words[..] {
            ["down", _, _, button, ..] => {
                assert!(!held.contains(&button), "{seed}: {line} twice");
                held.push(button);
            }
            ["up", _, _, button, ..] => {
                let at = held.iter().position(|one| *one == button);
                held.remove(at.unwrap_or_else(|| panic!("{seed}: {line} for nothing")));
            }
            ["cancelled"] => held.clear(),
            ["move", ..] => assert!(!held.is_empty(), "{seed}: {line} without a button"),
            _ => {}
        }
    }
    assert_eq!(held, [""; 0], "{seed}: it holds them still");
}

fn no_sequence_of_a_pen_leaves_anything_held() -> Result<(), String> {
    let two = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("pen-random", two);
    let mut client = start(&compositor, "pens");
    for seed in 1..=60_u64 {
        let pens = 1 + (seed % 3) as usize;
        compositor.with(move |desk| {
            let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let bring = |desk: &mut Desk, seat: usize| {
                let tablet = desk.plug_tablet(seat);
                desk.bring(seat, tablet, [Type::Pen, Type::Eraser][seat])
            };
            let mut tools: Vec<_> = (0..pens).map(|at| bring(desk, at % 2)).collect();
            for serial in 0..80 {
                let which = dice.roll(pens as u64) as usize;
                let tool = tools[which];
                match dice.roll(24) {
                    0 => desk.pens.tools[tool].1.removed(),
                    1 => desk.pens.tools[tool].0.removed(),
                    2..10 => desk.pen_parts(tool, 0, &[dice.step(serial)]),
                    _ => desk.pen(tool, 0, &[dice.step(serial)]),
                }
                if !desk.pens.tools[tool].0.is_alive() || dice.roll(40) == 0 {
                    desk.pens.tools[tool].0.removed();
                    tools[which] = bring(desk, which % 2);
                }
            }
            for tool in tools {
                desk.pens.tools[tool].0.removed();
            }
        });
        let heard = said(&compositor, &mut client);
        if pens == 1 {
            ends_all(&heard, seed);
        }
        compositor.with(|desk| {
            desk.point_with(0, 0, |pointer, surface| pointer.enter(1, surface, 5.0, 5.0));
            for state in [MouseState::Pressed, MouseState::Released] {
                desk.point_with(0, 0, crate::popups::button(2, state));
            }
            desk.point_with(0, 0, |pointer, surface| pointer.leave(3, surface));
        });
        let heard = said(&compositor, &mut client);
        let kinds: Vec<_> = heard.iter().map(|line| line.split(' ').next()).collect();
        let wanted = ["over", "down", "up", "over"].map(Some);
        assert_eq!(kinds, wanted, "{seed}: {heard:#?}");
    }
    assert!(client.finish());
    Ok(())
}

fn the_buttons_beside_a_tablet_change_nothing() -> Result<(), String> {
    let compositor = Scripted::start("pads", offer(&[PLAIN]));
    let mut client = start(&compositor, "pens");
    compositor.with(|desk| {
        let (_, all) = desk.pens.seats[0].clone();
        let peer = all.client().expect("the client is there");
        let display = desk.display.clone();
        let pad = peer.create_resource::<ZwpTabletPadV2, (), Desk>(&display, 1, ());
        let pad = pad.expect("the client is there");
        all.pad_added(&pad);
        for _ in 0..2 {
            let group = peer.create_resource::<ZwpTabletPadGroupV2, (), Desk>(&display, 1, ());
            let group = group.expect("the client is there");
            pad.group(&group);
            let ring = peer.create_resource::<ZwpTabletPadRingV2, (), Desk>(&display, 1, ());
            let ring = ring.expect("the client is there");
            group.ring(&ring);
            let strip = peer.create_resource::<ZwpTabletPadStripV2, (), Desk>(&display, 1, ());
            let strip = strip.expect("the client is there");
            group.strip(&strip);
            group.done();
            ring.angle(90.0);
            ring.frame(1);
            strip.position(9);
            strip.frame(1);
        }
        pad.buttons(4);
        pad.done();
        pad.enter(1, &desk.pens.tablets[0], &desk.surfaces[0].object);
        pad.button(2, 0, zwp_tablet_pad_v2::ButtonState::Pressed);
        pad.removed();
        tap(desk, 0, 7.0, 10);
    });
    let heard = said(&compositor, &mut client);
    assert_eq!(heard.len(), 4, "only the pen: {heard:#?}");
    let given_up = compositor.with(|desk| desk.pens.given_up.clone());
    let of_group = ["ring", "strip", "group"];
    assert_eq!(given_up, [&of_group[..], &of_group, &["pad"]].concat());
    assert!(client.finish());
    Ok(())
}

fn a_pen_shows_the_cursor_of_the_app() -> Result<(), String> {
    let compositor = Scripted::start("pen-cursor", offer(&[PLAIN]));
    let mut client = start(&compositor, "listens");
    let mut shows = |steps: Vec<Step>| {
        compositor.with(move |desk| desk.pen(0, 0, &steps));
        said(&compositor, &mut client);
        let mut shown = compositor.with(|desk| std::mem::take(&mut desk.cursors));
        shown.dedup();
        shown
    };
    assert_eq!(shows(vec![enter(3, 400.0, 20.0)]), ["Default 3"]);
    assert_eq!(shows(vec![go(5.0, 20.0)]), ["Pointer 3"]);
    assert_eq!(shows(vec![go(6.0, 20.0)]), [""; 0], "it stays");
    assert_eq!(shows(vec![go(105.0, 20.0)]), ["nothing 3"]);
    let back = shows(vec![out(), enter(7, 5.0, 20.0)]);
    assert_eq!(back.last().map(String::as_str), Some("Pointer 7"));
    assert!(client.finish());

    let nameless = Offer {
        shapes: false,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("pen-theme", nameless);
    compositor.write_cursor("left_ptr", &[(24, 4)]);
    let themes = compositor.write_cursor("pointer", &[(25, 6)]);
    let mut client = start_with(&compositor, "listens", |command| {
        command.env("XCURSOR_PATH", themes);
        command.env("XCURSOR_THEME", "test");
    });
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    equip(&compositor);
    for (steps, wanted) in [
        (
            vec![enter(3, 400.0, 20.0)],
            "24 pixels at scale 1, tip 4 4 3",
        ),
        (vec![go(5.0, 20.0)], "25 pixels at scale 1, tip 6 6 3"),
        (vec![go(105.0, 20.0)], "nothing 3"),
    ] {
        compositor.with(move |desk| desk.pen(0, 0, &steps));
        said(&compositor, &mut client);
        let last = compositor.with(|desk| desk.cursors.last().cloned());
        assert_eq!(last.as_deref(), Some(wanted));
    }
    assert!(client.finish());
    Ok(())
}

/// What the client "menus" does to open a menu that takes the keyboard.
const MENU: &str = "open menu root below 10 4 40 20 100 60 grab";

fn a_menu_opens_on_the_pen_that_asked_for_it() -> Result<(), String> {
    let compositor = Scripted::start("pen-serials", offer(&[PLAIN]));
    let mut client = start(&compositor, "menus");
    for (at, on) in ["down", "drag", "up"].into_iter().enumerate() {
        let serial = 21 + 10 * at as u32;
        client.say(&format!("on {on} {MENU}"));
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.pen(0, 0, &[enter(serial - 1, 20.0, 5.0)]);
            desk.pen(0, 0, &[down(serial)]);
            desk.pen(0, 0, &[go(23.0, 5.0)]);
            desk.pen(0, 0, &[up()]);
        });
        assert_eq!(grab(&compositor), Some((0, serial)), "on {on}");
        compositor.with(|desk| desk.pen(0, 0, &[out()]));
        close_menu(&compositor, &mut client);
    }
    assert!(client.finish());
    Ok(())
}

fn a_menu_names_the_seat_of_its_pen() -> Result<(), String> {
    let two = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("pen-seats", two);
    let mut client = start(&compositor, "menus");
    client.say(&format!("on down {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        let tablet = desk.plug_tablet(1);
        let pen = desk.bring(1, tablet, Type::Pen);
        desk.pen(0, 0, &[enter(20, 20.0, 5.0)]);
        desk.pen(pen, 0, &[enter(30, 20.0, 5.0)]);
        desk.pen(pen, 0, &[down(31)]);
    });
    grab(&compositor);
    assert_eq!(grabs(&compositor), [Some((1, 31))]);
    client.finish();
    Ok(())
}

fn a_pen_works_the_menus_of_the_widgets() -> Result<(), String> {
    let compositor = Scripted::start("pen-widgets", offer(&[PLAIN]));
    let mut client = start(&compositor, "widgets");
    compositor.with(|desk| tap(desk, 0, 10.0, 21));
    assert_eq!(grab(&compositor), Some((0, 21)));
    let (x, y, row) = first_row(&compositor, 1, 2);
    compositor.with(move |desk| {
        desk.pen(0, 1, &[enter(30, x, y + row)]);
        desk.pen(0, 1, &[down(31)]);
        desk.pen(0, 1, &[up()]);
    });
    skip_to(&client, "chose Open");
    compositor.wait("the menu stays", |desk| {
        (desk.popups().count() == 0).then_some(())
    });
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

/// The compositor takes the pen each time, except for the menu.
fn a_pen_moves_and_resizes_a_window() -> Result<(), String> {
    let compositor = Scripted::start("pen-moves", offer(&[PLAIN]));
    let mut client = start(&compositor, "opens");
    client.say("open plain");
    shown(&compositor, 1);
    let deeds = [
        ("down", "move plain", "move", "move 0 21"),
        ("drag", "move plain", "move", "move 0 31"),
        (
            "down",
            "resize plain se",
            "resize",
            "resize 0 41 BottomRight",
        ),
        (
            "down",
            "menu plain",
            "show_window_menu",
            "show_window_menu 0 51 20 150",
        ),
    ];
    for (at, (on, line, what, wanted)) in deeds.into_iter().enumerate() {
        let serial = 21 + 10 * at as u32;
        client.say(&format!("on {on} {line}"));
        said(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.pen(0, 1, &[enter(serial - 1, 20.0, 150.0)]);
            desk.pen(0, 1, &[down(serial)]);
            if on == "drag" {
                desk.pen(0, 1, &[go(23.0, 150.0)]);
            }
        });
        assert_eq!(asked(&compositor, 1, what), wanted, "{line} on {on}");
        compositor.with(|desk| {
            desk.pen(0, 1, &[out()]);
            desk.surfaces[1].trace.clear();
        });
        said(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.pen(0, 1, &[enter(serial + 4, 30.0, 150.0)]);
            desk.pen(0, 1, &[down(serial + 5)]);
            desk.pen(0, 1, &[up()]);
            desk.pen(0, 1, &[out()]);
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, ["plain down 30 150", "plain clicked"]);
    }
    assert!(client.finish());
    Ok(())
}

fn a_pen_reaches_an_ordinary_first_window() -> Result<(), String> {
    let compositor = Scripted::start("pen-window", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "pen-window", |command| {
        command.env(BACKEND, "native");
    });
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    equip(&compositor);
    compositor.with(|desk| tap(desk, 0, 7.0, 10));
    let heard = said(&compositor, &mut client);
    assert_eq!(heard.len(), 4, "{heard:#?}");
    assert!(heard[1].starts_with("down Pen 1 Primary at 7 5"));
    assert!(client.finish());
    Ok(())
}

fn a_press_of_a_pen_lets_a_copy_count() -> Result<(), String> {
    let compositor = compositor("pen-copy", 1);
    let mut client = app(&compositor, 0);
    equip(&compositor);
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        tap(desk, 0, 7.0, 21);
    });
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy text"), "copied true");
    settle(&compositor, &mut client);
    let copies = compositor.with(|desk| desk.data.copies.clone());
    assert_eq!(copies, [(0, 21)]);
    assert!(client.finish());
    Ok(())
}

/// Starts an app with two windows, with content to drag at the top left of the first
/// one, and a pen.
fn drags(name: &str) -> (Scripted, Client) {
    let compositor = compositor(name, 1);
    let mut client = start_with(&compositor, "drags", |command| {
        command.env(BACKEND, "native");
        command.env("SMUDGE_CHECK_CONTENT", "text");
    });
    shown(&compositor, 0);
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    equip(&compositor);
    settle(&compositor, &mut client);
    (compositor, client)
}

/// Presses the content with the pen and pulls it, and waits until the app asks the
/// compositor to run `count` drags altogether.
fn pull(compositor: &Scripted, serial: u32, count: usize) {
    compositor.with(move |desk| {
        desk.pen(0, 0, &[enter(serial - 1, 5.0, 5.0)]);
        desk.pen(0, 0, &[down(serial)]);
        desk.pen(0, 0, &[go(25.0, 5.0)]);
    });
    let last = compositor.wait("the app asks for no drag", move |desk| {
        let started = &desk.data.started;
        (started.len() == count).then(|| started[count - 1].serial)
    });
    assert_eq!(last, serial);
}

/// The compositor takes the pen at once, or tells of the drag in another way and
/// never takes the pen.
fn a_drag_with_a_pen_leaves_the_app_once_it_is_taken() -> Result<(), String> {
    let (compositor, mut client) = drags("pen-drag");
    for (at, first) in ["pen", "offer", "action"].into_iter().enumerate() {
        pull(&compositor, 41 + 10 * at as u32, at + 1);
        compositor.with(move |desk| {
            match first {
                "pen" => desk.pen(0, 0, &[out()]),
                "action" => {
                    let started = desk.data.started.last().expect("a drag");
                    started.source.action(DndAction::Copy);
                }
                _ => {}
            }
            desk.carry(1, (13.0, 63.0));
        });
        let heard = said(&compositor, &mut client);
        assert_eq!(heard, ["begins"], "{first}");
        if first != "pen" {
            compositor.with(|desk| {
                desk.pen(0, 0, &[go(30.0, 100.0)]);
                desk.pen(0, 0, &[up()]);
            });
            let heard = said(&compositor, &mut client);
            assert_eq!(heard, [""; 0], "the app drops nothing itself, {first}");
        }
        compositor.with(Desk::let_go);
        assert_says(&client, &["second gets 7 at 13 63", "end true"]);
        assert_eq!(said(&compositor, &mut client), [""; 0], "{first}");
    }

    pull(&compositor, 81, 4);
    compositor.with(|desk| {
        let source = &desk.data.started[3].source;
        source.action(DndAction::Copy);
        source.dnd_drop_performed();
        source.dnd_finished();
    });
    let heard = said(&compositor, &mut client);
    assert_eq!(heard, ["begins", "did Copy", "end true"]);
    assert!(client.finish());
    Ok(())
}

/// The tablet is gone before the compositor says anything of the drag, which it then
/// never does.
fn a_drag_that_ends_with_its_tablet_is_over_once_a_pen_is_back() -> Result<(), String> {
    let (compositor, mut client) = drags("pen-unplug");
    pull(&compositor, 41, 1);
    compositor.with(|desk| desk.pens.tools[0].1.removed());
    assert_eq!(said(&compositor, &mut client), ["begins"]);
    let pen = compositor.with(|desk| {
        let tablet = desk.plug_tablet(0);
        let pen = desk.bring(0, tablet, Type::Pen);
        desk.pen(pen, 0, &[enter(50, 5.0, 5.0)]);
        pen
    });
    assert_says(&client, &["end false"]);
    compositor.with(move |desk| tap_with(desk, pen, 0, 5.0, 61));
    assert_says(&client, &["clicked"]);
    assert!(client.finish());
    Ok(())
}

/// The compositor refuses the drag, or says nothing of it.
fn a_drag_with_a_pen_that_nobody_takes_stays_in_the_app() -> Result<(), String> {
    let (compositor, mut client) = drags("pen-keeps");
    for (at, refuses) in [true, false].into_iter().enumerate() {
        pull(&compositor, 41 + 10 * at as u32, at + 1);
        compositor.with(move |desk| {
            if refuses {
                desk.data.started[at].source.cancelled();
            }
            desk.pen(0, 0, &[go(30.0, 100.0)]);
        });
        let mut heard = said(&compositor, &mut client);
        compositor.with(|desk| {
            desk.pen(0, 0, &[up()]);
            desk.pen(0, 0, &[out()]);
        });
        heard.extend(said(&compositor, &mut client));
        let wanted = ["begins", "first gets 7 at 30 60", "end true"];
        assert_eq!(heard, wanted, "refuses: {refuses}");
        let is_left = |desk: &mut Desk| desk.data.started.iter().any(|one| one.source.is_alive());
        assert!(!compositor.with(is_left), "a source stays");
    }
    compositor.with(|desk| {
        desk.pen(0, 0, &[enter(70, 5.0, 5.0)]);
        desk.pen(0, 0, &[down(71)]);
        desk.pen(0, 0, &[up()]);
    });
    assert_says(&client, &["clicked"]);
    assert!(client.finish());
    Ok(())
}

fn a_pen_behind_the_lock_is_let_go() -> Result<(), String> {
    let compositor = Scripted::start("pen-lock", offer(&[PLAIN]));
    compositor.with(|desk| desk.holds_locks = true);
    let mut client = locks::start(&compositor, "last-locker");
    shown(&compositor, 0);
    equip(&compositor);
    client.say("lock");
    covered(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.pen(0, 0, &[enter(20, 9.0, 5.0)]);
        desk.pen(0, 0, &[down(21)]);
        desk.grant(0);
        desk.pen(0, 0, &[go(30.0, 5.0)]);
    });
    let (mut heard, locked) = client.until(|line| line == "Locked");
    assert!(locked.is_some(), "no lock after {heard:#?}");
    heard.extend(said(&compositor, &mut client));
    assert!(
        heard.iter().any(|line| line == "root cancelled"),
        "{heard:#?}"
    );
    compositor.with(|desk| {
        desk.pen(0, 0, &[out()]);
        let cover = cover_on(desk, "PLAIN-1");
        desk.pen(0, cover, &[enter(30, 9.0, 50.0)]);
        desk.pen(0, cover, &[down(31)]);
    });
    heard.extend(said(&compositor, &mut client));
    heard.retain(|line| ["root", "PLAIN"].iter().any(|one| line.starts_with(one)));
    heard.retain(|line| !line.contains("focused") && !line.contains("hovered"));
    let wanted = [
        "root moved",
        "root down",
        "root cancelled",
        "PLAIN-1 moved",
        "PLAIN-1 down",
    ];
    assert_eq!(heard, wanted);
    client.say("unlock");
    assert!(client.finish());
    Ok(())
}

/// Something that tells what pointers do to it, each with the place of its id among
/// those it met.
fn tells() -> Element<Panel> {
    let met = Rc::new(RefCell::new(Vec::new()));
    let tell = move |what: &str, event: ButtonEvent| {
        let ButtonEvent {
            button,
            position,
            pointer,
            ..
        } = event;
        let mut met = met.borrow_mut();
        let known = met.iter().position(|id| *id == pointer.id);
        let number = 1 + known.unwrap_or_else(|| {
            met.push(pointer.id);
            met.len() - 1
        });
        let kind = pointer.kind;
        print!(
            "{what} {kind:?} {number} {button:?} at {} {}",
            position.x, position.y
        );
        if let (Some(pressure), Some(tilt)) = (pointer.pressure, pointer.tilt) {
            print!(", {pressure:.2} by {tilt:?}");
        }
        println!();
    };
    let (down, moves, up) = (tell.clone(), tell.clone(), tell);
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .on_hover(|inside| println!("over {inside}"))
        .on_button_down(move |event| {
            down("down", event);
            Handled::Yes
        })
        .on_button_move(move |event| moves("move", event))
        .on_button_up(move |event| up("up", event))
        .on_pointer_cancel(|| println!("cancelled"))
}

/// Runs as the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let ended = match name {
        "pens" => run_with(
            hidden(RendererChoice::default()),
            || strips_on_each_monitor(|_| tells()),
            |_| listen_for(|_| false),
        ),
        "pen-window" => run_with(WindowAttributes::new(), tells, |_| listen_for(|_| false)),
        _ => return None,
    };
    Some(exit(ended))
}
