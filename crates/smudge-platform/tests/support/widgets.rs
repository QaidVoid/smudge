//! The menus, the choice lists and the tooltips of the widgets on a strip that
//! has no room for them.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, Placement};
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, Shadow, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, PopupPlace, SurfaceRole, WindowAttributes};
use smudge_platform::run_with;
use smudge_widgets::{dropdown, menu, menu_item, row, submenu};
use wayland_server::protocol::wl_keyboard::KeyState;
use wayland_server::protocol::wl_pointer::{ButtonState, WlPointer};
use wayland_server::protocol::wl_surface::WlSurface;

use crate::keys::{KEYMAP, send_keymap, skip_to};
use crate::layers::{
    PLAIN, WIDE, exit, listen_for, monitor, offer, settle, shown, start_with, strip,
};
use crate::linux::{Check, this};
use crate::popups::{button, key, rules};
use crate::scripted::{Desk, Scripted};
use crate::server::{Client, Wayland, wait_for};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_menu_that_does_not_fit_leaves_its_strip",
        a_menu_that_does_not_fit_leaves_its_strip,
    ),
    (
        "a_menu_and_its_strip_repaint_only_themselves",
        a_menu_and_its_strip_repaint_only_themselves,
    ),
    (
        "the_keyboard_goes_through_the_menus_and_back",
        the_keyboard_goes_through_the_menus_and_back,
    ),
    (
        "a_menu_that_the_compositor_closes_opens_again",
        a_menu_that_the_compositor_closes_opens_again,
    ),
    (
        "a_drag_finds_the_menu_where_the_compositor_put_it",
        a_drag_finds_the_menu_where_the_compositor_put_it,
    ),
    (
        "a_menu_opens_once_wherever_the_compositor_puts_it",
        a_menu_opens_once_wherever_the_compositor_puts_it,
    ),
    (
        "a_tooltip_leaves_its_strip_and_takes_no_clicks",
        a_tooltip_leaves_its_strip_and_takes_no_clicks,
    ),
    (
        "a_choice_list_leaves_the_popup_that_it_is_in",
        a_choice_list_leaves_the_popup_that_it_is_in,
    ),
    (
        "a_menu_goes_with_a_strip_that_closes_or_moves",
        a_menu_goes_with_a_strip_that_closes_or_moves,
    ),
    (
        "a_real_compositor_shows_the_menus_of_the_widgets",
        a_real_compositor_shows_the_menus_of_the_widgets,
    ),
];

const ESCAPE: u32 = 1;
const SPACE: u32 = 57;

fn start(compositor: &Scripted) -> Client {
    send_keymap(compositor, KEYMAP);
    let client = start_with(compositor, "widgets", |_| {});
    shown(compositor, 0);
    client
}

/// Clicks on the surface numbered `at`.
fn click(compositor: &Scripted, at: usize, x: f64, y: f64) {
    compositor.with(move |desk| {
        desk.point(at, |pointer, surface| pointer.enter(20, surface, x, y));
        desk.point(at, button(21, ButtonState::Pressed));
        desk.point(at, button(22, ButtonState::Released));
    });
}

/// Moves the keyboard from the surface numbered `from`, if it is on one, to that
/// numbered `to`.
fn focus(compositor: &Scripted, from: Option<usize>, to: usize) {
    compositor.with(move |desk| {
        if let Some(from) = from {
            desk.type_at(from, |keyboard, surface| keyboard.leave(30, surface));
        }
        desk.type_at(to, |keyboard, surface| {
            keyboard.enter(31, surface, Vec::new())
        });
    });
}

fn tap(compositor: &Scripted, at: usize, code: u32) {
    compositor.with(move |desk| {
        desk.type_at(at, key(32, code, KeyState::Pressed));
        desk.type_at(at, key(33, code, KeyState::Released));
    });
}

/// Returns the size of the popup numbered `at` without its shadow.
fn size(compositor: &Scripted, at: usize) -> (f64, f64) {
    let (width, height) = rules(compositor, at).size;
    (width.into(), height.into())
}

