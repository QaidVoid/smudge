//! The clipboard and the files that people drop, on a compositor that a check
//! scripts and between the programs of the checks alone.

use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use smudge_core::clipboard::{self, Clipboard, CopiedImage};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::element::Element;
use smudge_core::geometry::{Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::Handled;
use smudge_core::reactive::Owner;
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, KeyboardInteractivity, LayerAttributes, PopupPlace, SurfaceRole, WindowAttributes,
    WindowHandle,
};
use smudge_image::{copy_image_with_text, paste_image};
use smudge_platform::run_with;
use smudge_test::Harness;
use wayland_server::protocol::wl_data_device::{self, WlDataDevice};
use wayland_server::protocol::wl_data_device_manager::{self, DndAction, WlDataDeviceManager};
use wayland_server::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_server::protocol::wl_data_source::{self, WlDataSource};
use wayland_server::protocol::wl_keyboard::KeyState;
use wayland_server::protocol::wl_pointer::ButtonState;
use wayland_server::protocol::wl_seat::WlSeat;
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{
    Client as Peer, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};

use crate::keys::{A, KEYMAP, QUIET, overlay, send_keymap, skip_to};
#[cfg(feature = "_devtools")]
use crate::layers::press;
use crate::layers::{
    PLAIN, assert_says, enter as point_at, exit, listen_for, offer, said, settle, shown,
    start_with, wakes,
};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Scripted};
use crate::server::{Client, Wayland, wait_for};
use crate::touch::{down, equip};

/// The type of plain text that programs of today agree on.
const TEXT: &str = "text/plain;charset=utf-8";

/// The type under which a file manager offers what a person drags.
pub(crate) const FILES: &str = "text/uri-list";

/// The serial of every drag.
const DRAG: u32 = 40;

/// How long a paste may hold up an app, with what a busy machine adds.
const MOST: Duration = Duration::from_secs(5);

/// The checks of this module by their names.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "text_goes_from_one_app_to_another",
        text_goes_from_one_app_to_another,
    ),
    (
        "an_app_behind_another_one_copies_on_a_real_compositor",
        an_app_behind_another_one_copies_on_a_real_compositor,
    ),
    (
        "an_app_pastes_its_own_text_without_a_pipe",
        an_app_pastes_its_own_text_without_a_pipe,
    ),
    ("a_secret_is_marked_as_one", a_secret_is_marked_as_one),
    (
        "images_go_from_one_app_to_another",
        images_go_from_one_app_to_another,
    ),
    (
        "an_app_goes_on_while_a_program_sends_half_an_image",
        an_app_goes_on_while_a_program_sends_half_an_image,
    ),
    (
        "an_app_that_ends_still_gives_all_of_its_image",
        an_app_that_ends_still_gives_all_of_its_image,
    ),
    (
        "two_apps_share_an_image_on_a_real_compositor",
        two_apps_share_an_image_on_a_real_compositor,
    ),
    (
        "a_copy_names_the_newest_press_of_its_seat",
        a_copy_names_the_newest_press_of_its_seat,
    ),
    (
        "an_app_without_the_keyboard_copies_and_pastes_nothing",
        an_app_without_the_keyboard_copies_and_pastes_nothing,
    ),
    (
        "a_copy_that_the_compositor_drops_fails",
        a_copy_that_the_compositor_drops_fails,
    ),
    (
        "a_copy_that_loses_the_keyboard_meanwhile_stays",
        a_copy_that_loses_the_keyboard_meanwhile_stays,
    ),
    (
        "an_app_with_a_clipboard_binds_each_device_once",
        an_app_with_a_clipboard_binds_each_device_once,
    ),
    (
        "a_program_that_never_sends_leaves_the_app_alone",
        a_program_that_never_sends_leaves_the_app_alone,
    ),
    (
        "a_program_that_never_stops_sending_leaves_the_app_alone",
        a_program_that_never_stops_sending_leaves_the_app_alone,
    ),
    (
        "a_program_that_ends_before_it_sends_pastes_nothing",
        a_program_that_ends_before_it_sends_pastes_nothing,
    ),
    (
        "keys_wait_for_a_paste_and_count_then",
        keys_wait_for_a_paste_and_count_then,
    ),
    (
        "an_app_goes_on_while_a_program_sends_its_text",
        an_app_goes_on_while_a_program_sends_its_text,
    ),
    (
        "a_program_that_stops_sending_ends_a_paste_that_nobody_waits_for",
        a_program_that_stops_sending_ends_a_paste_that_nobody_waits_for,
    ),
    (
        "each_seat_has_a_clipboard_of_its_own",
        each_seat_has_a_clipboard_of_its_own,
    ),
    (
        "a_seat_that_goes_takes_its_clipboard_along",
        a_seat_that_goes_takes_its_clipboard_along,
    ),
    (
        "an_app_with_a_clipboard_sleeps",
        an_app_with_a_clipboard_sleeps,
    ),
    (
        "two_apps_share_text_on_a_real_compositor",
        two_apps_share_text_on_a_real_compositor,
    ),
    ("a_file_drops_onto_a_strip", a_file_drops_onto_a_strip),
    (
        "a_dragged_text_falls_where_the_app_takes_text",
        a_dragged_text_falls_where_the_app_takes_text,
    ),
    (
        "links_are_told_from_files_and_text",
        links_are_told_from_files_and_text,
    ),
    (
        "a_file_drops_onto_an_ordinary_window",
        a_file_drops_onto_an_ordinary_window,
    ),
    (
        "a_file_goes_from_a_strip_to_its_popup_and_drops_there",
        a_file_goes_from_a_strip_to_its_popup_and_drops_there,
    ),
    (
        "a_list_is_read_early_only_where_the_app_watches_the_drag",
        a_list_is_read_early_only_where_the_app_watches_the_drag,
    ),
    (
        "a_drag_that_leaves_or_has_no_files_drops_nothing",
        a_drag_that_leaves_or_has_no_files_drops_nothing,
    ),
    (
        "a_list_that_never_ends_drops_nothing_and_holds_nothing_up",
        a_list_that_never_ends_drops_nothing_and_holds_nothing_up,
    ),
    (
        "a_list_that_is_too_long_drops_nothing",
        a_list_that_is_too_long_drops_nothing,
    ),
    (
        "a_file_for_a_popup_that_closed_is_dropped_nowhere",
        a_file_for_a_popup_that_closed_is_dropped_nowhere,
    ),
    (
        "a_drag_that_comes_while_a_paste_waits_shows_after_it",
        a_drag_that_comes_while_a_paste_waits_shows_after_it,
    ),
    (
        "a_key_acts_on_the_clipboard_of_its_own_seat",
        a_key_acts_on_the_clipboard_of_its_own_seat,
    ),
    #[cfg(feature = "_devtools")]
    (
        "a_file_drops_beside_the_panel_that_has_the_keys",
        a_file_drops_beside_the_panel_that_has_the_keys,
    ),
];

/// Where the text of an offer comes from.
#[derive(Clone)]
enum Origin {
    /// A program that copied it.
    Program(WlDataSource),
    /// The check itself, which writes into the pipe that it gets.
    Check,
}

