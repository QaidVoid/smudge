//! The surfaces of a desktop shell on an X server.
//!
//! The checks play the window manager themselves where they read what it is told.

use std::cell::RefCell;
use std::process::ExitCode;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{Owner, RenderEffect};
use smudge_core::style::{Edges, pct};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, ExclusiveZone, KeyboardInteractivity, LayerAttributes, PopupPlace,
    ShellLayer, SurfaceRole, WindowAttributes, WindowHandle,
};
use smudge_platform::{RendererChoice, run_with};
use x11rb::connection::Connection as _;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, GrabMode, PropMode, Window};
use x11rb::wrapper::ConnectionExt as _;

use crate::keys::skip_to;
use crate::layers::{exit, hidden, listen_for, monitor};
use crate::linux::{Check, this};
use crate::server::{Client, Wayland, wait_for};
use crate::x11::Bare;
use crate::x11_windows::{Eyes, eyes};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_strip_on_x11_sits_at_its_edge_and_reserves_space",
        a_strip_on_x11_sits_at_its_edge_and_reserves_space,
    ),
    (
        "a_strip_on_x11_follows_its_monitor",
        a_strip_on_x11_follows_its_monitor,
    ),
    (
        "a_surface_on_x11_stays_out_of_the_space_of_others",
        a_surface_on_x11_stays_out_of_the_space_of_others,
    ),
    (
        "an_overlay_on_x11_takes_the_keys_and_closes_with_escape",
        an_overlay_on_x11_takes_the_keys_and_closes_with_escape,
    ),
    (
        "an_overlay_on_x11_waits_for_a_keyboard_that_is_taken",
        an_overlay_on_x11_waits_for_a_keyboard_that_is_taken,
    ),
    (
        "an_overlay_on_x11_gets_the_focus_where_the_keyboard_stays_taken",
        an_overlay_on_x11_gets_the_focus_where_the_keyboard_stays_taken,
    ),
    (
        "a_menu_of_a_strip_on_x11_takes_the_keys_and_gives_them_back",
        a_menu_of_a_strip_on_x11_takes_the_keys_and_gives_them_back,
    ),
    (
        "a_strip_on_x11_gets_the_keys_with_a_press_only_if_it_wants_them",
        a_strip_on_x11_gets_the_keys_with_a_press_only_if_it_wants_them,
    ),
    (
        "another_layer_opens_a_surface_on_x11_again",
        another_layer_opens_a_surface_on_x11_again,
    ),
    (
        "a_window_manager_makes_room_for_a_strip_on_x11",
        a_window_manager_makes_room_for_a_strip_on_x11,
    ),
];

const A: u32 = 30;
const ESCAPE: u32 = 1;

/// Starts the client that opens what a line says.
fn start(bare: &Bare) -> Client {
    let client = Client::start(bare.command("x11-shell"));
    skip_to(&client, "ready true");
    client
}

/// Returns the only window on `bare` that is none of `before`, once it shows.
fn new_window(bare: &Bare, before: &[Window]) -> Window {
    let window = wait_for(|| {
        let windows = bare.windows();
        windows.into_iter().find(|window| !before.contains(window))
    });
    window.expect("the surface shows")
}

/// Waits until the surface `name`, which `client` just opened, has the keyboard.
///
/// Its content says that it has it already while it is built, before its first size,
/// because it has not heard otherwise yet.
#[track_caller]
fn skip_to_keys(client: &Client, name: &str) {
    skip_to(client, &format!("{name} is 0 0"));
    skip_to(client, &format!("{name} focused true"));
}

/// Returns the place and the size of `window`.
fn place(bare: &Bare, window: Window) -> Option<[i32; 4]> {
    let place = bare.connection.get_geometry(window).ok()?.reply().ok()?;
    let size = [place.width.into(), place.height.into()];
    Some([place.x.into(), place.y.into(), size[0], size[1]])
}

#[track_caller]
fn assert_place(bare: &Bare, window: Window, wanted: [i32; 4]) {
    let done = wait_for(|| (place(bare, window) == Some(wanted)).then_some(()));
    assert!(
        done.is_some(),
        "{:?} is not {wanted:?}",
        place(bare, window)
    );
}