/// Returns where the first of `count` rows of the popup numbered `at` is, from the
/// corner of its surface, and how far it is to the next.
pub(crate) fn first_row(compositor: &Scripted, at: usize, count: usize) -> (f64, f64, f64) {
    shown(compositor, at);
    let (_, height) = size(compositor, at);
    let [left, top] = compositor.with(move |desk| {
        let popup = desk.surfaces[at].popup.as_ref().expect("a popup");
        popup.framed.map_or([0, 0], |framed| [framed[0], framed[1]])
    });
    let row = height / count as f64;
    (f64::from(left) + 20.0, f64::from(top) + row * 0.5, row)
}

/// The parts of a surface that take clicks.
type Clicks = Vec<[i32; 4]>;

/// Returns the press that the popup numbered `at` asked for the keyboard with, and
/// the part of it that takes clicks.
fn grabbed(compositor: &Scripted, at: usize) -> (Option<(usize, u32)>, Option<Clicks>) {
    compositor.with(move |desk| {
        let surface = &desk.surfaces[at];
        let popup = surface.popup.as_ref().expect("a popup");
        (popup.grab, surface.clickable.clone())
    })
}

fn popups(compositor: &Scripted, count: usize) {
    compositor.wait("another number of popups", move |desk| {
        (desk.popups().count() == count).then_some(())
    });
}