/// The clipboards of the seats, and who asked for what.
#[derive(Default)]
pub(crate) struct Data {
    /// The devices of the clients, each with the number of its seat.
    devices: Vec<(usize, WlDataDevice)>,
    /// What each program copied, with the types it has.
    sources: Vec<(WlDataSource, Vec<String>)>,
    /// What each seat has on its clipboard.
    holds: Vec<(usize, Origin, Vec<String>)>,
    /// The seat and the serial of each copy.
    pub(crate) copies: Vec<(usize, u32)>,
    /// Whether a copy changes nothing, as after a newer one of another program.
    pub(crate) refuses: bool,
    /// Whether the client loses the keyboard with its next copy, and hears nothing of it.
    blurs: bool,
    /// The types that the clients asked for.
    pub(crate) asked: Vec<String>,
    /// The pipes that wait for the check to write into them.
    pub(crate) pipes: Vec<OwnedFd>,
    /// What is over a surface of a client, which can drop.
    drag: Option<(WlDataDevice, WlDataOffer)>,
    /// The offers that may be finished, because the client agreed to copy.
    agreed: Vec<WlDataOffer>,
    /// What the clients said of the drags.
    said: Vec<String>,
    /// The drags that clients asked for.
    pub(crate) started: Vec<Started>,
}

/// A drag that a client asked for.
#[derive(Clone)]
pub(crate) struct Started {
    pub(crate) source: WlDataSource,
    pub(crate) origin: WlSurface,
    pub(crate) icon: Option<WlSurface>,
    pub(crate) serial: u32,
}

impl Desk {
    /// Gives the keyboard of `seat` to the surface numbered `at`, which hears what
    /// is on the clipboard.
    pub(crate) fn focus(&mut self, seat: usize, serial: u32, at: usize) {
        self.tell_primary(seat, at);
        self.type_from(seat, at, |keyboard, surface| {
            keyboard.enter(serial, surface, Vec::new());
            keyboard.modifiers(serial, 0, 0, 0, 0);
        });
        self.tell_clipboard(seat, at);
    }

    /// Takes the keyboard of `seat` away from the surface numbered `at`.
    pub(crate) fn blur(&mut self, seat: usize, at: usize) {
        self.type_from(seat, at, |keyboard, surface| keyboard.leave(1, surface));
    }

    /// Tells the client of the surface numbered `at` what `seat` has on its
    /// clipboard.
    fn tell_clipboard(&mut self, seat: usize, at: usize) {
        let client = self.surfaces[at].object.client();
        let holds = self.data.holds.iter().find(|(of, _, _)| *of == seat);
        let holds = holds.map(|(_, origin, types)| (origin.clone(), types.clone()));
        for (of, device) in self.data.devices.clone() {
            if of != seat || !device.is_alive() || device.client() != client {
                continue;
            }
            let offer = holds
                .as_ref()
                .map(|(origin, types)| self.offer(&device, origin.clone(), types));
            device.selection(offer.as_ref());
        }
    }

    /// Offers `types` of `origin` to the client of `device`.
    fn offer(&mut self, device: &WlDataDevice, origin: Origin, types: &[String]) -> WlDataOffer {
        let client = device.client().expect("the client is there");
        let offer =
            client.create_resource::<WlDataOffer, _, Desk>(&self.display, device.version(), origin);
        let offer = offer.expect("the client is there");
        device.data_offer(&offer);
        for one in types {
            offer.offer(one.clone());
        }
        offer
    }

    /// Puts something of the check on the clipboard of `seat`, and tells the client
    /// of the surface numbered `at`.
    fn hold(&mut self, seat: usize, at: usize) {
        self.data.put(seat, Origin::Check, vec![TEXT.to_owned()]);
        self.tell_clipboard(seat, at);
    }

    /// Moves something of the check with `types` over the surface numbered `at`, to
    /// `x` and `y` of it.
    pub(crate) fn drag(&mut self, at: usize, types: &[&str], (x, y): (f64, f64)) {
        let surface = self.surfaces[at].object.clone();
        let theirs =
            |device: &WlDataDevice| device.is_alive() && device.client() == surface.client();
        let mut each = self.data.devices.iter();
        let (_, device) = each.find(|(_, one)| theirs(one)).expect("a device");
        let device = device.clone();
        let types: Vec<_> = types.iter().map(|one| String::from(*one)).collect();
        self.enter(&device, at, Origin::Check, &types, (x, y));
    }

    /// Moves the last drag that a client asked for over the surface numbered `at`, to
    /// `x` and `y` of it.
    pub(crate) fn carry(&mut self, at: usize, (x, y): (f64, f64)) {
        let source = self.data.started.last().expect("a drag").source.clone();
        let client = self.surfaces[at].object.client();
        let mut each = self.data.devices.iter();
        let is_theirs = |one: &WlDataDevice| one.is_alive() && one.client() == client;
        let (_, device) = each.find(|(_, one)| is_theirs(one)).expect("a device");
        let device = device.clone();
        let types = self.types(&source);
        self.enter(&device, at, Origin::Program(source), &types, (x, y));
    }

    /// Returns the types that `source` has.
    pub(crate) fn types(&self, source: &WlDataSource) -> Vec<String> {
        let mut each = self.data.sources.iter();
        let (_, types) = each.find(|(one, _)| one == source).expect("a source");
        types.clone()
    }

    fn enter(
        &mut self,
        device: &WlDataDevice,
        at: usize,
        origin: Origin,
        types: &[String],
        (x, y): (f64, f64),
    ) {
        let surface = self.surfaces[at].object.clone();
        let device = device.clone();
        let offer = self.offer(&device, origin, types);
        if device.version() >= 3 {
            offer.source_actions(DndAction::Copy | DndAction::Move);
        }
        device.enter(DRAG, &surface, x, y, Some(&offer));
        self.data.drag = Some((device, offer));
    }

    /// Moves what is over a surface to `x` and `y` of it.
    pub(crate) fn drag_on(&mut self, x: f64, y: f64) {
        let (device, _) = self.data.drag.as_ref().expect("a drag");
        device.motion(0, x, y);
    }

    /// Takes what is over a surface away from it.
    pub(crate) fn drag_off(&mut self) {
        let (device, _) = self.data.drag.take().expect("a drag");
        device.leave();
    }

    /// Lets go of what is over a surface.
    pub(crate) fn let_go(&mut self) {
        let (device, _) = self.data.drag.take().expect("a drag");
        device.drop();
    }

    /// Returns the number of a surface of `client` that is there.
    pub(crate) fn surface_of_client(&self, client: &Peer) -> Option<usize> {
        let mut each = self.surfaces.iter();
        each.position(|one| one.alive && one.object.client().as_ref() == Some(client))
    }
}

impl Data {
    /// Puts `types` of `origin` on the clipboard of `seat`.
    fn put(&mut self, seat: usize, origin: Origin, types: Vec<String>) {
        let at = self.holds.iter().position(|(of, _, _)| *of == seat);
        let old = at.map(|at| self.holds.remove(at));
        if let Some((_, Origin::Program(old), _)) = old {
            old.cancelled();
        }
        self.holds.push((seat, origin, types));
    }
}

