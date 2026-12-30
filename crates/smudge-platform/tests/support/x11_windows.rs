//! What an app and the window manager do with a window on an X server.
//!
//! The checks play the window manager themselves where they read what an app asks of it.

use std::cell::RefCell;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_core::window::{
    self, Capability, FitContent, PopupPlace, ResizeEdge, SurfaceRole, ToplevelKind,
    WindowAttributes, WindowLevel,
};
use smudge_platform::handle::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use smudge_platform::handle::{portal_parent, with_window_handles};
use smudge_platform::run_with;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};
use x11rb::protocol::shape::{ConnectionExt as _, SK};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux,
    ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, PropMode, Window,
};
use x11rb::rust_connection::{DefaultStream, RustConnection};
use x11rb::wrapper::ConnectionExt as _;

use crate::keys::skip_to;
use crate::layers::{exit, listen_for};
use crate::linux::{Check, this};
use crate::server::{Client, Wayland, wait_for};
use crate::x11::Bare;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_window_manager_hears_what_an_x11_window_asks_for",
        a_window_manager_hears_what_an_x11_window_asks_for,
    ),
    (
        "a_window_manager_knows_an_x11_window_before_it_shows",
        a_window_manager_knows_an_x11_window_before_it_shows,
    ),
    (
        "an_x11_window_opens_where_no_compositor_can_be_reached",
        an_x11_window_opens_where_no_compositor_can_be_reached,
    ),
    (
        "a_dialog_library_gets_the_number_of_an_x11_window",
        a_dialog_library_gets_the_number_of_an_x11_window,
    ),
    (
        "an_x11_window_opens_as_large_as_its_content_and_follows_it",
        an_x11_window_opens_as_large_as_its_content_and_follows_it,
    ),
    (
        "an_x11_window_obeys_the_app_without_a_window_manager",
        an_x11_window_obeys_the_app_without_a_window_manager,
    ),
    (
        "an_x11_window_has_the_scale_of_its_monitor",
        an_x11_window_has_the_scale_of_its_monitor,
    ),
    (
        "an_x11_window_stays_above_and_out_of_the_lists",
        an_x11_window_stays_above_and_out_of_the_lists,
    ),
];

/// What a window manager says that it can do.
const ABILITIES: &[&str] = &[
    "_NET_ACTIVE_WINDOW",
    "_NET_WM_MOVERESIZE",
    "_NET_WM_STATE",
    "_NET_WM_STATE_ABOVE",
    "_NET_WM_STATE_DEMANDS_ATTENTION",
    "_NET_WM_STATE_FULLSCREEN",
    "_NET_WM_STATE_MAXIMIZED_HORZ",
    "_NET_WM_STATE_MAXIMIZED_VERT",
    "_NET_WM_STATE_SKIP_TASKBAR",
    "_GTK_SHOW_WINDOW_MENU",
];

/// A connection that knows the names of things.
pub(crate) struct Eyes<'a> {
    connection: &'a RustConnection,
    root: Window,
}