/// Waits until `window` tells the window manager of these numbers, of which none stand
/// for no property.
#[track_caller]
fn assert_strut(eyes: &Eyes<'_>, window: Window, wanted: &[u32]) {
    let strut = || eyes.numbers(window, "_NET_WM_STRUT_PARTIAL");
    let done = wait_for(|| (strut() == wanted).then_some(()));
    assert!(done.is_some(), "{:?} is not {wanted:?}", strut());
    let old = &wanted[..wanted.len().min(4)];
    let done = wait_for(|| (eyes.numbers(window, "_NET_WM_STRUT") == old).then_some(()));
    assert!(done.is_some(), "the older property says something else");
}

/// Sets the monitors "left" and "right", each as wide and as high as `sizes` say.
fn set_monitors(bare: &Bare, sizes: [(u16, u16); 2]) {
    let eyes = eyes(bare);
    let connection = &bare.connection;
    let old = connection.randr_get_monitors(bare.root, true);
    let old = old.expect("the server listens").reply();
    let old = old.expect("the server has monitors").monitors;
    let outputs: Vec<_> = old.iter().flat_map(|one| one.outputs.clone()).collect();
    // Some servers refuse a monitor whose name another one has.
    for one in old.iter().filter(|one| !one.automatic) {
        connection
            .randr_delete_monitor(bare.root, one.name)
            .expect("the server listens")
            .check()
            .expect("the monitor is there");
    }
    let mut x = 0;
    for (name, (width, height)) in ["left", "right"].into_iter().zip(sizes) {
        let one = MonitorInfo {
            name: eyes.atom(name),
            primary: x == 0,
            automatic: false,
            x,
            y: 0,
            width,
            height,
            width_in_millimeters: 0,
            height_in_millimeters: 0,
            outputs: if x == 0 { outputs.clone() } else { Vec::new() },
        };
        connection
            .randr_set_monitor(bare.root, one)
            .expect("the server listens")
            .check()
            .expect("the monitor fits");
        x += width as i16;
    }
    look_again(bare);
}