impl GlobalDispatch<WlDataDeviceManager, ()> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Peer,
        new: New<WlDataDeviceManager>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        init.init(new, ());
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &WlDataDeviceManager,
        request: wl_data_device_manager::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Desk>,
    ) {
        use wl_data_device_manager::Request;
        match request {
            Request::CreateDataSource { id } => {
                let source = init.init(id, ());
                desk.data.sources.push((source, Vec::new()));
            }
            Request::GetDataDevice { id, seat } => {
                let seat: &usize = WlSeat::data(&seat).expect("a seat of the check");
                desk.data.devices.push((*seat, init.init(id, *seat)));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        source: &WlDataSource,
        request: wl_data_source::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        match request {
            wl_data_source::Request::Offer { mime_type } => {
                let mut each = desk.data.sources.iter_mut();
                let (_, types) = each.find(|(one, _)| one == source).expect("a source");
                types.push(mime_type);
            }
            wl_data_source::Request::SetActions { dnd_actions } => {
                let actions = dnd_actions.into_result().expect("known actions");
                desk.data.said.push(format!("allows {actions:?}"));
            }
            _ => {}
        }
    }

    fn destroyed(
        desk: &mut Desk,
        _: wayland_server::backend::ClientId,
        source: &WlDataSource,
        (): &(),
    ) {
        let is = |origin: &Origin| matches!(origin, Origin::Program(one) if one == source);
        desk.data.holds.retain(|(_, origin, _)| !is(origin));
        desk.data.sources.retain(|(one, _)| one != source);
    }
}

impl Dispatch<WlDataDevice, usize> for Desk {
    fn request(
        desk: &mut Desk,
        client: &Peer,
        _: &WlDataDevice,
        request: wl_data_device::Request,
        seat: &usize,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        let (source, serial) = match request {
            wl_data_device::Request::SetSelection { source, serial } => (source, serial),
            wl_data_device::Request::StartDrag {
                source,
                origin,
                icon,
                serial,
            } => {
                desk.data.started.push(Started {
                    source: source.expect("content"),
                    origin,
                    icon,
                    serial,
                });
                return;
            }
            _ => return,
        };
        desk.data.copies.push((*seat, serial));
        let Some(source) = source.filter(|_| !desk.data.refuses) else {
            return;
        };
        let mut each = desk.data.sources.iter();
        let (_, types) = each.find(|(one, _)| *one == source).expect("a source");
        let types = types.clone();
        desk.data.put(*seat, Origin::Program(source), types);
        let at = desk
            .surface_of_client(client)
            .expect("a client with a surface");
        if std::mem::take(&mut desk.data.blurs) {
            return desk.blur(*seat, at);
        }
        desk.tell_clipboard(*seat, at);
    }
}

impl Dispatch<WlDataOffer, Origin> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        offer: &WlDataOffer,
        request: wl_data_offer::Request,
        origin: &Origin,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        use wl_data_offer::Request;
        let said = match request {
            Request::Receive { mime_type, fd } => {
                desk.data.asked.push(mime_type.clone());
                return match origin {
                    Origin::Program(source) => source.send(mime_type, fd.as_fd()),
                    Origin::Check => desk.data.pipes.push(fd),
                };
            }
            Request::Accept { serial, mime_type } => format!("accept {serial} {mime_type:?}"),
            Request::SetActions {
                dnd_actions,
                preferred_action,
            } => {
                if let Origin::Program(source) = origin {
                    offer.action(DndAction::Copy);
                    source.action(DndAction::Copy);
                    desk.data.agreed.push(offer.clone());
                    return;
                }
                let copy = WEnum::Value(DndAction::Copy);
                if (dnd_actions, preferred_action) == (copy, copy) {
                    offer.action(DndAction::Copy);
                    desk.data.agreed.push(offer.clone());
                    String::from("copies")
                } else {
                    format!("wants {dnd_actions:?}, best {preferred_action:?}")
                }
            }
            Request::Finish if desk.data.agreed.contains(offer) => {
                if let Origin::Program(source) = origin {
                    source.dnd_finished();
                }
                String::from("finish")
            }
            Request::Finish => String::from("finish without an action"),
            _ => return,
        };
        desk.data.said.push(said);
    }
}

/// Starts the compositor of the check `name` with as many `seats`.
pub(crate) fn compositor(name: &str, seats: u32) -> Scripted {
    let compositor = Scripted::start(
        name,
        Offer {
            seats,
            data: 3,
            ..offer(&[PLAIN])
        },
    );
    send_keymap(&compositor, KEYMAP);
    compositor
}

/// Starts two apps on the compositor of the check `name`. The first one has the
/// keyboard since the serial 5.
pub(crate) fn pair(name: &str) -> (Scripted, Client, Client) {
    let compositor = compositor(name, 1);
    let mut one = app(&compositor, 0);
    let other = app(&compositor, 1);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut one);
    (compositor, one, other)
}

/// Starts an app that does what the check says, whose surface is numbered `at`.
pub(crate) fn app(compositor: &Scripted, at: usize) -> Client {
    let mut client = start_with(compositor, "copies", |_| {});
    shown(compositor, at);
    settle(compositor, &mut client);
    client
}

/// Tells `client` to do `what`, and returns what comes of it.
pub(crate) fn ask(client: &mut Client, what: &str) -> String {
    client.say(what);
    client.line().expect("the app answers")
}

/// Returns the pipe that the app asked the check to write into.
pub(crate) fn pipe(compositor: &Scripted) -> File {
    compositor.wait("nobody asked for the text", |desk| {
        (!desk.data.pipes.is_empty()).then_some(())
    });
    compositor.with(|desk| File::from(desk.data.pipes.remove(0)))
}

fn text_goes_from_one_app_to_another() -> Result<(), String> {
    let (compositor, mut one, mut other) = pair("text");
    assert_eq!(ask(&mut one, "copy one \u{1f642} text"), "copied true");
    compositor.with(|desk| {
        desk.blur(0, 0);
        desk.focus(0, 6, 1);
    });
    settle(&compositor, &mut other);
    assert_eq!(ask(&mut other, "paste"), "pasted one \u{1f642} text");
    assert_eq!(compositor.with(|desk| desk.data.asked.clone()), [TEXT]);

    assert_eq!(ask(&mut other, "copy later"), "copied true");
    compositor.with(|desk| {
        desk.blur(0, 1);
        desk.focus(0, 7, 0);
    });
    settle(&compositor, &mut one);
    assert_eq!(ask(&mut one, "paste"), "pasted later");
    let sources = compositor.with(|desk| desk.data.sources.len());
    assert_eq!(sources, 1, "the first copy is gone");
    assert!(one.finish() && other.finish());
    Ok(())
}