impl Eyes<'_> {
    pub(crate) fn atom(&self, name: &str) -> Atom {
        let atom = self.connection.intern_atom(false, name.as_bytes());
        let atom = atom.expect("the server listens").reply();
        atom.expect("the server has names").atom
    }

    fn name(&self, atom: Atom) -> String {
        let name = self.connection.get_atom_name(atom);
        let name = name.expect("the server listens").reply();
        name.map_or_else(
            |_| atom.to_string(),
            |name| String::from_utf8_lossy(&name.name).into_owned(),
        )
    }

    /// Returns the numbers in the property `name` of `window`.
    pub(crate) fn numbers(&self, window: Window, name: &str) -> Vec<u32> {
        let name = self.atom(name);
        let any = AtomEnum::ANY;
        let value = self
            .connection
            .get_property(false, window, name, any, 0, 1 << 20);
        let value = value.expect("the server listens").reply();
        let value = value.expect("the window is there");
        value.value32().into_iter().flatten().collect()
    }

    /// Returns the states of `window`, sorted.
    pub(crate) fn states(&self, window: Window) -> Vec<String> {
        let states = self.numbers(window, "_NET_WM_STATE").into_iter();
        let mut states: Vec<_> = states.map(|state| self.name(state)).collect();
        states.sort();
        states
    }

    /// Says for the window manager what it can do.
    fn manage(&self) -> Window {
        let own = self.connection.generate_id().expect("a number is free");
        let connection = self.connection;
        let made = connection.create_window(
            0,
            own,
            self.root,
            -10,
            -10,
            1,
            1,
            0,
            x11rb::protocol::xproto::WindowClass::INPUT_ONLY,
            0,
            &Default::default(),
        );
        made.expect("the server listens");
        let check = self.atom("_NET_SUPPORTING_WM_CHECK");
        let abilities: Vec<_> = ABILITIES.iter().map(|name| self.atom(name)).collect();
        let supported = self.atom("_NET_SUPPORTED");
        let set = |window, name, kind, values: &[u32]| {
            let set = connection.change_property32(PropMode::REPLACE, window, name, kind, values);
            set.expect("the server listens")
                .check()
                .expect("the window is there");
        };
        set(own, check, AtomEnum::WINDOW, &[own]);
        set(self.root, supported, AtomEnum::ATOM, &abilities);
        set(self.root, check, AtomEnum::WINDOW, &[own]);
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        let hears = connection.change_window_attributes(self.root, &hears);
        hears
            .expect("the server listens")
            .check()
            .expect("the root window is there");
        own
    }

    /// Waits for the next thing that an app asks the window manager.
    fn asked(&self) -> (String, [u32; 5]) {
        let asked = wait_for(|| {
            while let Some(event) = self.connection.poll_for_event().expect("the server lives") {
                if let Event::ClientMessage(message) = event
                    && message.format == 32
                {
                    return Some(message);
                }
            }
            None
        });
        let ClientMessageEvent { type_, data, .. } = asked.expect("the app asks for something");
        (self.name(type_), data.as_data32())
    }
}

pub(crate) fn eyes(bare: &Bare) -> Eyes<'_> {
    Eyes {
        connection: &bare.connection,
        root: bare.root,
    }
}

/// Returns the first window on `bare`, once it shows.
fn window_on(bare: &Bare) -> Window {
    wait_for(|| bare.windows().first().copied()).expect("the window shows")
}