/// Lets the apps ask for the monitors.
///
/// The server tells nobody of one that a program describes, unlike one that is plugged in,
/// and an app asks again when the settings change.
fn look_again(bare: &Bare) {
    let (name, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    bare.connection
        .change_property8(PropMode::REPLACE, bare.root, name, kind, b"")
        .expect("the server listens")
        .check()
        .expect("the root window is there");
}

fn a_strip_on_x11_sits_at_its_edge_and_reserves_space() -> Result<(), String> {
    let bare = Bare::start("docks-x11")?;
    let eyes = eyes(&bare);
    let mut client = start(&bare);
    client.say("open strip");
    let strip = new_window(&bare, &[]);
    skip_to(&client, "strip is 792 32");
    assert_place(&bare, strip, [4, 2, 792, 32]);
    assert_strut(&eyes, strip, &[0, 0, 34, 0, 0, 0, 0, 0, 0, 799, 0, 0]);
    let kind = eyes.numbers(strip, "_NET_WM_WINDOW_TYPE");
    assert_eq!(kind, [eyes.atom("_NET_WM_WINDOW_TYPE_DOCK")]);
    let states = [
        "_NET_WM_STATE_SKIP_PAGER",
        "_NET_WM_STATE_SKIP_TASKBAR",
        "_NET_WM_STATE_STICKY",
    ];
    assert_eq!(eyes.states(strip), states);
    assert_eq!(eyes.numbers(strip, "_NET_WM_DESKTOP"), [u32::MAX]);
    let hints = eyes.numbers(strip, "WM_HINTS");
    assert_eq!((hints[0] & 1, hints[1]), (1, 0), "it wants the keyboard");
    let class =
        bare.connection
            .get_property(false, strip, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64);
    let class = class.expect("the server listens").reply();
    assert_eq!(class.expect("it has a class").value, b"strip\0strip\0");

    client.say("slide away");
    assert_place(&bare, strip, [4, -32, 792, 32]);
    assert_strut(&eyes, strip, &[]);
    client.say("slide back");
    assert_place(&bare, strip, [4, 2, 792, 32]);
    client.say("reserve 50");
    assert_strut(&eyes, strip, &[0, 0, 52, 0, 0, 0, 0, 0, 0, 799, 0, 0]);

    client.say("hide");
    let gone = wait_for(|| bare.windows().is_empty().then_some(()));
    assert!(gone.is_some(), "the strip stays");
    client.say("show");
    let strip = new_window(&bare, &[]);
    assert_place(&bare, strip, [4, 2, 792, 32]);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_strip_on_x11_follows_its_monitor() -> Result<(), String> {
    let bare = Bare::start("follows-x11")?;
    let eyes = eyes(&bare);
    set_monitors(&bare, [(400, 600), (400, 600)]);
    let mut client = start(&bare);
    client.say("open strip on right");
    let strip = new_window(&bare, &[]);
    assert_place(&bare, strip, [404, 2, 392, 32]);
    assert_strut(&eyes, strip, &[0, 0, 34, 0, 0, 0, 0, 0, 400, 799, 0, 0]);

    set_monitors(&bare, [(300, 600), (500, 600)]);
    assert_place(&bare, strip, [304, 2, 492, 32]);
    assert_strut(&eyes, strip, &[0, 0, 34, 0, 0, 0, 0, 0, 300, 799, 0, 0]);

    client.say("take left");
    assert_place(&bare, strip, [4, 2, 292, 32]);
    skip_to(&client, "strip on left");
    client.say("take right");
    assert_place(&bare, strip, [304, 2, 492, 32]);
    let gone = bare
        .connection
        .randr_delete_monitor(bare.root, eyes.atom("right"));
    gone.expect("the server listens")
        .check()
        .expect("the monitor is there");
    look_again(&bare);
    skip_to(&client, "strip is Closed");
    let gone = wait_for(|| bare.windows().is_empty().then_some(()));
    assert!(gone.is_some(), "the strip stays without its monitor");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_surface_on_x11_stays_out_of_the_space_of_others() -> Result<(), String> {
    let bare = Bare::start("free-x11")?;
    let eyes = eyes(&bare);
    let leaves = |area: [u32; 8], desktop: u32| {
        for (name, numbers) in [
            ("_NET_WORKAREA", &area[..]),
            ("_NET_CURRENT_DESKTOP", &[desktop]),
        ] {
            let (mode, kind) = (PropMode::REPLACE, AtomEnum::CARDINAL);
            let set =
                bare.connection
                    .change_property32(mode, bare.root, eyes.atom(name), kind, numbers);
            set.expect("the server listens")
                .check()
                .expect("the root window is there");
        }
    };
    let area = [0, 0, 800, 600, 0, 40, 800, 560];
    leaves(area, 1);
    let mut client = start(&bare);
    client.say("open note");
    let note = new_window(&bare, &[]);
    assert_place(&bare, note, [600, 40, 200, 60]);
    let looks = bare.connection.get_window_attributes(note);
    let looks = looks.expect("the server listens").reply();
    assert!(looks.expect("it is there").override_redirect);
    leaves(area, 0);
    assert_place(&bare, note, [600, 0, 200, 60]);
    leaves([0, 0, 700, 600, 0, 0, 0, 0], 0);
    assert_place(&bare, note, [500, 0, 200, 60]);
    client.say("ignore");
    assert_place(&bare, note, [600, 0, 200, 60]);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_overlay_on_x11_takes_the_keys_and_closes_with_escape() -> Result<(), String> {
    let bare = Bare::start("launches-x11")?;
    let mut other = Client::start(bare.command("window-menus"));
    let window = new_window(&bare, &[]);
    bare.focus(window);
    skip_to(&other, "root focused true");
    let mut client = start(&bare);
    client.say("open launcher");
    skip_to_keys(&client, "launcher");
    let launcher = new_window(&bare, &[window]);
    assert_place(&bare, launcher, [250, 250, 300, 100]);
    bare.key(A);
    skip_to(&client, "launcher key 'a'");
    // A window manager moves the focus, and the keys still go to the launcher.
    bare.focus(launcher);
    bare.focus(window);
    bare.key(A);
    let (before, last) = client.until(|line| line == "launcher key 'a'");
    assert!(last.is_some(), "{before:?}");
    assert!(!before.iter().any(|line| line == "launcher focused false"));
    bare.key(ESCAPE);
    skip_to(&client, "launcher is Closed");
    let free = || {
        let mode = GrabMode::ASYNC;
        let connection = &bare.connection;
        let grab = connection.grab_keyboard(false, bare.root, x11rb::CURRENT_TIME, mode, mode);
        let status = grab.ok()?.reply().ok()?.status;
        (u8::from(status) == 0).then_some(())
    };
    assert!(wait_for(free).is_some(), "it keeps the keyboard");
    let _ = bare.connection.ungrab_keyboard(x11rb::CURRENT_TIME);
    let _ = bare.connection.flush();
    bare.key(A);
    skip_to(&other, "root key 'a'");
    other.say("ready");
    skip_to(&other, "ready");
    assert!(client.finish() && other.finish(), "a client failed");
    Ok(())
}

/// A program that starts another one by a shortcut can still have the keyboard.
fn an_overlay_on_x11_waits_for_a_keyboard_that_is_taken() -> Result<(), String> {
    let bare = Bare::start("taken-x11")?;
    take_keyboard(&bare);
    let mut client = start(&bare);
    client.say("open launcher");
    new_window(&bare, &[]);
    free_keyboard(&bare);
    skip_to_keys(&client, "launcher");
    bare.key(A);
    skip_to(&client, "launcher key 'a'");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_overlay_on_x11_gets_the_focus_where_the_keyboard_stays_taken() -> Result<(), String> {
    let bare = Bare::start("shares-x11")?;
    take_keyboard(&bare);
    let mut client = start(&bare);
    client.say("open launcher");
    let launcher = new_window(&bare, &[]);
    let focused = wait_for(|| (focus(&bare) == launcher).then_some(()));
    assert!(focused.is_some(), "it waits forever");
    free_keyboard(&bare);
    bare.key(A);
    skip_to(&client, "launcher key 'a'");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// Takes the keyboard from every window, as a program does whose shortcut is still held.
fn take_keyboard(bare: &Bare) {
    let (mode, now) = (GrabMode::ASYNC, x11rb::CURRENT_TIME);
    let grab = bare
        .connection
        .grab_keyboard(false, bare.root, now, mode, mode);
    let grab = grab.expect("the server listens").reply();
    assert_eq!(u8::from(grab.expect("it answers").status), 0);
}

fn free_keyboard(bare: &Bare) {
    bare.connection
        .ungrab_keyboard(x11rb::CURRENT_TIME)
        .expect("the server listens")
        .check()
        .expect("the server has a keyboard");
}

/// Returns the window with the input focus.
fn focus(bare: &Bare) -> Window {
    let focus = bare.connection.get_input_focus();
    let focus = focus.expect("the server listens").reply();
    focus.expect("it answers").focus
}

fn a_menu_of_a_strip_on_x11_takes_the_keys_and_gives_them_back() -> Result<(), String> {
    let bare = Bare::start("panel-menu-x11")?;
    let other = Client::start(bare.command("window-menus"));
    let window = new_window(&bare, &[]);
    bare.focus(window);
    skip_to(&other, "root focused true");
    let mut client = start(&bare);
    client.say("open strip");
    let strip = new_window(&bare, &[window]);
    bare.point(20, 12);
    client.say("menu on press");
    skip_to(&client, "waits");
    bare.click(1);
    skip_to_keys(&client, "menu");
    let menu = new_window(&bare, &[window, strip]);
    assert_place(&bare, menu, [4, 34, 100, 60]);
    assert_eq!(bare.windows().last(), Some(&menu), "it is not above");
    bare.key(A);
    skip_to(&client, "menu key 'a'");
    bare.key(ESCAPE);
    skip_to(&client, "menu is Closed");
    skip_to(&other, "root focused true");
    bare.key(A);
    skip_to(&other, "root key 'a'");
    assert!(client.finish() && other.finish(), "a client failed");
    Ok(())
}

fn a_strip_on_x11_gets_the_keys_with_a_press_only_if_it_wants_them() -> Result<(), String> {
    let bare = Bare::start("wants-x11")?;
    let mut client = start(&bare);
    client.say("open strip");
    let strip = new_window(&bare, &[]);
    bare.point(20, 12);
    bare.click(1);
    skip_to(&client, "strip down");
    client.say("wants keys");
    skip_to(&client, "wants keys");
    assert_ne!(focus(&bare), strip, "a press gave it the keyboard");
    bare.click(1);
    skip_to(&client, "strip focused true");
    assert_eq!(focus(&bare), strip);
    let input = || eyes(&bare).numbers(strip, "WM_HINTS")[1];
    assert_eq!(input(), 1, "the window manager keeps the keyboard from it");
    bare.key(A);
    skip_to(&client, "strip key 'a'");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn another_layer_opens_a_surface_on_x11_again() -> Result<(), String> {
    let bare = Bare::start("relayers-x11")?;
    let eyes = eyes(&bare);
    set_monitors(&bare, [(400, 600), (400, 600)]);
    let mut client = start(&bare);
    client.say("open strip on right");
    let mut last = new_window(&bare, &[]);
    for (layer, kind, managed) in [
        ("overlay", "_NET_WM_WINDOW_TYPE_NOTIFICATION", false),
        ("bottom", "_NET_WM_WINDOW_TYPE_DOCK", true),
        ("background", "_NET_WM_WINDOW_TYPE_DESKTOP", true),
    ] {
        client.say(&format!("layer {layer}"));
        last = new_window(&bare, &[last]);
        assert_eq!(eyes.numbers(last, "_NET_WM_WINDOW_TYPE"), [eyes.atom(kind)]);
        let looks = bare.connection.get_window_attributes(last);
        let looks = looks.expect("the server listens").reply();
        let looks = looks.expect("it is there");
        assert_eq!(looks.override_redirect, !managed, "{layer}");
        assert_place(&bare, last, [404, 2, 392, 32]);
        let below = eyes
            .states(last)
            .iter()
            .any(|own| own == "_NET_WM_STATE_BELOW");
        assert_eq!(below, layer == "bottom");
        assert_eq!(bare.windows(), [last], "the one before stays");
    }
    client.say("count");
    skip_to(&client, "built 1");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_window_manager_makes_room_for_a_strip_on_x11() -> Result<(), String> {
    let session = Wayland::start("room-x11", &[("zwlr_layer_shell_v1", 4)])?;
    let window = Client::start(session.x11_client(&this("maximized"))?);
    let height = |wanted: &dyn Fn(u32) -> bool| {
        let parse = |line: &str| line.parse::<u32>().expect("a height");
        let (before, found) = window.until(|line| wanted(parse(line)));
        let found = found.map(|line| parse(&line));
        found.unwrap_or_else(|| panic!("the window keeps its height: {before:?}"))
    };
    let whole = height(&|height| height >= 400);
    // The compositor alone knows which of its monitors has the window.
    let strips = Client::start(session.x11_client(&this("strips"))?);
    assert_eq!(height(&|height| height != whole), whole - 34);
    assert!(strips.finish(), "the strips ended with an error");
    assert_eq!(height(&|height| height != whole - 34), whole);
    assert!(window.finish(), "the window ended with an error");
    Ok(())
}

thread_local! {
    /// What the last line opened, with the scope of its content.
    static OPEN: RefCell<Option<(WindowHandle, Owner)>> = const { RefCell::new(None) };
    /// Whether the next press opens a menu.
    static ARMED: RefCell<bool> = const { RefCell::new(false) };
    /// How often the content was built.
    static BUILT: RefCell<u32> = const { RefCell::new(0) };
}

/// A surface that says as `name` what it hears.
fn content(name: &'static str) -> Element<Panel> {
    RenderEffect::new(move || println!("{name} focused {}", window::focused()));
    RenderEffect::new(move || {
        let size = window::size();
        println!("{name} is {} {}", size.width, size.height);
    });
    RenderEffect::new(move || {
        let on = window::output().and_then(|output| output.name);
        println!("{name} on {}", on.unwrap_or_default());
    });
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(Color::WHITE)
        .on_pointer_down(move |_| {
            println!("{name} down");
            if ARMED.take() {
                open_menu();
            }
        })
        .on_key(move |event| {
            if !event.pressed {
                return Handled::No;
            }
            match &event.key {
                Key::Character(text) => println!("{name} key '{text}'"),
                Key::Escape if name != "strip" => window::close(),
                _ => {}
            }
            Handled::Yes
        })
        .autofocus()
}

/// Says when the surface `name` with this `handle` is over.
fn watch(name: &'static str, handle: &WindowHandle) {
    let handle = handle.clone();
    RenderEffect::new(move || {
        if handle.state().is_over() {
            println!("{name} is {:?}", handle.state());
        }
    });
}

fn open_menu() {
    let anchor = Rect::new(0.0, 0.0, 40.0, 32.0);
    let place = PopupPlace::new(anchor).grab(true);
    let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
    let menu = window::open(attributes, || {
        panel().size(Size::new(100.0, 60.0)).child(content("menu"))
    });
    watch("menu", &menu);
}

fn open(what: &str, on: Option<&str>) {
    let top = Edges {
        bottom: false,
        ..Edges::all(true)
    };
    let layer = LayerAttributes::new();
    let (name, layer, size) = match what {
        "strip" => {
            let margin = Edges {
                top: 2.0,
                right: 4.0,
                bottom: 0.0,
                left: 4.0,
            };
            let layer = layer.anchor(top).margin(margin).namespace("strip");
            let layer = layer.exclusive_zone(ExclusiveZone::Auto);
            ("strip", layer, Size::new(0.0, 32.0))
        }
        "note" => {
            let corner = Edges { left: false, ..top };
            let layer = layer.anchor(corner).layer(ShellLayer::Overlay);
            ("note", layer, Size::new(200.0, 60.0))
        }
        "launcher" => {
            let layer = layer.layer(ShellLayer::Overlay);
            let layer = layer.keyboard(KeyboardInteractivity::Exclusive);
            ("launcher", layer, Size::new(300.0, 100.0))
        }
        other => panic!("nothing is a {other}"),
    };
    let mut attributes = WindowAttributes::new().size(size).layer(layer);
    attributes.output = on.map(monitor);
    let handle = window::open(attributes, move || {
        BUILT.with_borrow_mut(|built| *built += 1);
        let scope = Owner::current().expect("a view has an owner");
        OPEN.with_borrow_mut(|open| {
            if let Some((_, own)) = open {
                *own = scope;
            }
        });
        content(name)
    });
    watch(name, &handle);
    let scope = Owner::current().expect("the app has an owner");
    OPEN.set(Some((handle, scope)));
}

/// Runs `change` in the surface that is open.
fn inside(change: impl FnOnce()) {
    let scope = OPEN.with_borrow(|open| open.as_ref().expect("something is open").1.clone());
    scope.with(change);
}

fn follow(line: &str) -> bool {
    let words: Vec<_> = line.split(' ').collect();
    let handle = || OPEN.with_borrow(|open| open.as_ref().expect("something is open").0.clone());
    match words[..] {
        ["open", what] => open(what, None),
        ["open", what, "on", output] => open(what, Some(output)),
        ["slide", way] => inside(|| {
            let (top, zone) = if way == "away" {
                (-32.0, ExclusiveZone::None)
            } else {
                (2.0, ExclusiveZone::Auto)
            };
            window::update_layer(|layer| {
                let margin = Edges {
                    top,
                    ..layer.margin
                };
                layer.margin(margin).exclusive_zone(zone)
            });
        }),
        ["reserve", length] => inside(|| {
            let zone = ExclusiveZone::Pixels(length.parse().expect("a number"));
            window::update_layer(|layer| layer.exclusive_zone(zone));
        }),
        ["take", output] => inside(|| window::set_output(monitor(output))),
        ["ignore"] => {
            inside(|| window::update_layer(|layer| layer.exclusive_zone(ExclusiveZone::Ignore)));
        }
        ["wants", "keys"] => {
            inside(|| {
                window::update_layer(|layer| layer.keyboard(KeyboardInteractivity::OnDemand));
            });
            println!("wants keys");
        }
        ["layer", name] => inside(|| {
            let to = match name {
                "overlay" => ShellLayer::Overlay,
                "bottom" => ShellLayer::Bottom,
                _ => ShellLayer::Background,
            };
            window::update_layer(|layer| layer.layer(to));
        }),
        ["menu", "on", "press"] => {
            ARMED.set(true);
            println!("waits");
        }
        ["count"] => println!("built {}", BUILT.with_borrow(|built| *built)),
        ["hide"] => handle().set_visible(false),
        ["show"] => handle().set_visible(true),
        _ => return false,
    }
    true
}

/// An app without an ordinary window that opens the surfaces a line names.
fn shell() -> ExitCode {
    let build = || {
        println!("ready {}", window::supports(Capability::LayerShell));
        panel()
    };
    exit(run_with(hidden(RendererChoice::Cpu), build, |_| {
        listen_for(follow);
    }))
}

/// Runs the client `name`, if it is one of these.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    (name == "x11-shell").then(shell)
}