fn an_app_pastes_its_own_text_without_a_pipe() -> Result<(), String> {
    let compositor = compositor("own", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy mine"), "copied true");
    assert_eq!(ask(&mut client, "paste"), "pasted mine");
    assert_eq!(compositor.with(|desk| desk.data.asked.len()), 0);
    assert!(client.finish());
    Ok(())
}

fn a_secret_is_marked_as_one() -> Result<(), String> {
    const MARK: &str = "x-kde-passwordManagerHint";
    let compositor = compositor("secret", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    let marked = |compositor: &Scripted| {
        compositor.with(|desk| {
            let (_, _, types) = &desk.data.holds[0];
            types.iter().any(|one| one == MARK)
        })
    };
    assert_eq!(ask(&mut client, "copy plain"), "copied true");
    assert!(!marked(&compositor));
    assert_eq!(ask(&mut client, "secret hush"), "copied true");
    assert!(marked(&compositor));
    assert!(client.finish());
    Ok(())
}

fn a_copy_names_the_newest_press_of_its_seat() -> Result<(), String> {
    let compositor = compositor("newest", 1);
    let mut client = app(&compositor, 0);
    let copies = |compositor: &Scripted| compositor.with(|desk| desk.data.copies.clone());
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    ask(&mut client, "copy on the focus");
    assert_eq!(copies(&compositor), [(0, 5)]);

    compositor.with(|desk| {
        desk.type_from(0, 0, |keyboard, _| {
            keyboard.key(17, 0, A, KeyState::Pressed);
            keyboard.key(18, 0, A, KeyState::Released);
        });
    });
    assert_eq!(client.line().as_deref(), Some("key"));
    settle(&compositor, &mut client);
    ask(&mut client, "copy on a key");
    assert_eq!(copies(&compositor)[1..], [(0, 18)]);

    compositor.with(|desk| {
        desk.point(0, point_at(19, 5.0, 5.0));
        desk.point(0, |pointer, _| {
            pointer.button(3, 0, 0x110, ButtonState::Pressed)
        });
    });
    settle(&compositor, &mut client);
    ask(&mut client, "copy on a button");
    assert_eq!(
        copies(&compositor)[2..],
        [(0, 3)],
        "the newest, not the highest"
    );

    equip(&compositor, true);
    compositor.with(|desk| desk.touch(0, down(21, 0, 5.0, 5.0)));
    settle(&compositor, &mut client);
    ask(&mut client, "copy on a finger");
    assert_eq!(copies(&compositor)[3..], [(0, 21)]);
    assert!(client.finish());
    Ok(())
}

fn an_app_without_the_keyboard_copies_and_pastes_nothing() -> Result<(), String> {
    let compositor = compositor("blurred", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        desk.hold(0, 0);
        desk.blur(0, 0);
    });
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy text"), "copied false");
    assert_eq!(ask(&mut client, "paste"), "pasted nothing");
    let (copies, asked) = compositor.with(|desk| (desk.data.copies.len(), desk.data.asked.len()));
    assert_eq!((copies, asked), (0, 0));
    assert!(client.finish());
    Ok(())
}

fn a_copy_that_the_compositor_drops_fails() -> Result<(), String> {
    let compositor = compositor("drops-it", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy first"), "copied true");
    compositor.with(|desk| desk.data.refuses = true);
    assert_eq!(ask(&mut client, "copy second"), "copied false");
    assert_eq!(ask(&mut client, "paste"), "pasted first");
    assert!(client.finish());
    Ok(())
}

fn a_copy_that_loses_the_keyboard_meanwhile_stays() -> Result<(), String> {
    let compositor = compositor("blurs-it", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        desk.data.blurs = true;
    });
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy text"), "copied false");
    settle(&compositor, &mut client);
    let sources = compositor.with(|desk| desk.data.sources.len());
    assert_eq!(sources, 1, "the compositor has the text");
    compositor.with(|desk| desk.focus(0, 6, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "paste"), "pasted text");
    assert_eq!(compositor.with(|desk| desk.data.asked.len()), 0);
    assert!(client.finish());
    Ok(())
}

fn an_app_with_a_clipboard_binds_each_device_once() -> Result<(), String> {
    let compositor = compositor("once", 2);
    let client = app(&compositor, 0);
    equip(&compositor, true);
    assert_eq!(compositor.with(|desk| desk.devices()), (2, 2, 2));
    assert!(client.finish());
    Ok(())
}

fn images_go_from_one_app_to_another() -> Result<(), String> {
    let (compositor, mut one, mut other) = pair("images");
    assert_eq!(ask(&mut one, "image 700"), "copied true");
    assert_eq!(ask(&mut one, "picture"), "pasted picture 700 true");
    assert_eq!(compositor.with(|desk| desk.data.asked.len()), 0);
    compositor.with(|desk| {
        desk.blur(0, 0);
        desk.focus(0, 6, 1);
    });
    settle(&compositor, &mut other);
    assert_eq!(ask(&mut other, "picture"), "pasted picture 700 true");
    assert_eq!(ask(&mut other, "paste"), "pasted caption");
    let asked = compositor.with(|desk| desk.data.asked.clone());
    assert_eq!(asked, ["image/png", TEXT]);
    assert_eq!(ask(&mut other, "copy text"), "copied true");
    assert_eq!(ask(&mut other, "picture"), "pasted no picture");
    assert!(one.finish() && other.finish());
    Ok(())
}

fn an_app_goes_on_while_a_program_sends_half_an_image() -> Result<(), String> {
    let (compositor, mut client) = holding("half-images");
    let png = ["text/html", "image/bmp", "IMAGE/PNG"].map(String::from);
    compositor.with(move |desk| {
        desk.data.put(0, Origin::Check, png.to_vec());
        desk.tell_clipboard(0, 0);
    });
    settle(&compositor, &mut client);
    let bytes = encoded(300);
    for stays in [false, true] {
        client.say("picture");
        let mut writer = pipe(&compositor);
        let half = &bytes[..bytes.len() / 2];
        writer.write_all(half).expect("the app reads");
        settle(&compositor, &mut client);
        let writer = stays.then_some(writer);
        assert_says(&client, &["pasted no picture"]);
        if let Some(mut writer) = writer {
            assert!(writer.write_all(&bytes).is_err(), "the app let go of it");
        }
    }
    client.say("picture");
    pipe(&compositor)
        .write_all(&bytes)
        .expect("the app reads all of it");
    assert_says(&client, &["pasted picture 300 true"]);
    let asked = compositor.with(|desk| desk.data.asked.clone());
    assert_eq!(asked, ["IMAGE/PNG"; 3]);
    assert!(client.finish());
    Ok(())
}

fn an_app_that_ends_still_gives_all_of_its_image() -> Result<(), String> {
    let (compositor, mut one, mut other) = pair("image-ends");
    assert_eq!(ask(&mut one, "slow 300"), "copied true");
    compositor.with(|desk| {
        desk.blur(0, 0);
        desk.focus(0, 6, 1);
    });
    settle(&compositor, &mut other);
    other.say("picture");
    compositor.wait("nobody asked for the image", |desk| {
        (!desk.data.asked.is_empty()).then_some(())
    });
    settle(&compositor, &mut one);
    assert!(one.finish());
    assert_says(&other, &["pasted picture 300 true"]);
    assert!(other.finish());
    Ok(())
}

fn two_apps_share_an_image_on_a_real_compositor() -> Result<(), String> {
    share("share-image", "image 700", "copied true", |other| {
        ask(other, "picture") == "pasted picture 700 true"
            && ask(other, "paste") == "pasted caption"
    })
}

/// Starts an app that has the keyboard, for the check `name`, with something of the
/// check on the clipboard.
fn holding(name: &str) -> (Scripted, Client) {
    let compositor = compositor(name, 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        desk.hold(0, 0);
    });
    settle(&compositor, &mut client);
    (compositor, client)
}

fn a_program_that_never_sends_leaves_the_app_alone() -> Result<(), String> {
    let (compositor, mut client) = holding("silent");
    let since = Instant::now();
    client.say("paste");
    let mut writer = pipe(&compositor);
    writer.write_all(b"half").expect("the app reads");
    assert_eq!(client.line().as_deref(), Some("pasted nothing"));
    assert!(since.elapsed() < MOST, "{:?}", since.elapsed());
    settle(&compositor, &mut client);
    let late = writer.write_all(b"the rest");
    assert!(late.is_err(), "the app let go of the pipe");
    assert!(client.finish());
    Ok(())
}