fn a_menu_that_does_not_fit_leaves_its_strip() -> Result<(), String> {
    let compositor = Scripted::start("widget-menu", offer(&[PLAIN]));
    let mut client = start(&compositor);
    click(&compositor, 0, 10.0, 10.0);
    let place = rules(&compositor, 1);
    assert_eq!(place.anchor, [0, 0, 60, 32], "it hangs off its button");
    shown(&compositor, 1);
    let (grab, clickable) = grabbed(&compositor, 1);
    assert_eq!(grab, Some((0, 21)));
    assert_ne!(clickable, Some(Vec::new()), "it takes clicks");

    let (x, y, row) = first_row(&compositor, 1, 2);
    click(&compositor, 1, x, y + row);
    skip_to(&client, "chose Open");
    popups(&compositor, 0);
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

/// Returns the area that each commit since the one numbered `since` painted on
/// the surface numbered `at`.
fn painted(compositor: &Scripted, at: usize, since: usize) -> Vec<i32> {
    compositor.with(move |desk| {
        let presents = desk.surfaces[at].presents[since..].iter();
        let area = |[_, _, width, height]: &[i32; 4]| width * height;
        presents.map(|rects| rects.iter().map(area).sum()).collect()
    })
}

fn a_menu_and_its_strip_repaint_only_themselves() -> Result<(), String> {
    let compositor = Scripted::start("widget-cost", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("pull");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let counts = |desk: &Desk| [0, 1].map(|at| desk.surfaces[at].presents.len());
    let before = compositor.with(move |desk| counts(desk));
    assert_eq!(before[1], 1, "the menu paints once to open");
    let (_, clickable) = grabbed(&compositor, 1);
    let menu = Some(vec![[8, 8, 120, 90]]);
    assert_eq!(clickable, menu, "its shadow takes no clicks");
    compositor.with(|desk| desk.point(1, |pointer, surface| pointer.enter(20, surface, 9.0, 45.0)));
    compositor.wait("no lit row", move |desk| {
        (counts(desk)[1] > before[1]).then_some(())
    });
    settle(&compositor, &mut client);
    assert_eq!(painted(&compositor, 1, before[1]), [120 * 30]);
    assert_eq!(
        painted(&compositor, 0, before[0]),
        [0; 0],
        "the strip waits"
    );

    let before = compositor.with(move |desk| counts(desk));
    client.say("clock 40");
    compositor.wait("no clock", move |desk| {
        (counts(desk)[0] > before[0]).then_some(())
    });
    settle(&compositor, &mut client);
    assert_eq!(painted(&compositor, 0, before[0]), [40 * 10]);
    assert_eq!(painted(&compositor, 1, before[1]), [0; 0], "the menu waits");
    assert!(client.finish());
    Ok(())
}

fn the_keyboard_goes_through_the_menus_and_back() -> Result<(), String> {
    let compositor = Scripted::start("widget-keys", offer(&[PLAIN]));
    let mut client = start(&compositor);
    focus(&compositor, None, 0);
    click(&compositor, 0, 10.0, 10.0);
    let (x, y, _) = first_row(&compositor, 1, 2);
    focus(&compositor, Some(0), 1);
    click(&compositor, 1, x, y);
    shown(&compositor, 2);
    popups(&compositor, 2);
    let grab = compositor.with(|desk| desk.surfaces[2].popup.as_ref().map(|one| one.grab));
    assert_eq!(grab, Some(None), "its menu has the keyboard");

    tap(&compositor, 1, ESCAPE);
    popups(&compositor, 1);
    tap(&compositor, 1, SPACE);
    popups(&compositor, 2);
    shown(&compositor, 3);
    tap(&compositor, 1, ESCAPE);
    popups(&compositor, 1);
    tap(&compositor, 1, ESCAPE);
    popups(&compositor, 0);

    focus(&compositor, None, 0);
    std::thread::sleep(Duration::from_millis(300));
    settle(&compositor, &mut client);
    tap(&compositor, 0, SPACE);
    shown(&compositor, 4);
    popups(&compositor, 1);
    assert!(client.finish());
    Ok(())
}

fn a_menu_that_the_compositor_closes_opens_again() -> Result<(), String> {
    let compositor = Scripted::start("widget-done", offer(&[PLAIN]));
    let mut client = start(&compositor);
    focus(&compositor, None, 0);
    click(&compositor, 0, 10.0, 10.0);
    let (x, y, _) = first_row(&compositor, 1, 2);
    focus(&compositor, Some(0), 1);
    click(&compositor, 1, x, y);
    shown(&compositor, 2);
    compositor.with(|desk| {
        desk.dismiss(2);
        desk.dismiss(1);
    });
    popups(&compositor, 0);
    focus(&compositor, None, 0);
    settle(&compositor, &mut client);
    click(&compositor, 0, 10.0, 10.0);
    shown(&compositor, 3);
    popups(&compositor, 1);
    assert!(client.finish());
    Ok(())
}

fn a_drag_finds_the_menu_where_the_compositor_put_it() -> Result<(), String> {
    let compositor = Scripted::start("widget-drag", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("box");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    for (menu, from, x, y) in [(2, 0, 60.0, 0.0), (3, 1, 8.0, 8.0)] {
        compositor.with(move |desk| {
            desk.puts = (60, -90);
            desk.point(from, |pointer, surface| {
                pointer.enter(20, surface, x + 10.0, y + 10.0);
            });
            desk.point(from, button(21, ButtonState::Pressed));
        });
        shown(&compositor, menu);
        settle(&compositor, &mut client);
        let drag = |client: &Client, at: f64, row: &str| {
            let to = move |pointer: &WlPointer, _: &WlSurface| pointer.motion(0, x + 70.0, y + at);
            compositor.with(move |desk| desk.point(from, to));
            skip_to(client, row);
        };
        drag(&client, -29.0, "over 2");
        drag(&client, -61.0, "over 0");
        compositor.with(move |desk| desk.move_popup(menu, (60, -120)));
        settle(&compositor, &mut client);
        drag(&client, -59.0, "over 2");
        compositor.with(move |desk| {
            desk.point(from, button(22, ButtonState::Released));
            desk.point(from, |pointer, surface| pointer.leave(23, surface));
        });
        settle(&compositor, &mut client);
    }
    assert!(client.finish());
    Ok(())
}

fn a_menu_opens_once_wherever_the_compositor_puts_it() -> Result<(), String> {
    let compositor = Scripted::start("widget-put", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.puts = (60, -90));
    client.say("pull");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    settle(&compositor, &mut client);
    let presents = compositor.with(|desk| desk.surfaces[1].presents.len());
    assert_eq!(presents, 1, "the place is known before the first frame");
    let trace = compositor.with(|desk| desk.surfaces[1].trace.clone());
    assert!(!trace.iter().any(|request| request == "reposition"));
    assert!(client.finish());
    Ok(())
}

fn a_tooltip_leaves_its_strip_and_takes_no_clicks() -> Result<(), String> {
    let compositor = Scripted::start("widget-tip", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor
        .with(|desk| desk.point(0, |pointer, surface| pointer.enter(20, surface, 310.0, 9.0)));
    shown(&compositor, 1);
    assert_eq!(grabbed(&compositor, 1), (None, Some(Vec::new())));
    compositor.with(|desk| desk.point(0, |pointer, surface| pointer.leave(21, surface)));
    popups(&compositor, 0);
    settle(&compositor, &mut client);
    assert!(client.finish());
    Ok(())
}

fn a_choice_list_leaves_the_popup_that_it_is_in() -> Result<(), String> {
    let compositor = Scripted::start("widget-list", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("on down settings");
    settle(&compositor, &mut client);
    click(&compositor, 0, 250.0, 10.0);
    shown(&compositor, 1);
    click(&compositor, 1, 10.0, 10.0);
    let (x, y, row) = first_row(&compositor, 2, 3);
    let grabs = compositor.with(|desk| {
        let grabs = desk.popups().filter_map(|one| one.popup.as_ref());
        grabs.map(|popup| popup.grab.is_some()).collect::<Vec<_>>()
    });
    assert_eq!(grabs, [true, false]);
    click(&compositor, 2, x, y + row * 2.0);
    skip_to(&client, "size 2");
    popups(&compositor, 1);
    assert!(client.finish());
    Ok(())
}

fn a_menu_goes_with_a_strip_that_closes_or_moves() -> Result<(), String> {
    let compositor = Scripted::start("widget-gone", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor);
    client.say("pull");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    client.say("take WIDE-1");
    compositor.wait("the strip stays", |desk| {
        let mut open = desk.open();
        open.any(|one| {
            let on = one.role.as_ref().and_then(|role| role.screen);
            on == Some("WIDE-1") && one.picture.is_some()
        })
        .then_some(())
    });
    settle(&compositor, &mut client);
    popups(&compositor, 0);
    client.say("pull");
    popups(&compositor, 1);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        let strip = desk
            .surfaces
            .iter()
            .rposition(|one| one.alive && one.role.is_some());
        desk.close(strip.expect("a strip"));
    });
    popups(&compositor, 0);
    client.finish();
    Ok(())
}

fn a_real_compositor_shows_the_menus_of_the_widgets() -> Result<(), String> {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_output_manager_v1", 1),
        ("zwlr_screencopy_manager_v1", 1),
    ];
    let session = Wayland::start("widget-menus", &needs)?;
    for (mode, scale) in [((1280, 720), 1.0), ((1280, 720), 1.25), ((1600, 900), 2.0)] {
        session.arrange(mode, scale.into());
        let mut client = Client::start(session.client(&this("widgets")));
        client.say("pull");
        let red = |pixel: [u8; 3]| pixel == [30, 30, 200];
        let wanted = [60.0, 32.0, 180.0, 122.0].map(|length: f32| length * scale);
        let mut last = Vec::new();
        let near = wait_for(|| {
            last = session
                .pictures()
                .into_iter()
                .map(|one| one.bounds(red))
                .collect();
            let near = last.iter().flatten().any(|found: &[u32; 4]| {
                let mut each = found.iter().zip(wanted);
                each.all(|(found, wanted)| (*found as f32 - wanted).abs() < 6.0 * scale)
            });
            near.then_some(())
        });
        assert!(near.is_some(), "no menu at {wanted:?}: {last:?}");
        client.say("pull");
        let gone = wait_for(|| {
            let shown = session
                .pictures()
                .into_iter()
                .any(|one| one.bounds(red).is_some());
            (!shown).then_some(())
        });
        assert!(gone.is_some(), "the menu stays");
        assert!(client.finish());
    }
    Ok(())
}

thread_local! {
    static PULLED: RefCell<Option<RwSignal<bool>>> = const { RefCell::new(None) };
    static CLOCK: RefCell<Option<RwSignal<f32>>> = const { RefCell::new(None) };
    static SCOPE: RefCell<Option<Owner>> = const { RefCell::new(None) };
    static OPENS: RefCell<bool> = const { RefCell::new(false) };
}

/// A shadow of 8 at each edge.
fn shadow() -> Rc<[Shadow]> {
    let shadow = Shadow::new(Point::default(), 0.0, Color::BLACK).with_spread(8.0);
    Rc::from([shadow])
}

/// Opens a popup whose content is a button of [`pulled`] in a shadow of 8.
fn boxed_popup() {
    let place = PopupPlace::new(Rect::new(240.0, 0.0, 300.0, 32.0)).shadow(Edges::all(8.0));
    let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
    window::open(attributes, || {
        let content = pulled(RwSignal::new(false));
        panel().padding(px(8.0)).child(content)
    });
}

/// A button of 60 by 32 that opens three rows of 120 by 30 as soon as it goes down.
fn pulled(open: RwSignal<bool>) -> Element<Panel> {
    let list = || {
        let rows = (0..3).map(|row| {
            panel()
                .width(px(120.0))
                .height(px(30.0))
                .hover(|style| style.background(Color::rgb(30, 200, 30)))
                .on_drag_over(move |_| println!("over {row}"))
        });
        panel()
            .column()
            .background(Color::rgb(200, 30, 30))
            .shadows(shadow())
            .children(rows)
    };
    let pull = open.clone();
    panel()
        .width(px(60.0))
        .height(px(32.0))
        .on_pointer_down(move |_| pull.set(true))
        .overlay(open, Placement::Below, list)
}

fn bar() -> Element<Panel> {
    let (open, width) = (RwSignal::new(false), RwSignal::new(10.0));
    PULLED.set(Some(open.clone()));
    CLOCK.set(Some(width.clone()));
    SCOPE.set(Owner::current());
    let items = || {
        let more = || vec![menu_item("Deep", || println!("chose Deep"))];
        let open = menu_item("Open", || println!("chose Open"));
        vec![submenu("More", more), open]
    };
    let file = menu("File", items).width(px(60.0)).height(px(32.0));
    let clock = panel()
        .background(Color::rgb(30, 30, 200))
        .height(px(10.0))
        .width(move || px(width.get()));
    let settings = panel().width(px(180.0)).height(px(32.0)).child(clock);
    let settings = settings.on_pointer_down(|_| {
        if OPENS.take() {
            settings_popup();
        }
    });
    let tip = || {
        panel()
            .width(px(90.0))
            .height(px(20.0))
            .background(Color::WHITE)
            .shadows(shadow())
    };
    let hint = panel().width(px(60.0)).height(px(32.0)).tooltip(tip);
    row()
        .gap(px(0.0))
        .children([file, pulled(open), settings, hint])
}

/// Opens a popup with a choice list of its own.
fn settings_popup() {
    let place = PopupPlace::new(Rect::new(240.0, 0.0, 300.0, 32.0)).grab(true);
    let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
    window::open(attributes, || {
        let size = RwSignal::new(0_usize);
        let chosen = size.clone();
        RenderEffect::new(move || println!("size {}", chosen.get()));
        let choices = || ["Small", "Medium", "Large"].map(String::from).to_vec();
        let list = dropdown(choices, size).width(px(120.0)).height(px(30.0));
        panel().width(px(140.0)).height(px(34.0)).child(list)
    });
}

fn in_strip(run: impl FnOnce()) {
    let scope = SCOPE.with_borrow(|scope| scope.clone().expect("the strip is built"));
    scope.with(run);
}

fn follow(line: &str) -> bool {
    let words: Vec<_> = line.split(' ').collect();
    match words[..] {
        ["pull"] => PULLED.with_borrow(|open| {
            let open = open.as_ref().expect("the strip is built");
            open.update(|open| *open = !*open);
        }),
        ["clock", width] => CLOCK.with_borrow(|clock| {
            let clock = clock.as_ref().expect("the strip is built");
            clock.set(width.parse().expect("a number"));
        }),
        ["on", "down", "settings"] => OPENS.set(true),
        ["box"] => in_strip(boxed_popup),
        ["take", output] => in_strip(|| window::set_output(monitor(output))),
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is the one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    (name == "widgets").then(|| exit(run_with(strip(), bar, |_| listen_for(follow))))
}