fn a_window_manager_hears_what_an_x11_window_asks_for() -> Result<(), String> {
    let bare = Bare::start("asks-x11")?;
    let eyes = eyes(&bare);
    let mut client = Client::start(bare.command("obeys"));
    skip_to(&client, "can nothing");
    let window = window_on(&bare);
    let manager = eyes.manage();
    skip_to(
        &client,
        "can Maximize Minimize Fullscreen WindowMenu Level TaskbarExclusion DialogParent",
    );
    let mut expect = |line: &str, name: &str, data: [u32; 5]| {
        client.say(line);
        assert_eq!(eyes.asked(), (name.to_owned(), data), "{line}");
    };
    let state = "_NET_WM_STATE";
    let named = |name: &str| eyes.atom(name);
    let large = [
        named("_NET_WM_STATE_MAXIMIZED_VERT"),
        named("_NET_WM_STATE_MAXIMIZED_HORZ"),
    ];
    expect("maximize", state, [1, large[0], large[1], 1, 0]);
    expect("maximize", state, [0, large[0], large[1], 1, 0]);
    let whole = named("_NET_WM_STATE_FULLSCREEN");
    expect("cover", state, [1, whole, 0, 1, 0]);
    expect("uncover", state, [0, whole, 0, 1, 0]);
    let (above, below) = (named("_NET_WM_STATE_ABOVE"), named("_NET_WM_STATE_BELOW"));
    expect("above", state, [1, above, 0, 1, 0]);
    assert_eq!(eyes.asked().1, [0, below, 0, 1, 0]);
    let lists = [
        named("_NET_WM_STATE_SKIP_TASKBAR"),
        named("_NET_WM_STATE_SKIP_PAGER"),
    ];
    expect("unlist", state, [1, lists[0], lists[1], 1, 0]);
    let calls = named("_NET_WM_STATE_DEMANDS_ATTENTION");
    expect("call", state, [1, calls, 0, 1, 0]);
    expect("minimize", "WM_CHANGE_STATE", [3, 0, 0, 0, 0]);

    bare.point(30, 40);
    bare.fake(BUTTON_PRESS_EVENT, 1, (0, 0));
    skip_to(&client, "down");
    client.say("move");
    let move_resize = "_NET_WM_MOVERESIZE";
    assert_eq!(eyes.asked(), (move_resize.into(), [30, 40, 8, 1, 1]));
    let pointer = bare.connection.grab_pointer(
        false,
        bare.root,
        EventMask::NO_EVENT,
        x11rb::protocol::xproto::GrabMode::ASYNC,
        x11rb::protocol::xproto::GrabMode::ASYNC,
        x11rb::NONE,
        x11rb::NONE,
        x11rb::CURRENT_TIME,
    );
    let pointer = pointer.expect("the server listens").reply();
    let status = pointer.expect("the server has a pointer").status;
    assert_eq!(u8::from(status), 0, "the app keeps the pointer");
    bare.connection
        .ungrab_pointer(x11rb::CURRENT_TIME)
        .expect("the server listens");
    bare.fake(BUTTON_RELEASE_EVENT, 1, (0, 0));
    bare.fake(BUTTON_PRESS_EVENT, 1, (0, 0));
    skip_to(&client, "down");
    client.say("resize");
    assert_eq!(eyes.asked(), (move_resize.into(), [30, 40, 4, 1, 1]));
    bare.fake(BUTTON_RELEASE_EVENT, 1, (0, 0));
    client.say("move");
    client.say("menu");
    let (name, data) = eyes.asked();
    assert_eq!(name, "_GTK_SHOW_WINDOW_MENU", "nothing is pressed");
    assert_eq!(data[1..], [30, 40, 0, 0]);
    client.say("focus");
    let (name, data) = eyes.asked();
    assert_eq!((&*name, data[0]), ("_NET_ACTIVE_WINDOW", 1));
    assert_ne!(data[1], 0, "the time of the last press is missing");

    // The window manager answers, as one does that maximized the window.
    let set = bare.connection.change_property32(
        PropMode::REPLACE,
        window,
        named(state),
        AtomEnum::ATOM,
        &large,
    );
    set.expect("the server listens")
        .check()
        .expect("the window is there");
    skip_to(&client, "maximized true");
    bare.connection
        .delete_property(window, named(state))
        .expect("the server listens")
        .check()
        .expect("the window is there");
    skip_to(&client, "maximized false");

    // Any program can fill the property with anything.
    let junk: Vec<u32> = (0..100_000).collect();
    for name in [state, "_NET_FRAME_EXTENTS", "_NET_WM_STATE_ABOVE"] {
        let kind = AtomEnum::ATOM;
        let set =
            bare.connection
                .change_property32(PropMode::REPLACE, window, named(name), kind, &junk);
        set.expect("the server listens");
    }
    bare.connection
        .destroy_window(manager)
        .expect("the server listens");
    bare.connection
        .delete_property(bare.root, named("_NET_SUPPORTED"))
        .expect("the server listens")
        .check()
        .expect("the root window is there");
    skip_to(&client, "can nothing");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_opens_where_no_compositor_can_be_reached() -> Result<(), String> {
    let bare = Bare::start("reaches-x11")?;
    for (name, value) in [
        ("WAYLAND_DISPLAY", ""),
        ("WAYLAND_DISPLAY", "wayland-of-nobody"),
        ("WAYLAND_SOCKET", "none"),
    ] {
        let mut command = bare.command("obeys");
        command.env(name, value);
        let client = Client::start(command);
        window_on(&bare);
        assert!(client.finish(), "{name} is {value:?}");
        let gone = wait_for(|| bare.windows().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays");
    }
    if cfg!(feature = "wayland") {
        let start = |name: &str| {
            let mut command = bare.command(name);
            command.env("WAYLAND_DISPLAY", "wayland-of-nobody");
            Client::start(command)
        };
        let shell = start("strips");
        window_on(&bare);
        assert!(shell.finish(), "the shell ended with an error");
        let mut locker = start("early-locker");
        skip_to(&locker, "lock: Err(Unsupported)");
        locker.say("leave");
        assert!(locker.finish(), "the locker ended with an error");
    }
    Ok(())
}

fn a_dialog_library_gets_the_number_of_an_x11_window() -> Result<(), String> {
    let bare = Bare::start("lent-x11")?;
    let mut client = Client::start(bare.command("obeys"));
    let window = window_on(&bare);
    let known = format!("x11:{window:x} and {window} on screen 0");
    client.say("parent");
    skip_to(&client, &format!("window has {known}"));
    client.say("popup");
    let shows = wait_for(|| (bare.windows().len() == 2).then_some(()));
    assert!(shows.is_some(), "the popup never shows");
    client.say("popup parent");
    let (lines, last) = client.until(|line| line.starts_with("popup has"));
    let last = last.unwrap_or_else(|| panic!("{lines:#?}"));
    let start = format!("popup has x11:{window:x} and ");
    assert!(last.starts_with(&start), "{last}");

    client.say("hide");
    let hidden = wait_for(|| bare.windows().is_empty().then_some(()));
    assert!(hidden.is_some(), "the window stays");
    client.say("parent");
    skip_to(
        &client,
        "window has  and the underlying handle is not available",
    );
    client.say("show");
    let again = wait_for(|| bare.windows().into_iter().find(|one| *one != window));
    let again = again.expect("the window comes back");
    client.say("parent");
    skip_to(
        &client,
        &format!("window has x11:{again:x} and {again} on screen 0"),
    );
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_window_manager_knows_an_x11_window_before_it_shows() -> Result<(), String> {
    let bare = Bare::start("knows-x11")?;
    let eyes = eyes(&bare);
    eyes.manage();
    let mut client = Client::start(bare.command("obeys"));
    let parent = window_on(&bare);
    client.say("dialog");
    let dialog = wait_for(|| {
        let windows = bare.windows();
        windows.into_iter().find(|window| *window != parent)
    });
    let dialog = dialog.expect("the dialog shows");
    assert_eq!(eyes.numbers(dialog, "WM_TRANSIENT_FOR"), [parent]);
    let kinds = eyes.numbers(dialog, "_NET_WM_WINDOW_TYPE");
    assert_eq!(kinds, [eyes.atom("_NET_WM_WINDOW_TYPE_DIALOG")]);
    let states = [
        "_NET_WM_STATE_ABOVE",
        "_NET_WM_STATE_FULLSCREEN",
        "_NET_WM_STATE_MODAL",
        "_NET_WM_STATE_SKIP_PAGER",
        "_NET_WM_STATE_SKIP_TASKBAR",
    ];
    assert_eq!(eyes.states(dialog), states);
    assert_eq!(eyes.numbers(dialog, "_MOTIF_WM_HINTS"), [2, 0, 0, 0, 0]);
    let icon = eyes.numbers(dialog, "_NET_WM_ICON");
    assert_eq!(icon, [2, 2, 0xffff_0000, 0, 0x8000_00ff, 0]);
    assert!(eyes.numbers(parent, "_NET_WM_ICON").is_empty());

    client.say("icon");
    let icon = wait_for(|| {
        let icon = eyes.numbers(parent, "_NET_WM_ICON");
        (!icon.is_empty()).then_some(icon)
    });
    let icon = icon.expect("the window gets an icon");
    assert_eq!(
        (icon[0], icon[1]),
        (256, 256),
        "a large one is made smaller"
    );
    let small = 2 + 256 * 256;
    assert_eq!((icon[small], icon[small + 1]), (48, 48));
    assert_eq!(icon.len(), small + 2 + 48 * 48);

    client.say("hide");
    let hidden = wait_for(|| (bare.windows() == [dialog]).then_some(()));
    assert!(hidden.is_some(), "the window stays");
    client.say("show");
    let again = wait_for(|| bare.windows().into_iter().find(|window| *window != dialog));
    let again = again.expect("the window comes back");
    assert_eq!(eyes.numbers(dialog, "WM_TRANSIENT_FOR"), [again]);
    assert_eq!(eyes.numbers(again, "_NET_WM_ICON"), icon);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_opens_as_large_as_its_content_and_follows_it() -> Result<(), String> {
    let bare = Bare::start("fits-x11")?;
    let mut client = Client::start(bare.command("fits"));
    let size = |window: Window| {
        let place = bare.connection.get_geometry(window);
        let place = place.expect("the server listens").reply();
        let place = place.expect("the window is there");
        (place.width, place.height)
    };
    let window = window_on(&bare);
    assert_eq!(size(window), (90, 50), "as it shows for the first time");
    client.say("120");
    let grown = wait_for(|| (size(window) == (120, 50)).then_some(()));
    assert!(grown.is_some(), "{:?}", size(window));
    client.say("5000");
    let grown = wait_for(|| (size(window) == (200, 50)).then_some(()));
    assert!(grown.is_some(), "{:?}", size(window));

    client.say("open");
    let second = wait_for(|| bare.windows().into_iter().find(|one| *one != window));
    assert_eq!(size(second.expect("it opens")), (60, 40));
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// Shows a window that is as large as a box, whose width the lines of the check give.
fn fits() -> ExitCode {
    let width = RwSignal::new(90.0);
    let shown = width.clone();
    let attributes = WindowAttributes::new()
        .size(Size::new(200.0, 100.0))
        .app_id("fits")
        .fit_content(FitContent::Always);
    let second = attributes.clone();
    let build = move || panel().width(move || px(shown.get())).height(px(50.0));
    let set = move |line: &str| {
        if line == "open" {
            let build = || panel().size(Size::new(60.0, 40.0));
            let _ = window::open(second.clone(), build);
            return true;
        }
        line.parse().map(|wanted| width.set(wanted)).is_ok()
    };
    exit(run_with(attributes, build, |_| listen_for(set)))
}

fn an_x11_window_obeys_the_app_without_a_window_manager() -> Result<(), String> {
    let bare = Bare::start("obeys-x11")?;
    let mut client = Client::start(bare.command("obeys"));
    skip_to(&client, "size 200 100 at 1");
    let window = window_on(&bare);
    client.say("place 120 90");
    skip_to(&client, "at 120 90");
    client.say("size 240 130");
    skip_to(&client, "size 240 130 at 1");
    client.say("size 9000 130");
    skip_to(&client, "size 300 130 at 1");

    let parts = || {
        let parts = bare.connection.shape_get_rectangles(window, SK::INPUT);
        let parts = parts.expect("the server listens").reply();
        let parts = parts.expect("the window is there").rectangles;
        let each = parts.iter();
        each.map(|one| (one.x, one.y, one.width, one.height))
            .collect::<Vec<_>>()
    };
    client.say("clicks");
    let some = wait_for(|| (parts() == [(10, 20, 30, 40)]).then_some(()));
    assert!(some.is_some(), "{:?}", parts());
    client.say("hide");
    let gone = wait_for(|| bare.windows().is_empty().then_some(()));
    assert!(gone.is_some(), "the window stays");
    client.say("place 150 70");
    client.say("show");
    skip_to(&client, "at 150 70");
    let window = window_on(&bare);
    let parts = bare.connection.shape_get_rectangles(window, SK::INPUT);
    let parts = parts.expect("the server listens").reply();
    let parts = parts.expect("the window is there").rectangles;
    assert_eq!(parts.len(), 1, "it forgot what takes clicks");
    let place = bare.connection.get_geometry(window);
    let place = place.expect("the server listens").reply();
    let place = place.expect("the window is there");
    assert_eq!((place.x, place.y), (150, 70));
    assert_eq!((place.width, place.height), (300, 130));

    client.say("focus");
    skip_to(&client, "focused true");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_has_the_scale_of_its_monitor() -> Result<(), String> {
    let bare = Bare::start("scales-x11")?;
    let eyes = eyes(&bare);
    let connection = &bare.connection;
    let old = connection.randr_get_monitors(bare.root, true);
    let old = old.expect("the server listens").reply();
    let old = old.expect("the server has monitors").monitors;
    let monitor = |name: &str, x: i16, width_in_millimeters: u32, height: u32| MonitorInfo {
        name: eyes.atom(name),
        primary: x == 0,
        automatic: false,
        x,
        y: 0,
        width: 400,
        height: 600,
        width_in_millimeters,
        height_in_millimeters: height,
        outputs: if x == 0 {
            old[0].outputs.clone()
        } else {
            Vec::new()
        },
    };
    // 400 by 600 pixels at 96 and at 192 dots per inch.
    for one in [monitor("plain", 0, 106, 159), monitor("dense", 400, 53, 79)] {
        let set = connection.randr_set_monitor(bare.root, one);
        set.expect("the server listens")
            .check()
            .map_err(|error| error.to_string())?;
    }
    let mut client = Client::start(bare.command("obeys"));
    skip_to(&client, "size 200 100 at 1");
    skip_to(&client, "monitors plain 1, dense 2");
    let window = window_on(&bare);
    let moves = |x: i32| {
        let place = ConfigureWindowAux::new().x(x).y(10);
        connection
            .configure_window(window, &place)
            .expect("the server listens")
            .check()
            .expect("the window is there");
    };
    let extent = || {
        let place = connection.get_geometry(window);
        let place = place.expect("the server listens").reply();
        let place = place.expect("the window is there");
        (place.width, place.height)
    };
    moves(400);
    skip_to(&client, "size 200 100 at 2");
    let grown = wait_for(|| (extent() == (400, 200)).then_some(()));
    assert!(grown.is_some(), "{:?}", extent());
    moves(100);
    skip_to(&client, "size 200 100 at 1");
    let shrunk = wait_for(|| (extent() == (200, 100)).then_some(()));
    assert!(shrunk.is_some(), "{:?}", extent());

    let set = connection.change_property8(
        PropMode::REPLACE,
        bare.root,
        AtomEnum::RESOURCE_MANAGER,
        AtomEnum::STRING,
        b"Xft.dpi: 144\n",
    );
    set.expect("the server listens")
        .check()
        .expect("the root window is there");
    skip_to(&client, "size 200 100 at 1.5");
    client.say("far");
    skip_to(&client, "at 300 20");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_window_stays_above_and_out_of_the_lists() -> Result<(), String> {
    let session = Wayland::start("levels-x11", &[("zwlr_layer_shell_v1", 4)])?;
    let command = session.x11_client(&this("obeys"))?;
    let number = command.get_envs().find(|(name, _)| *name == "DISPLAY");
    let number = number.and_then(|(_, value)| value?.to_str()?.strip_prefix(':'));
    let number = number.expect("the X server has a number");
    let socket = session.temporary().join(format!(".X11-unix/X{number}"));
    let stream = UnixStream::connect(socket).map_err(|error| error.to_string())?;
    let (stream, _) = DefaultStream::from_unix_stream(stream).map_err(|error| error.to_string())?;
    let connection = RustConnection::connect_to_stream(stream, 0);
    let connection = connection.map_err(|error| error.to_string())?;
    let root = connection.setup().roots[0].root;
    let eyes = Eyes {
        connection: &connection,
        root,
    };
    let mut client = Client::start(command);
    skip_to(&client, "size 200 100 at 1");
    let window = wait_for(|| eyes.numbers(root, "_NET_CLIENT_LIST").first().copied());
    let window = window.expect("the window manager lists the window");
    let mut becomes = |line: &str, state: &str, has: bool| {
        client.say(line);
        let has_it = || eyes.states(window).iter().any(|own| own == state) == has;
        let done = wait_for(|| has_it().then_some(()));
        assert!(done.is_some(), "{line}: {:?}", eyes.states(window));
    };
    becomes("above", "_NET_WM_STATE_ABOVE", true);
    becomes("below", "_NET_WM_STATE_BELOW", true);
    becomes("between", "_NET_WM_STATE_BELOW", false);
    becomes("unlist", "_NET_WM_STATE_SKIP_TASKBAR", true);
    becomes("list", "_NET_WM_STATE_SKIP_TASKBAR", false);
    client.say("place 300 200");
    skip_to(&client, "at 300 200");
    client.say("maximize");
    skip_to(&client, "maximized true");
    client.say("maximize");
    skip_to(&client, "maximized false");
    client.say("cover");
    skip_to(&client, "fullscreen true");
    let bypasses = || eyes.numbers(window, "_NET_WM_BYPASS_COMPOSITOR") == [1];
    let done = wait_for(|| bypasses().then_some(()));
    assert!(done.is_some(), "the compositor still draws the window");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// Returns a picture of two pixels each way.
fn icon(side: u32) -> Image {
    let pixels = [[255, 0, 0, 255], [0; 4], [0, 0, 128, 128], [0; 4]];
    let (own, all) = (side as usize, side as usize * side as usize);
    let each = (0..all).map(|at| pixels[(at / own % 2) * 2 + at % own % 2]);
    let pixels: Vec<u8> = each.flatten().collect();
    Image::from_premultiplied_rgba(side, side, pixels).expect("the pixels fit")
}

/// Does what the lines of the check ask for, and prints what its window hears.
fn obeys() -> ExitCode {
    let build = || {
        RenderEffect::new(|| {
            let (size, scale) = (window::size(), window::scale());
            println!("size {} {} at {scale}", size.width, size.height);
        });
        RenderEffect::new(|| {
            if let Some(at) = window::position() {
                println!("at {} {}", at.x, at.y);
            }
        });
        RenderEffect::new(|| println!("maximized {}", window::maximized()));
        RenderEffect::new(|| println!("fullscreen {}", window::fullscreen()));
        RenderEffect::new(|| println!("focused {}", window::focused()));
        RenderEffect::new(|| {
            let each = [
                Capability::Maximize,
                Capability::Minimize,
                Capability::Fullscreen,
                Capability::WindowMenu,
                Capability::Level,
                Capability::TaskbarExclusion,
                Capability::DialogParent,
            ];
            let each = each.into_iter().filter(|one| window::supports(*one));
            let names: Vec<_> = each.map(|one| format!("{one:?}")).collect();
            let names = names.join(" ");
            println!("can {}", if names.is_empty() { "nothing" } else { &names });
        });
        RenderEffect::new(|| {
            let each = window::outputs().into_iter();
            let each = each.map(|one| format!("{} {}", one.name.unwrap_or_default(), one.scale));
            println!("monitors {}", each.collect::<Vec<_>>().join(", "));
        });
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(Color::WHITE)
            .on_pointer_down(|_| println!("down"))
            .on_press(|| {})
    };
    let attributes = WindowAttributes::new()
        .size(Size::new(200.0, 100.0))
        .max_size(Size::new(300.0, 300.0))
        .app_id("obeys");
    exit(run_with(attributes, build, |_| listen_for(obey)))
}

thread_local! {
    /// The scope of the popup.
    static POPUP: RefCell<Option<Owner>> = const { RefCell::new(None) };
}

/// Does what `line` asks for.
fn obey(line: &str) -> bool {
    let words: Vec<&str> = line.split(' ').collect();
    let number = |text: &str| text.parse::<f32>().expect("a number");
    match *words {
        ["maximize"] => window::toggle_maximize(),
        ["minimize"] => window::minimize(),
        ["cover"] => window::set_fullscreen(true),
        ["uncover"] => window::set_fullscreen(false),
        ["above"] => window::set_level(WindowLevel::AlwaysOnTop),
        ["below"] => window::set_level(WindowLevel::AlwaysOnBottom),
        ["between"] => window::set_level(WindowLevel::Normal),
        ["unlist"] => window::set_taskbar(false),
        ["list"] => window::set_taskbar(true),
        ["call"] => window::request_attention(),
        ["move"] => window::start_move(),
        ["resize"] => window::start_resize(ResizeEdge::SouthEast),
        ["menu"] => window::show_menu(),
        ["focus"] => window::current_handle()
            .expect("the window runs this")
            .focus(),
        ["hide"] => window::set_visible(false),
        ["show"] => window::set_visible(true),
        ["icon"] => window::set_icon(Some(icon(300))),
        ["place", x, y] => window::set_position(Point {
            x: number(x),
            y: number(y),
        }),
        ["size", width, height] => window::set_size(Size::new(number(width), number(height))),
        ["far"] => window::set_position(Point { x: 300.0, y: 20.0 }),
        ["clicks"] => window::set_input_region(Some(vec![Rect::new(10.0, 20.0, 40.0, 60.0)])),
        ["dialog"] => {
            let dialog = WindowAttributes::new()
                .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }))
                .app_id("obeys")
                .icon(icon(2))
                .decorations(false)
                .fullscreen(true);
            let _ = window::open(dialog, || {
                window::set_level(WindowLevel::AlwaysOnTop);
                window::set_taskbar(false);
                panel()
            });
        }
        ["parent"] => tell_parent("window"),
        ["popup", "parent"] => {
            let popup = POPUP.take().expect("the popup is there");
            popup.with(|| tell_parent("popup"));
        }
        ["popup"] => {
            let place = PopupPlace::new(Rect::new(10.0, 10.0, 30.0, 30.0));
            let popup = WindowAttributes::new().role(SurfaceRole::Popup(place));
            let _ = window::open(popup, || {
                POPUP.set(Owner::current());
                panel().width(px(20.0)).height(px(20.0))
            });
        }
        _ => return false,
    }
    true
}

/// Tells by what the portal and dialog libraries know the window `name`.
fn tell_parent(name: &str) {
    let lent = with_window_handles(|handles| {
        let window = handles.window_handle().map(|handle| handle.as_raw());
        let display = handles.display_handle().map(|handle| handle.as_raw());
        match (window, display) {
            (Ok(RawWindowHandle::Xcb(window)), Ok(RawDisplayHandle::Xcb(display))) => {
                format!("{} on screen {}", window.window, display.screen)
            }
            other => format!("{other:?}"),
        }
    });
    let lent = lent.unwrap_or_else(|error| error.to_string());
    let portal = portal_parent().unwrap_or_default();
    println!("{name} has {portal} and {lent}");
}

/// Runs the client `name`, if it is one of these.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    match name {
        "obeys" => Some(obeys()),
        "fits" => Some(fits()),
        _ => None,
    }
}