fn a_program_that_never_stops_sending_leaves_the_app_alone() -> Result<(), String> {
    let (compositor, mut client) = holding("endless");
    let since = Instant::now();
    client.say("paste");
    let mut writer = pipe(&compositor);
    let sends = thread::spawn(move || {
        let part = vec![b'x'; 1 << 16];
        let mut sent = 0;
        while writer.write_all(&part).is_ok() {
            sent += part.len();
        }
        sent
    });
    assert_eq!(client.line().as_deref(), Some("pasted nothing"));
    assert!(since.elapsed() < MOST, "{:?}", since.elapsed());
    let sent = sends.join().expect("the program ends");
    assert!(sent <= (64 << 20) + (1 << 20), "{sent} bytes");
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn a_program_that_ends_before_it_sends_pastes_nothing() -> Result<(), String> {
    let (compositor, mut client) = holding("ends");
    client.say("paste");
    drop(pipe(&compositor));
    assert_eq!(client.line().as_deref(), Some("pasted nothing"));
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn keys_wait_for_a_paste_and_count_then() -> Result<(), String> {
    let (compositor, mut client) = holding("waits");
    client.say("paste");
    let mut writer = pipe(&compositor);
    compositor.with(|desk| {
        desk.type_from(0, 0, |keyboard, _| {
            keyboard.key(6, 0, A, KeyState::Pressed);
            keyboard.key(7, 0, A, KeyState::Released);
        });
    });
    thread::sleep(QUIET / 4);
    writer.write_all(b"slow").expect("the app reads");
    drop(writer);
    assert_eq!(client.line().as_deref(), Some("pasted slow"));
    assert_eq!(client.line().as_deref(), Some("key"));
    ask(&mut client, "copy after");
    let copies = compositor.with(|desk| desk.data.copies.clone());
    assert_eq!(copies, [(0, 7)]);
    assert!(client.finish());
    Ok(())
}

fn an_app_goes_on_while_a_program_sends_its_text() -> Result<(), String> {
    let (compositor, mut client) = holding("goes-on");
    client.say("read");
    let mut writer = pipe(&compositor);
    for part in ["sl", "ow"] {
        writer.write_all(part.as_bytes()).expect("the app reads");
        settle(&compositor, &mut client);
    }
    assert_eq!(ask(&mut client, "copy own"), "copied true");
    assert_eq!(ask(&mut client, "read"), "read own", "it needs no pipe");
    drop(writer);
    assert_says(&client, &["read slow"]);
    assert!(client.finish());
    Ok(())
}

fn a_program_that_stops_sending_ends_a_paste_that_nobody_waits_for() -> Result<(), String> {
    let (compositor, mut client) = holding("half-way");
    let since = Instant::now();
    client.say("read");
    let mut writer = pipe(&compositor);
    writer.write_all(b"half").expect("the app reads");
    assert_says(&client, &["read nothing"]);
    assert!(since.elapsed() < MOST, "{:?}", since.elapsed());
    assert!(writer.write_all(b"rest").is_err(), "the app let go of it");
    assert!(client.finish());
    Ok(())
}

fn each_seat_has_a_clipboard_of_its_own() -> Result<(), String> {
    let compositor = compositor("seats", 2);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy of the first"), "copied true");
    compositor.with(|desk| desk.focus(1, 6, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "paste"), "pasted nothing");
    assert_eq!(ask(&mut client, "copy of the second"), "copied true");
    let press = |desk: &mut Desk, seat| {
        desk.type_from(seat, 0, |keyboard, _| {
            keyboard.key(8, 0, A, KeyState::Released);
        });
    };
    compositor.with(move |desk| press(desk, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "paste"), "pasted of the first");
    compositor.with(move |desk| press(desk, 1));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "paste"), "pasted of the second");
    let copies = compositor.with(|desk| desk.data.copies.clone());
    assert_eq!(copies, [(0, 5), (1, 6)]);
    assert!(client.finish());
    Ok(())
}

fn a_seat_that_goes_takes_its_clipboard_along() -> Result<(), String> {
    let compositor = compositor("seat-goes", 2);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        desk.focus(1, 6, 0);
        desk.focus(0, 5, 0);
    });
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy text"), "copied true");
    compositor.with(Desk::unplug_seat);
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "paste"), "pasted nothing");
    let left = compositor.with(|desk| desk.data.sources.len());
    assert_eq!(left, 0, "its copy is gone");
    assert!(client.finish());
    Ok(())
}

fn an_app_with_a_clipboard_sleeps() -> Result<(), String> {
    let compositor = compositor("asleep", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| desk.focus(0, 5, 0));
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "copy text"), "copied true");
    settle(&compositor, &mut client);
    let all = |client: &Client| {
        let tasks = std::fs::read_dir(format!("/proc/{}/task", client.id()));
        let mut each: Vec<_> = tasks
            .expect("the client runs")
            .filter_map(|task| {
                let task = task.ok()?.path();
                let name = std::fs::read_to_string(task.join("comm")).ok()?;
                let status = std::fs::read_to_string(task.join("status")).ok()?;
                let mut lines = status.lines();
                let line = lines.find(|line| line.starts_with("voluntary_ctxt_switches"));
                Some((name, line?.to_owned()))
            })
            .collect();
        each.sort();
        each
    };
    let works = |(name, _): &(String, String)| name.starts_with("blocking-");
    let rests = wait_for(|| (!all(&client).iter().any(works)).then_some(()));
    assert!(rests.is_some(), "a thread for the message bus stays");
    thread::sleep(QUIET);
    let before = (wakes(&client), all(&client));
    thread::sleep(Duration::from_secs(2));
    assert_eq!((wakes(&client), all(&client)), before);
    assert!(client.finish());
    Ok(())
}

fn two_apps_share_text_on_a_real_compositor() -> Result<(), String> {
    share("share", "copy ある日", "copied true", |other| {
        ask(other, "paste") == "pasted ある日" && ask(other, "read") == "read ある日"
    })
}

/// The compositor lets a program copy that has no keyboard, through data control.
fn an_app_behind_another_one_copies_on_a_real_compositor() -> Result<(), String> {
    let session = Wayland::start("behind", &[("zwlr_layer_shell_v1", 4)])?;
    let mut one = Client::start(session.client(&this("copies")));
    assert_eq!(ask(&mut one, "copy before"), "copied true");
    let mut other = Client::start(session.client(&this("copies")));
    let arrived = wait_for(|| (ask(&mut other, "paste") == "pasted before").then_some(()));
    assert!(arrived.is_some(), "the first text does not arrive");
    assert_eq!(ask(&mut one, "copy after"), "copied true");
    let arrived = wait_for(|| (ask(&mut other, "paste") == "pasted after").then_some(()));
    assert!(
        arrived.is_some(),
        "the text of the app behind does not arrive"
    );
    assert_eq!(ask(&mut one, "image 200"), "copied true");
    let arrived = || (ask(&mut other, "picture") == "pasted picture 200 true").then_some(());
    let arrived = wait_for(arrived);
    assert!(
        arrived.is_some(),
        "the image of the app behind does not arrive"
    );
    assert!(other.finish() && one.finish());
    Ok(())
}

/// Starts two apps on a real compositor. The first one answers `done` to `says`,
/// and `arrives` tells whether the other one has the text.
pub(crate) fn share(
    name: &str,
    says: &str,
    done: &str,
    arrives: impl Fn(&mut Client) -> bool,
) -> Result<(), String> {
    let session = Wayland::start(name, &[("zwlr_layer_shell_v1", 4)])?;
    let start = || {
        let mut client = Client::start(session.client(&this("copies")));
        client.say("hello");
        skip_to(&client, "hello");
        client
    };
    let mut one = start();
    one.say(says);
    skip_to(&one, done);
    let mut other = start();
    let arrived = wait_for(|| arrives(&mut other).then_some(()));
    assert!(arrived.is_some(), "the text does not arrive");
    assert!(other.finish() && one.finish());
    Ok(())
}

/// Starts an app with a strip that watches drags, a second one that only takes
/// drops, and a popup of the first one, which the surfaces 0, 1 and 2 are.
fn zones(name: &str) -> (Scripted, Client) {
    let compositor = compositor(name, 1);
    let mut client = start_with(&compositor, "zones", |command| {
        if name == "panel-drop" {
            command.env("SMUDGE_DEVTOOLS", "1");
        }
    });
    shown(&compositor, 0);
    shown(&compositor, 1);
    client.say("popup");
    shown(&compositor, 2);
    settle(&compositor, &mut client);
    (compositor, client)
}

/// Returns what the clients said of the drags since the last time.
pub(crate) fn said_of_drags(compositor: &Scripted) -> Vec<String> {
    compositor.with(|desk| std::mem::take(&mut desk.data.said))
}

/// What a client says to a drag that it takes.
const TAKES: [&str; 2] = ["accept 40 Some(\"text/uri-list\")", "copies"];

fn a_file_drops_onto_a_strip() -> Result<(), String> {
    let (compositor, mut client) = zones("strip-drop");
    compositor.with(|desk| desk.drag(0, &["text/plain", FILES], (5.0, 6.0)));
    assert_says(&client, &["strip hears of []"]);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"# a note\r\nfile:///tmp/a%20b.txt\r\nfile:///tmp/c.txt\r\n")
        .expect("the app reads");
    drop(writer);
    assert_says(&client, &["strip hears of [\"a b.txt\", \"c.txt\"]"]);
    assert_eq!(said_of_drags(&compositor), TAKES);
    compositor.with(|desk| {
        desk.drag_on(7.0, 8.0);
        desk.let_go();
    });
    assert_says(
        &client,
        &[
            "strip hears of [\"a b.txt\", \"c.txt\"]",
            "strip hears of nothing",
            "strip gets [\"a b.txt\", \"c.txt\"] at 7 8",
        ],
    );
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor), ["finish"]);
    assert_eq!(compositor.with(|desk| desk.data.asked.clone()), [FILES]);
    assert!(client.finish());
    Ok(())
}

fn a_file_drops_onto_an_ordinary_window() -> Result<(), String> {
    let (compositor, mut client) = zones("window-drop");
    client.say("window");
    shown(&compositor, 3);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.drag(3, &[FILES], (9.0, 10.0)));
    assert_says(&client, &["window hears of []"]);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/a.txt\r\n")
        .expect("the app reads");
    drop(writer);
    assert_says(&client, &["window hears of [\"a.txt\"]"]);
    compositor.with(Desk::let_go);
    assert_says(
        &client,
        &["window hears of nothing", "window gets [\"a.txt\"] at 9 10"],
    );
    assert!(client.finish());
    Ok(())
}

fn a_file_goes_from_a_strip_to_its_popup_and_drops_there() -> Result<(), String> {
    let (compositor, mut client) = zones("popup-drop");
    compositor.with(|desk| desk.drag(0, &[FILES], (5.0, 6.0)));
    assert_says(&client, &["strip hears of []"]);
    drop(pipe(&compositor));
    compositor.with(|desk| {
        desk.drag_off();
        desk.drag(2, &[FILES], (3.0, 4.0));
    });
    assert_says(&client, &["strip hears of nothing", "popup hears of []"]);
    compositor.with(Desk::let_go);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/a.txt")
        .expect("the app reads");
    drop(writer);
    assert_says(
        &client,
        &["popup hears of nothing", "popup gets [\"a.txt\"] at 3 4"],
    );
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn a_list_is_read_early_only_where_the_app_watches_the_drag() -> Result<(), String> {
    let (compositor, mut client) = zones("lazy");
    compositor.with(|desk| {
        desk.drag(1, &[FILES], (5.0, 6.0));
        desk.drag_on(6.0, 6.0);
    });
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.data.asked.len()), 0);
    compositor.with(Desk::let_go);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/a.txt\r\n")
        .expect("the app reads");
    drop(writer);
    assert_says(&client, &["other gets [\"a.txt\"] at 6 6"]);
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor)[2..], ["finish"]);
    assert!(client.finish());
    Ok(())
}

fn a_drag_that_leaves_or_has_no_files_drops_nothing() -> Result<(), String> {
    let (compositor, mut client) = zones("no-files");
    compositor.with(|desk| {
        desk.drag(0, &["text/plain"], (5.0, 6.0));
        desk.let_go();
        desk.drag(0, &["text/plain"], (5.0, 6.0));
        desk.drag_off();
    });
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor), [""; 0], "it takes neither");
    compositor.with(|desk| {
        desk.drag(0, &[FILES], (5.0, 6.0));
        desk.drag_off();
    });
    assert_says(&client, &["strip hears of []", "strip hears of nothing"]);
    let mut writer = pipe(&compositor);
    settle(&compositor, &mut client);
    let late = writer.write_all(b"file:///tmp/a.txt\r\n");
    assert!(late.is_err(), "the app let go of the pipe");
    assert!(client.finish());
    Ok(())
}

/// Starts the clients of [`zones`] with a window that takes text too, the surface 3.
fn text_zone(name: &str) -> (Scripted, Client) {
    let (compositor, mut client) = zones(name);
    client.say("text");
    shown(&compositor, 3);
    settle(&compositor, &mut client);
    (compositor, client)
}

/// Answers the next question of the app with `bytes`.
fn give(compositor: &Scripted, bytes: &[u8]) {
    let mut writer = pipe(compositor);
    writer.write_all(bytes).expect("the app reads");
}

fn a_dragged_text_falls_where_the_app_takes_text() -> Result<(), String> {
    let (compositor, mut client) = text_zone("text-drop");
    let plain = ["text/html", "text/plain", TEXT];
    compositor.with(move |desk| desk.drag(3, &plain, (5.0, 6.0)));
    assert_says(&client, &["text is under a text true"]);
    settle(&compositor, &mut client);
    let accepts = format!("accept 40 Some({TEXT:?})");
    assert_eq!(said_of_drags(&compositor), [accepts.as_str(), "copies"]);
    compositor.with(Desk::let_go);
    give(&compositor, "https://one \u{1f642}".as_bytes());
    let fell = "text takes 16 \"https://one \u{1f642}\" [] at 5 6";
    assert_says(&client, &["text is under a text false", fell]);
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor), ["finish"]);
    assert_eq!(compositor.with(|desk| desk.data.asked.clone()), [TEXT]);

    compositor.with(move |desk| {
        desk.drag(3, &plain, (5.0, 6.0));
        desk.let_go();
    });
    let mut writer = pipe(&compositor);
    writer.write_all(b"half").expect("the app reads");
    assert_says(&client, &["text is under a text true"]);
    settle(&compositor, &mut client);
    let ended = wait_for(|| writer.write_all(b"x").is_err().then_some(()));
    assert!(ended.is_some(), "the app reads for ever");
    assert_says(&client, &["text is under a text false"]);
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor).len(), 2, "it did not take it");
    assert!(client.finish());
    Ok(())
}

fn links_are_told_from_files_and_text() -> Result<(), String> {
    let (compositor, mut client) = text_zone("links");
    let types = ["text/x-moz-url", FILES, "text/plain"];
    compositor.with(move |desk| desk.drag(3, &types, (5.0, 6.0)));
    assert_says(&client, &["text hears of []"]);
    give(&compositor, b"#a page\r\nhttps://example.org/\r\n");
    let over = ["text hears of nothing", "text is under a text true"];
    assert_says(&client, &over);
    compositor.with(Desk::let_go);
    let fell = "text takes 20 \"https://example.org/\" [\"https://example.org/\"] at 5 6";
    assert_says(&client, &["text is under a text false", fell]);
    settle(&compositor, &mut client);
    assert_eq!(said_of_drags(&compositor)[2..], ["finish"]);

    // A file wins over the link and the text beside it.
    compositor.with(move |desk| desk.drag(3, &types, (5.0, 6.0)));
    assert_says(&client, &["text hears of []"]);
    give(
        &compositor,
        b"https://example.org/\r\nfile:///tmp/a.txt\r\n",
    );
    assert_says(&client, &["text hears of [\"a.txt\"]"]);
    compositor.with(Desk::let_go);
    let fell = "text gets [\"a.txt\"] at 5 6";
    assert_says(&client, &["text hears of nothing", fell]);

    // A list that names nothing leaves the text.
    compositor.with(move |desk| desk.drag(3, &types, (5.0, 6.0)));
    assert_says(&client, &["text hears of []"]);
    give(&compositor, b"file://elsewhere/a\r\n");
    assert_says(&client, &over);
    compositor.with(Desk::let_go);
    give(&compositor, b"");
    give(&compositor, b"words");
    let fell = "text takes 5 \"words\" [] at 5 6";
    assert_says(&client, &["text is under a text false", fell]);
    assert!(client.finish());
    Ok(())
}

fn a_list_that_never_ends_drops_nothing_and_holds_nothing_up() -> Result<(), String> {
    let (compositor, mut client) = zones("stuck-list");
    compositor.with(|desk| desk.drag(1, &[FILES], (5.0, 6.0)));
    compositor.with(Desk::let_go);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/a.txt\r\n")
        .expect("the app reads");
    settle(&compositor, &mut client);
    assert!(
        writer.write_all(b"file").is_ok(),
        "the app answers meanwhile"
    );
    let ended = wait_for(|| writer.write_all(b"\r\n").is_err().then_some(()));
    assert!(ended.is_some(), "the app reads for ever");
    settle(&compositor, &mut client);
    assert_eq!(
        said_of_drags(&compositor),
        TAKES,
        "it did not take the drop"
    );
    assert!(client.finish());
    Ok(())
}

fn a_list_that_is_too_long_drops_nothing() -> Result<(), String> {
    let (compositor, mut client) = zones("long-list");
    compositor.with(|desk| desk.drag(0, &[FILES], (5.0, 6.0)));
    assert_says(&client, &["strip hears of []"]);
    let send_too_much = || {
        let mut writer = pipe(&compositor);
        let line = b"file:///tmp/a.txt\r\n".repeat(1 << 10);
        let sent = (0..1 << 10).take_while(|_| writer.write_all(&line).is_ok());
        let sent = sent.count() * line.len();
        assert!(sent <= (1 << 20) + (1 << 18), "{sent} bytes");
    };
    send_too_much();
    settle(&compositor, &mut client);
    compositor.with(Desk::let_go);
    send_too_much();
    assert_says(&client, &["strip hears of nothing"]);
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    assert_eq!(
        said_of_drags(&compositor),
        TAKES,
        "it did not take the drop"
    );
    assert!(client.finish());
    Ok(())
}

fn a_file_for_a_popup_that_closed_is_dropped_nowhere() -> Result<(), String> {
    let (compositor, mut client) = zones("gone-popup");
    compositor.with(|desk| {
        desk.drag(2, &[FILES], (3.0, 4.0));
        desk.let_go();
    });
    assert_says(&client, &["popup hears of []"]);
    let mut writer = pipe(&compositor);
    client.say("close");
    compositor.wait("the popup stays", |desk| {
        (!desk.surfaces[2].alive).then_some(())
    });
    writer
        .write_all(b"file:///tmp/a.txt\r\n")
        .expect("the app reads");
    drop(writer);
    compositor.wait("the app keeps the offer", |desk| {
        desk.data
            .agreed
            .iter()
            .all(|one| !one.is_alive())
            .then_some(())
    });
    settle(&compositor, &mut client);
    assert_eq!(
        said_of_drags(&compositor),
        TAKES,
        "the files arrived nowhere"
    );
    compositor.with(|desk| desk.drag(1, &[FILES], (5.0, 6.0)));
    compositor.with(Desk::let_go);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/b.txt\r\n")
        .expect("the app reads");
    drop(writer);
    assert_says(&client, &["other gets [\"b.txt\"] at 5 6"]);
    assert!(client.finish());
    Ok(())
}

fn a_drag_that_comes_while_a_paste_waits_shows_after_it() -> Result<(), String> {
    let (compositor, mut client) = zones("drag-waits");
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        desk.hold(0, 0);
    });
    settle(&compositor, &mut client);
    client.say("paste");
    let mut writer = pipe(&compositor);
    compositor.with(|desk| desk.drag(1, &[FILES], (5.0, 6.0)));
    compositor.with(|desk| desk.drag(0, &[FILES], (5.0, 6.0)));
    thread::sleep(QUIET / 4);
    writer.write_all(b"slow").expect("the app reads");
    drop(writer);
    assert_says(&client, &["pasted slow", "strip hears of []"]);
    assert!(client.finish());
    Ok(())
}

/// Presses a key on the first seat and then one on the second, which the app hears
/// together, with `serial` and the one after it.
pub(crate) fn press_both(desk: &mut Desk, serial: u32) {
    for seat in [0, 1] {
        desk.type_from(seat, 0, |keyboard, _| {
            keyboard.key(serial + seat as u32, 0, A, KeyState::Pressed);
        });
    }
}

fn a_key_acts_on_the_clipboard_of_its_own_seat() -> Result<(), String> {
    let compositor = compositor("two-seats", 2);
    let mut client = app(&compositor, 0);
    for (seat, serial, text) in [(0, 5, "of the first"), (1, 6, "of the second")] {
        compositor.with(move |desk| desk.focus(seat, serial, 0));
        settle(&compositor, &mut client);
        assert_eq!(ask(&mut client, &format!("copy {text}")), "copied true");
    }
    client.say("on a key paste");
    settle(&compositor, &mut client);
    compositor.with(|desk| press_both(desk, 7));
    assert_says(&client, &["pasted of the first", "key", "key"]);
    client.say("on a key copy again");
    settle(&compositor, &mut client);
    compositor.with(|desk| press_both(desk, 7));
    assert_says(&client, &["copied true", "key", "key"]);
    let copies = compositor.with(|desk| desk.data.copies.clone());
    assert_eq!(copies, [(0, 5), (1, 6), (0, 7)]);
    assert!(client.finish());
    Ok(())
}

#[cfg(feature = "_devtools")]
fn a_file_drops_beside_the_panel_that_has_the_keys() -> Result<(), String> {
    let (compositor, mut client) = zones("panel-drop");
    compositor.with(|desk| {
        desk.point(0, point_at(1, 40.0, 25.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.point(0, press(0x110, ButtonState::Released));
    });
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.drag(0, &[FILES], (5.0, 6.0)));
    assert_says(&client, &["strip hears of []"]);
    let mut writer = pipe(&compositor);
    writer
        .write_all(b"file:///tmp/a.txt\r\n")
        .expect("the app reads");
    drop(writer);
    assert_says(&client, &["strip hears of [\"a.txt\"]"]);
    compositor.with(Desk::let_go);
    assert_says(
        &client,
        &["strip hears of nothing", "strip gets [\"a.txt\"] at 5 6"],
    );
    assert!(client.finish());
    Ok(())
}

thread_local! {
    /// What the next key of the client does.
    static ON_KEY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Copies or pastes as `line` says, and returns whether it said that.
fn copies(line: &str) -> bool {
    let copy = |copied: Option<bool>| println!("copied {}", copied == Some(true));
    let (what, text) = line.split_once(' ').unwrap_or((line, ""));
    match what {
        "copy" => copy(clipboard::with(|slot| slot.try_set(text.to_owned()))),
        "secret" => copy(clipboard::with(|slot| {
            slot.try_set_sensitive(text.to_owned())
        })),
        "paste" => match clipboard::with(|slot| slot.get()).flatten() {
            Some(text) => println!("pasted {text}"),
            None => println!("pasted nothing"),
        },
        "on" => {
            let line = text.strip_prefix("a key ").expect("what the key does");
            ON_KEY.set(Some(line.to_owned()));
        }
        "read" => clipboard::read(|text| {
            println!("read {}", text.as_deref().unwrap_or("nothing"));
        }),
        "select" => {
            let selected = clipboard::with(|slot| Some(slot.selection()?.try_set(text.to_owned())));
            println!("selected {}", selected.flatten() == Some(true));
        }
        "middle" => clipboard::read_selection(|text| {
            println!("middle {}", text.as_deref().unwrap_or("nothing"));
        }),
        _ => return false,
    }
    true
}

thread_local! {
    /// The app's owner, which the popup and the window belong to.
    static SCOPE: RefCell<Option<Owner>> = const { RefCell::new(None) };
    static POPUP: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
}

/// Runs `run` where the app's first window opens others.
/// Returns an image of `side` by `side` pixels, which hardly gets shorter as a PNG.
fn picture(side: u32) -> Image {
    let mut state = side;
    let mut pixels = Vec::new();
    for _ in 0..side * side {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, red, green, blue] = state.to_le_bytes();
        pixels.extend([red, green, blue, 255]);
    }
    Image::from_premultiplied_rgba(side, side, pixels).expect("an image")
}

/// Copies an image of `side` by `side` pixels with a text into the clipboard of nobody,
/// and returns what it holds then.
fn copied(side: u32) -> CopiedImage {
    /// Keeps what an app copies.
    struct Keeps(Rc<RefCell<Option<CopiedImage>>>);

    impl Clipboard for Keeps {
        fn get(&mut self) -> Option<String> {
            None
        }

        fn set(&mut self, _text: String) {}

        fn try_set_image(&mut self, copy: CopiedImage) -> bool {
            self.0.replace(Some(copy));
            true
        }
    }

    let kept = Rc::default();
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    harness
        .app()
        .set_clipboard(Box::new(Keeps(Rc::clone(&kept))));
    harness.app().configure(|_| {
        assert!(copy_image_with_text(&picture(side), "caption"));
    });
    kept.take().expect("the image was copied")
}

/// Returns that image as a PNG.
pub(crate) fn encoded(side: u32) -> Vec<u8> {
    let copied = copied(side);
    (copied.encode)(&copied.image).expect("it encodes")
}

/// What [`encode_late`] returns.
static LATE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Takes as long as for an image that is very large.
fn encode_late(_: &Image) -> Option<Vec<u8>> {
    thread::sleep(Duration::from_millis(300));
    LATE.lock().ok().map(|late| late.clone())
}

/// Copies or pastes an image as the `line` of a check says.
pub(crate) fn pictures(line: &str) -> bool {
    let side = |side: &str| side.parse().expect("a number");
    match line.split_once(' ').unwrap_or((line, "")) {
        ("image", size) => {
            let done = copy_image_with_text(&picture(side(size)), "caption");
            println!("copied {done}");
        }
        ("slow", size) => {
            *LATE.lock().expect("nobody else has it") = encoded(side(size));
            let copy = CopiedImage {
                encode: encode_late,
                ..copied(side(size))
            };
            let done = clipboard::with(|own| own.try_set_image(copy));
            println!("copied {}", done == Some(true));
        }
        ("picture", _) => paste_image(|image| match image {
            Some(image) => {
                let is_same = image.pixels() == picture(image.width()).pixels();
                println!("pasted picture {} {is_same}", image.height());
            }
            None => println!("pasted no picture"),
        }),
        _ => return false,
    }
    true
}

fn in_scope<T>(run: impl FnOnce() -> T) -> T {
    let scope = SCOPE.with_borrow(Clone::clone);
    scope.expect("the app runs").with(run)
}

/// Opens or closes a window as `line` says, and returns whether it said that.
fn moves(line: &str) -> bool {
    match line {
        "popup" => {
            let place = PopupPlace::new(Rect::new(0.0, 0.0, 60.0, 32.0));
            let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
            let popup = in_scope(|| {
                window::open(attributes, || {
                    panel()
                        .width(px(50.0))
                        .height(px(30.0))
                        .child(zone("popup", true))
                })
            });
            POPUP.set(Some(popup));
        }
        "text" => {
            let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
            in_scope(|| window::open(attributes, || takes_text(zone("text", true), "text")));
        }
        "window" => {
            let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
            in_scope(|| window::open(attributes, || zone("window", true)));
        }
        "close" => POPUP.take().expect("a popup").close(),
        _ => return false,
    }
    true
}

/// A strip that takes the keyboard when a person clicks it.
fn strip() -> WindowAttributes {
    let layer = LayerAttributes::new().keyboard(KeyboardInteractivity::OnDemand);
    WindowAttributes::new()
        .size(Size::new(300.0, 32.0))
        .layer(layer)
}

/// A place that says which files are dropped on it, and which are over it when it
/// `watches` them.
fn zone(name: &'static str, watches: bool) -> Element<Panel> {
    let names = |files: &[DroppedFile]| {
        let names: Vec<_> = files.iter().map(|file| file.name().to_owned()).collect();
        format!("{names:?}")
    };
    let zone = panel().width(pct(100.0)).height(pct(100.0));
    let zone = zone.on_file_drop(move |files, at| {
        println!("{name} gets {} at {} {}", names(files), at.x, at.y);
    });
    if !watches {
        return zone;
    }
    zone.on_file_hover(move |files| match files {
        Some(files) => println!("{name} hears of {}", names(files)),
        None => println!("{name} hears of nothing"),
    })
}

/// Lets `zone` also say which text is dropped on it or over it.
pub(crate) fn takes_text(zone: Element<Panel>, name: &'static str) -> Element<Panel> {
    zone.on_text_hover(move |is_over| println!("{name} is under a text {is_over}"))
        .on_text_drop(move |dropped, at| {
            let (length, links) = (dropped.text().len(), dropped.links());
            let text: String = dropped.text().chars().take(40).collect();
            println!(
                "{name} takes {length} {text:?} {links:?} at {} {}",
                at.x, at.y
            );
        })
}

/// Runs as the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let is_own = |name: &str| {
        let path = std::env::var_os(name).map(PathBuf::from);
        path.is_some_and(|path| path.starts_with(env!("CARGO_TARGET_TMPDIR")))
    };
    if !["copies", "zones", "hides-files"].contains(&name) {
        return None;
    }
    assert!(is_own("XDG_RUNTIME_DIR"), "a clipboard of someone else");
    let named = std::env::var("WAYLAND_DISPLAY").expect("a compositor");
    assert!(!named.contains('/'), "a clipboard of someone else");
    assert!(
        std::env::var_os("DISPLAY").is_none(),
        "a clipboard of someone else"
    );
    if name == "zones" {
        return Some(exit(run_with(
            strip(),
            || {
                SCOPE.set(Owner::current());
                window::open(strip(), || zone("other", false));
                zone("strip", true)
            },
            |_| listen_for(|line| moves(line) || copies(line)),
        )));
    }
    if name == "hides-files" {
        let build = || {
            let zone = zone("window", true).focusable().autofocus();
            zone.on_pointer_down(|_| println!("down"))
                .on_press(|| println!("clicked"))
        };
        let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
        let turns = |line: &str| {
            let turned = ["hide", "show"].contains(&line);
            if turned {
                window::set_visible(line == "show");
            }
            turned
        };
        return Some(exit(run_with(attributes, build, move |_| {
            listen_for(move |line| turns(line) || pictures(line) || copies(line));
        })));
    }
    let window: WindowAttributes = overlay().size(Size::new(300.0, 100.0));
    let build = || {
        let field = panel().width(px(300.0)).height(pct(100.0)).focusable();
        field.autofocus().on_key(|event| {
            if event.pressed {
                if let Some(line) = ON_KEY.take() {
                    copies(&line);
                }
                println!("key");
            }
            Handled::Yes
        })
    };
    Some(exit(run_with(window, build, |_| {
        listen_for(|line| pictures(line) || copies(line));
    })))
}
