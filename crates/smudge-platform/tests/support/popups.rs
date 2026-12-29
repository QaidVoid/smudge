//! The popups of the surfaces of a desktop shell, on a compositor that a check
//! scripts.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, WritingDirection, pct, px};
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, PopupAlign, PopupPlace, PopupSide, SurfaceRole, WindowAttributes,
    WindowHandle,
};
use smudge_platform::{RendererChoice, run_with};
use wayland_server::protocol::wl_keyboard::{KeyState, WlKeyboard};
use wayland_server::protocol::wl_pointer::{ButtonState, WlPointer};
use wayland_server::protocol::wl_surface::WlSurface;

use crate::keys::{KEYMAP, reports, send_keymap, skip_to, wait_for_window};
use crate::layers::{
    PLAIN, WIDE, answers_a_new_size_with_its_own_picture, exit, hidden, listen_for, monitor, offer,
    said, settle, shown, start_with, strip,
};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Rate, Rules, Scripted, Surface};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_popup_opens_in_the_order_the_protocol_asks_for",
        a_popup_opens_in_the_order_the_protocol_asks_for,
    ),
    (
        "a_popup_hangs_off_the_side_that_the_app_names",
        a_popup_hangs_off_the_side_that_the_app_names,
    ),
    (
        "a_popup_waits_until_its_parent_shows",
        a_popup_waits_until_its_parent_shows,
    ),
    (
        "a_popup_is_as_large_as_its_content",
        a_popup_is_as_large_as_its_content,
    ),
    (
        "the_shadow_of_a_popup_is_no_part_of_its_place",
        the_shadow_of_a_popup_is_no_part_of_its_place,
    ),
    (
        "popups_close_from_the_top_down",
        popups_close_from_the_top_down,
    ),
    (
        "a_popup_leaves_those_that_opened_later",
        a_popup_leaves_those_that_opened_later,
    ),
    (
        "a_popup_answers_a_new_size_with_its_own_picture",
        a_popup_answers_a_new_size_with_its_own_picture,
    ),
    (
        "a_popup_that_only_moves_answers",
        a_popup_that_only_moves_answers,
    ),
    (
        "a_popup_follows_the_room_on_its_monitor",
        a_popup_follows_the_room_on_its_monitor,
    ),
    (
        "a_popup_stays_beside_its_parent",
        a_popup_stays_beside_its_parent,
    ),
    (
        "a_popup_without_numbers_opens",
        a_popup_without_numbers_opens,
    ),
    (
        "a_strip_that_goes_takes_its_new_popup_along",
        a_strip_that_goes_takes_its_new_popup_along,
    ),
    (
        "a_popup_dismissed_before_it_shows_is_closed",
        a_popup_dismissed_before_it_shows_is_closed,
    ),
    (
        "a_popup_needs_a_window_that_shows",
        a_popup_needs_a_window_that_shows,
    ),
    (
        "no_popup_opens_where_the_compositor_has_none",
        no_popup_opens_where_the_compositor_has_none,
    ),
    (
        "a_menu_names_the_press_that_it_opens_on",
        a_menu_names_the_press_that_it_opens_on,
    ),
    (
        "a_menu_of_the_next_frame_opens_on_the_press_before",
        a_menu_of_the_next_frame_opens_on_the_press_before,
    ),
    (
        "a_press_ends_with_the_frame_after_it",
        a_press_ends_with_the_frame_after_it,
    ),
    (
        "a_menu_names_the_seat_of_its_press",
        a_menu_names_the_seat_of_its_press,
    ),
    (
        "a_menu_on_a_popup_without_a_grab_has_none",
        a_menu_on_a_popup_without_a_grab_has_none,
    ),
    (
        "a_drag_counts_for_the_button_that_went_down_last",
        a_drag_counts_for_the_button_that_went_down_last,
    ),
    (
        "a_key_that_comes_early_keeps_its_press",
        a_key_that_comes_early_keeps_its_press,
    ),
    ("a_release_alone_is_no_press", a_release_alone_is_no_press),
    (
        "a_press_gives_one_menu_the_keyboard",
        a_press_gives_one_menu_the_keyboard,
    ),
    (
        "a_seat_that_is_gone_gives_no_menu_the_keyboard",
        a_seat_that_is_gone_gives_no_menu_the_keyboard,
    ),
    (
        "a_menu_that_closes_on_a_press_hears_no_release",
        a_menu_that_closes_on_a_press_hears_no_release,
    ),
    (
        "a_press_after_a_menu_opened_closes_it",
        a_press_after_a_menu_opened_closes_it,
    ),
    (
        "a_menu_takes_the_later_popups_along",
        a_menu_takes_the_later_popups_along,
    ),
    (
        "a_strip_that_goes_opens_no_menu",
        a_strip_that_goes_opens_no_menu,
    ),
    (
        "a_press_elsewhere_closes_the_menus_above_it",
        a_press_elsewhere_closes_the_menus_above_it,
    ),
    (
        "a_new_menu_takes_the_place_of_the_open_ones",
        a_new_menu_takes_the_place_of_the_open_ones,
    ),
    (
        "escape_closes_the_menu_that_has_the_keyboard",
        escape_closes_the_menu_that_has_the_keyboard,
    ),
    (
        "a_menu_of_a_panel_takes_the_keys_and_gives_them_back",
        a_menu_of_a_panel_takes_the_keys_and_gives_them_back,
    ),
    (
        "a_popup_stays_on_its_monitor_at_every_scale",
        a_popup_stays_on_its_monitor_at_every_scale,
    ),
];

/// Starts a strip that opens popups on `compositor`, and waits until it shows.
fn start(compositor: &Scripted) -> Client {
    let client = start_with(compositor, "menus", |_| {});
    shown(compositor, 0);
    client
}

/// Returns where the popup numbered `at` goes, once there is one.
pub(crate) fn rules(compositor: &Scripted, at: usize) -> Rules {
    compositor.wait("no popup", move |desk| {
        let popup = desk.surfaces.get(at)?.popup.as_ref()?;
        Some(popup.rules.clone())
    })
}

fn a_popup_opens_in_the_order_the_protocol_asks_for() -> Result<(), String> {
    let compositor = Scripted::start("popup", offer(&[WIDE]));
    let mut client = start(&compositor);
    client.say("open menu root below 10 4 40 20 100 60");
    let trace = shown(&compositor, 1);
    let first = [
        "get_popup",
        "commit",
        "ack_configure",
        "frame",
        "attach 150 90",
        "commit",
    ];
    assert_eq!(trace[..6], first, "it has the scale of its parent at once");
    settle(&compositor, &mut client);
    let presents = compositor.with(|desk| desk.surfaces[1].presents.len());
    assert_eq!(presents, 1, "nothing changed, so there is nothing to show");
    let awake = compositor.with(|desk| desk.awake);
    assert!(awake, "a client that says nothing counts as broken");
    assert!(client.finish());
    let gone = |desk: &Desk| (desk.popups().count() == 0).then_some(());
    compositor.wait("the popup stays", gone);
    Ok(())
}

fn a_popup_hangs_off_the_side_that_the_app_names() -> Result<(), String> {
    let compositor = Scripted::start("sides", offer(&[PLAIN]));
    let mut client = start(&compositor);
    for (at, (side, sides)) in [
        ("below", ["BottomLeft", "BottomRight", "FlipY"]),
        ("below end", ["BottomRight", "BottomLeft", "FlipY"]),
        ("below left", ["BottomRight", "BottomLeft", "FlipY"]),
        ("above", ["TopLeft", "TopRight", "FlipY"]),
        ("after", ["TopRight", "BottomRight", "FlipX"]),
        ("after end", ["BottomRight", "TopRight", "FlipX"]),
        ("after left", ["TopLeft", "BottomLeft", "FlipX"]),
        ("before", ["TopLeft", "BottomLeft", "FlipX"]),
    ]
    .into_iter()
    .enumerate()
    {
        let height = 60 + at as i32;
        client.say(&format!("open {at} root {side} 10 4 40 20 100 {height}"));
        let found = rules(&compositor, at + 1);
        assert_eq!(found.size, (100, height));
        assert_eq!(found.anchor, [10, 4, 30, 16]);
        assert!(found.reactive, "it follows its parent");
        let [anchor, gravity, flip] = sides;
        assert_eq!(found.sides[..2], [anchor, gravity], "{side}");
        let changes = format!("SlideX SlideY {flip} ResizeX ResizeY");
        assert_eq!(found.sides[2], changes, "{side}");
    }
    settle(&compositor, &mut client);
    client.say("rename");
    let gone = compositor.wait("a popup stays", |desk| {
        (desk.gone.len() == 8).then(|| desk.gone.clone())
    });
    assert!(gone.is_sorted_by(|one, next| one.1 > next.1), "{gone:?}");
    assert!(client.finish());
    Ok(())
}

fn a_popup_waits_until_its_parent_shows() -> Result<(), String> {
    let compositor = Scripted::start("early", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open menu root below 10 4 40 20 100 60");
    settle(&compositor, &mut client);
    client.say("open more menu after 0 0 100 20 80 40");
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.popups().count()), 1);
    client.say("size menu 120 70");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(1, (100, 60));
    });
    shown(&compositor, 2);
    let grows = |desk: &Desk| {
        let popup = desk.surfaces[1].popup.as_ref()?;
        (popup.rules.size == (120, 70)).then_some(())
    };
    compositor.wait("the wish of the content is lost", grows);
    assert!(client.finish());
    Ok(())
}

fn a_popup_is_as_large_as_its_content() -> Result<(), String> {
    for (version, follows) in [(6, true), (2, false)] {
        let compositor = Scripted::start(
            "content",
            Offer {
                popups: version,
                ..offer(&[PLAIN])
            },
        );
        let mut client = start(&compositor);
        client.say("open menu root below 10 4 40 20 100.5 60");
        assert_eq!(rules(&compositor, 1).size, (101, 60));
        shown(&compositor, 1);
        if follows {
            client.say("size menu 101 60");
            settle(&compositor, &mut client);
            compositor.with(|desk| desk.rescale(1, 150));
            settle(&compositor, &mut client);
            let size = rules(&compositor, 1).size;
            assert_eq!(size, (102, 60), "126 pixels are less than 101 at 1.25");
            compositor.with(|desk| desk.rescale(1, 120));
            settle(&compositor, &mut client);
        }
        client.say("size menu 180 90");
        settle(&compositor, &mut client);
        let size = if follows { (180, 90) } else { (101, 60) };
        assert_eq!(rules(&compositor, 1).size, size);
        compositor.wait("another picture", move |desk| {
            let picture = desk.surfaces[1].picture.as_ref()?;
            (picture.size == size).then_some(())
        });
        client.say("size menu 5000 5000");
        settle(&compositor, &mut client);
        let size = if follows { PLAIN.logical } else { size };
        assert_eq!(rules(&compositor, 1).size, size, "no monitor has more room");
        assert!(client.finish());
    }
    Ok(())
}

fn the_shadow_of_a_popup_is_no_part_of_its_place() -> Result<(), String> {
    let compositor = Scripted::start("shadow", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open menu root below shaded 10 4 40 20 116 76");
    let found = rules(&compositor, 1);
    assert_eq!(found.size, (100, 60));
    assert_eq!(found.anchor, [10, 4, 30, 16]);
    shown(&compositor, 1);
    let told = |desk: &Desk, at: usize| {
        let surface = &desk.surfaces[at];
        let popup = surface.popup.as_ref().expect("a popup");
        let picture = surface.picture.as_ref().expect("a picture");
        let clicks = surface.clickable.as_ref();
        let clicks = clicks.and_then(|parts| parts.first().copied());
        (popup.framed, clicks, picture.size)
    };
    let own = Some([8, 4, 100, 60]);
    let first = compositor.with(move |desk| told(desk, 1));
    assert_eq!(first, (own, own, (116, 76)));
    client.say("size menu 136 96");
    settle(&compositor, &mut client);
    let own = Some([8, 4, 120, 80]);
    compositor.wait("the larger popup and its picture", move |desk| {
        (told(desk, 1) == (own, own, (136, 96))).then_some(())
    });
    client.say("narrow menu 0 0 60 40");
    let part = Some([8, 4, 52, 36]);
    compositor.wait("the shadow takes clicks", move |desk| {
        (told(desk, 1) == (own, part, (136, 96))).then_some(())
    });

    client.say("open more menu after 8 4 128 24 80 40");
    let beside = rules(&compositor, 2);
    assert_eq!(
        beside.anchor,
        [0, 0, 120, 20],
        "it counts without the shadow"
    );
    assert!(client.finish());
    Ok(())
}

fn popups_close_from_the_top_down() -> Result<(), String> {
    type End = fn(&Scripted, &mut Client);
    let ends: [(&str, End); 3] = [
        ("app", |_, client| client.say("close menu")),
        ("compositor", |compositor, _| {
            compositor.with(|desk| desk.dismiss(1));
        }),
        ("parent", |_, client| client.say("rename")),
    ];
    for (who, end) in ends {
        let compositor = Scripted::start(who, offer(&[PLAIN]));
        let mut client = start(&compositor);
        for (at, line) in [
            "open menu root below 10 4 40 20 100 60",
            "open more menu after 0 0 100 20 80 40",
            "open most more after 0 0 80 20 60 40",
        ]
        .into_iter()
        .enumerate()
        {
            client.say(line);
            shown(&compositor, at + 1);
        }
        settle(&compositor, &mut client);
        end(&compositor, &mut client);
        let gone = |desk: &Desk| (desk.popups().count() == 0).then_some(());
        compositor.wait("a popup stays", gone);
        let mut heard = said(&compositor, &mut client);
        heard.sort_unstable();
        let each = ["menu is Closed", "more is Closed", "most is Closed"];
        assert_eq!(heard, each, "closed by the {who}");
        client.say("open again root below 10 4 40 20 100 60");
        compositor.wait("no other popup", |desk| {
            desk.popups().any(|one| one.picture.is_some()).then_some(())
        });
        assert!(client.finish());
    }
    Ok(())
}

/// Waits until the popups in `there` show, and returns the sizes of those that
/// are gone for the compositor too.
fn left(compositor: &Scripted, there: &'static [usize]) -> Vec<(i32, i32)> {
    compositor.wait("other popups show", move |desk| {
        let mut each = desk.surfaces.iter().enumerate().skip(1);
        let right =
            each.all(|(at, one)| (one.picture.is_some() && one.alive) == there.contains(&at));
        right.then(|| desk.gone.clone())
    })
}

/// The compositor lets only the popup go that opened last, whatever belongs to
/// what.
fn a_popup_leaves_those_that_opened_later() -> Result<(), String> {
    type End = fn(&Scripted, &mut Client);
    let ends: [(&str, End); 2] = [
        ("app", |_, client| client.say("close one")),
        ("compositor", |compositor, _| {
            compositor.with(|desk| desk.dismiss(1));
        }),
    ];
    for (who, end) in ends {
        let compositor = Scripted::start(who, offer(&[PLAIN]));
        let mut client = start(&compositor);
        for (at, line) in [
            "open one root below 10 4 40 20 100 60",
            "open two root below 60 4 90 20 100 70",
            "open three one after 0 0 100 20 100 80",
            "open four root below 110 4 140 20 100 90",
        ]
        .into_iter()
        .enumerate()
        {
            client.say(line);
            shown(&compositor, at + 1);
        }
        settle(&compositor, &mut client);
        end(&compositor, &mut client);
        assert_eq!(left(&compositor, &[2, 4]), [], "the {who} closed it");
        let mut heard = said(&compositor, &mut client);
        heard.sort_unstable();
        assert_eq!(heard, ["one is Closed", "three is Closed"]);
        client.say("close two");
        assert_eq!(left(&compositor, &[4]), []);
        client.say("open five root below 10 4 40 20 100 100");
        shown(&compositor, 5);
        client.say("close five");
        assert_eq!(left(&compositor, &[4]), [(100, 100)]);
        client.say("close four");
        let gone = left(&compositor, &[]);
        assert_eq!(gone[1..], [(100, 90), (100, 80), (100, 70), (100, 60)]);
        for line in [
            "open one root below 10 4 40 20 100 60",
            "open two root below 60 4 90 20 100 70",
        ] {
            client.say(line);
        }
        shown(&compositor, 7);
        client.say("close one");
        settle(&compositor, &mut client);
        client.say("rename");
        compositor.wait("a popup outlives its strip", |desk| {
            (desk.popups().count() == 0).then_some(())
        });
        assert!(client.finish());
    }
    Ok(())
}

fn a_popup_answers_a_new_size_with_its_own_picture() -> Result<(), String> {
    let compositor = Scripted::start("told-twice", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open menu root below 10 4 40 20 100 60");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    answers_a_new_size_with_its_own_picture(&compositor, &mut client, 1, (100, 60));
    assert!(client.finish());
    Ok(())
}

/// A new place counts from the commit on that follows the answer.
fn a_popup_that_only_moves_answers() -> Result<(), String> {
    let compositor = Scripted::start("same", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open menu root below 10 4 40 20 100 60");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let before = compositor.with(|desk| {
        desk.resize(1, (100, 60));
        desk.surfaces[1].trace.len()
    });
    compositor.wait("the popup stays where it was", |desk| {
        let popup = desk.surfaces[1].popup.as_ref()?;
        popup.settled.then_some(())
    });
    let since = compositor.with(move |desk| desk.surfaces[1].trace[before..].to_vec());
    assert_eq!(since, ["ack_configure", "commit"], "it draws nothing");
    assert!(client.finish());
    Ok(())
}

fn a_popup_follows_the_room_on_its_monitor() -> Result<(), String> {
    let compositor = Scripted::start("room", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open menu root below 10 4 40 20 900 60");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    assert_eq!(rules(&compositor, 1).size, (800, 60));
    compositor.with(|desk| desk.enlarge("PLAIN-1", (1000, 750)));
    compositor.wait("the popup keeps the old width", |desk| {
        let popup = desk.surfaces[1].popup.as_ref()?;
        (popup.rules.size == (900, 60) && popup.settled).then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_popup_stays_beside_its_parent() -> Result<(), String> {
    let compositor = Scripted::start("beside", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor);
    client.say("move WIDE-1");
    shown(&compositor, 1);
    client.say("open menu root below 10 4 40 20 5000 60");
    shown(&compositor, 2);
    client.say("take menu PLAIN-1");
    settle(&compositor, &mut client);
    let (surfaces, popup) = compositor.with(|desk| {
        let popup = desk.surfaces[2].popup.as_ref().expect("a popup");
        (desk.surfaces.len(), popup.rules.size)
    });
    assert_eq!(surfaces, 3, "it opens on no other monitor");
    assert_eq!(popup, (1280, 60));
    let trace = shown(&compositor, 2);
    let moves = trace.iter().filter(|line| *line == "reposition").count();
    assert_eq!(moves, 0, "it has the room of its parent's monitor at once");
    assert!(client.finish());
    Ok(())
}

fn a_popup_without_numbers_opens() -> Result<(), String> {
    let compositor = Scripted::start("numbers", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open one root below NaN 4 40 NaN NaN 60");
    shown(&compositor, 1);
    let found = rules(&compositor, 1);
    assert_eq!((found.anchor, found.size), ([0, 4, 40, 1], (1, 60)));
    client.say("open two root below -inf 4 inf 20 inf -5");
    shown(&compositor, 2);
    let found = rules(&compositor, 2);
    assert_eq!((found.anchor, found.size.1), ([0, 4, 800, 16], 1));
    assert!(client.finish());
    Ok(())
}

/// The compositor can close the strip while the app still asks for the popup.
fn a_strip_that_goes_takes_its_new_popup_along() -> Result<(), String> {
    let compositor = Scripted::start("snatched", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "shell-menus", |_| {});
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.snatches = true);
    client.say("open menu root below 10 4 40 20 100 60");
    skip_to(&client, "menu is Closed");
    settle(&compositor, &mut client);
    let there = compositor.with(|desk| desk.surfaces.iter().filter(|one| one.alive).count());
    assert_eq!(there, 0);
    assert!(client.finish());
    Ok(())
}

fn a_popup_dismissed_before_it_shows_is_closed() -> Result<(), String> {
    let compositor = Scripted::start("early", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.silent = true);
    client.say("open menu root below 10 4 40 20 100 60");
    compositor.wait("no popup", |desk| desk.surfaces.get(1).map(|_| ()));
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.dismiss(1));
    skip_to(&client, "menu is Closed");
    assert!(client.finish());
    Ok(())
}

fn a_popup_needs_a_window_that_shows() -> Result<(), String> {
    let compositor = Scripted::start("unseen", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "hidden-menus", |_| {});
    client.say("open menu root below 10 4 40 20 100 60");
    skip_to(&client, "menu is Failed(Refused)");
    assert_eq!(compositor.with(|desk| desk.surfaces.len()), 0);
    assert!(client.finish());
    Ok(())
}

fn no_popup_opens_where_the_compositor_has_none() -> Result<(), String> {
    let compositor = Scripted::start(
        "none",
        Offer {
            popups: 0,
            ..offer(&[PLAIN])
        },
    );
    let mut client = start(&compositor);
    client.say("open menu root below 10 4 40 20 100 60");
    skip_to(&client, "no popups");
    skip_to(&client, "menu is Failed(Unsupported(Popup))");
    assert!(client.finish());
    Ok(())
}

/// Presses or releases the primary button with `serial`.
pub(crate) fn button(serial: u32, state: ButtonState) -> impl Fn(&WlPointer, &WlSurface) {
    move |pointer, _| pointer.button(serial, 0, 0x110, state)
}

/// Presses or releases the key that Linux numbers `code` with `serial`.
pub(crate) fn key(serial: u32, code: u32, state: KeyState) -> impl Fn(&WlKeyboard, &WlSurface) {
    move |keyboard, _| keyboard.key(serial, 0, code, state)
}

/// Returns the grab of the only popup, once that shows.
pub(crate) fn grab(compositor: &Scripted) -> Option<(usize, u32)> {
    compositor.wait("no popup shows", |desk| {
        let popup = desk.popups().find(|one| one.picture.is_some())?;
        popup.popup.as_ref().map(|popup| popup.grab)
    })
}

/// Closes the popup "menu" of `client`.
pub(crate) fn close_menu(compositor: &Scripted, client: &mut Client) {
    client.say("close menu");
    let gone = |desk: &Desk| (desk.popups().count() == 0).then_some(());
    compositor.wait("the menu stays", gone);
    said(compositor, client);
}

/// The shadow of a popup that is "shaded".
pub(crate) const SHADOW: Edges<f32> = Edges {
    top: 4.0,
    right: 8.0,
    bottom: 11.5,
    left: 8.0,
};

const MENU: &str = "open menu root below 10 4 40 20 100 60 grab";
const MORE: &str = "open more menu after 0 0 100 20 80 40 grab";

fn a_menu_names_the_press_that_it_opens_on() -> Result<(), String> {
    use ButtonState::{Pressed, Released};
    use KeyState::{Pressed as Down, Released as Up};
    let compositor = Scripted::start("serials", offer(&[PLAIN]));
    compositor.with(|desk| {
        desk.change_rate(Rate {
            delay: 50,
            each_second: 50,
        });
    });
    send_keymap(&compositor, KEYMAP);
    let errors = compositor.write("errors", b"");
    let file = File::create(&errors).expect("the directory is writable");
    let mut client = start_with(&compositor, "menus", |command| {
        command.stderr(file);
    });
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
    });
    for (on, wanted) in [
        ("move", None),
        ("down", Some((0, 21))),
        ("drag", Some((0, 21))),
        ("up", Some((0, 21))),
        ("key", Some((0, 30))),
        ("again", Some((0, 30))),
        ("release", Some((0, 30))),
    ] {
        client.say(&format!("on {on} {MENU}"));
        settle(&compositor, &mut client);
        compositor.with(|desk| {
            desk.point(0, |pointer, surface| pointer.enter(20, surface, 11.0, 5.0));
            desk.point(0, |pointer, _| pointer.motion(0, 12.0, 5.0));
            desk.point(0, button(21, Pressed));
            desk.point(0, |pointer, _| pointer.motion(0, 13.0, 5.0));
            desk.type_at(0, key(30, 30, Down));
            desk.point(0, |pointer, _| pointer.motion(0, 14.0, 5.0));
            desk.point(0, button(22, Released));
            desk.point(0, |pointer, _| pointer.motion(0, 15.0, 5.0));
        });
        if on != "again" {
            compositor.with(|desk| desk.type_at(0, key(31, 30, Up)));
        }
        assert_eq!(grab(&compositor), wanted, "on {on}");
        compositor.with(|desk| {
            desk.type_at(0, key(31, 30, Up));
            desk.point(0, |pointer, surface| pointer.leave(23, surface));
        });
        close_menu(&compositor, &mut client);
    }
    client.say(MENU);
    assert_eq!(grab(&compositor), None, "nobody pressed anything");
    assert_eq!(reports(&errors, "without a press"), 2);
    assert!(client.finish());
    Ok(())
}

/// The overlays of the widgets open in the frame after the press.
fn a_menu_of_the_next_frame_opens_on_the_press_before() -> Result<(), String> {
    type Case = (&'static str, fn(&mut Desk), Option<(usize, u32)>);
    let cases: [Case; 4] = [
        ("later", |_| {}, Some((0, 21))),
        ("soon", |_| {}, None),
        (
            "later",
            |desk| desk.type_at(0, key(30, 30, KeyState::Pressed)),
            Some((0, 30)),
        ),
        (
            "later",
            |desk| desk.point(0, |pointer, _| pointer.motion(0, 12.0, 5.0)),
            Some((0, 21)),
        ),
    ];
    for (when, then, wanted) in cases {
        let compositor = Scripted::start("frame", offer(&[PLAIN]));
        send_keymap(&compositor, KEYMAP);
        let mut client = start(&compositor);
        client.say(&format!("on down {when} {MENU}"));
        settle(&compositor, &mut client);
        compositor.with(|desk| {
            desk.type_at(0, |keyboard, surface| {
                keyboard.enter(1, surface, Vec::new());
            });
        });
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.point(0, |pointer, surface| pointer.enter(20, surface, 11.0, 5.0));
            desk.point(0, button(21, ButtonState::Pressed));
            then(desk);
        });
        assert_eq!(grab(&compositor), wanted, "a menu that opens {when}");
        assert!(client.finish());
    }
    Ok(())
}

fn a_press_ends_with_the_frame_after_it() -> Result<(), String> {
    let compositor = Scripted::start("frame-end", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("on down later on never ready");
    settle(&compositor, &mut client);
    let frames = |desk: &Desk| {
        let trace = desk.surfaces[0].trace.iter();
        trace.filter(|request| *request == "commit").count()
    };
    let before = compositor.with(move |desk| {
        desk.point(0, |pointer, surface| pointer.enter(20, surface, 11.0, 5.0));
        desk.point(0, button(21, ButtonState::Pressed));
        frames(desk)
    });
    compositor.wait("the strip draws no frame", move |desk| {
        (frames(desk) > before).then_some(())
    });
    settle(&compositor, &mut client);
    client.say(MENU);
    assert_eq!(grab(&compositor), None);
    assert!(client.finish());
    Ok(())
}

fn a_menu_names_the_seat_of_its_press() -> Result<(), String> {
    let compositor = Scripted::start(
        "seat",
        Offer {
            seats: 2,
            ..offer(&[PLAIN])
        },
    );
    let mut client = start(&compositor);
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    let pointers = |desk: &Desk| (desk.pointers() == 2).then_some(());
    compositor.wait("one mouse is missing", pointers);
    send_keymap(&compositor, KEYMAP);
    compositor.with(|desk| {
        desk.point_with(1, 0, |pointer, surface| {
            pointer.enter(20, surface, 1.0, 1.0);
        });
        desk.type_on(0, 0, |keyboard, surface| {
            keyboard.enter(20, surface, Vec::new());
        });
        desk.point_with(1, 0, button(21, ButtonState::Pressed));
        desk.type_on(0, 0, key(22, 30, KeyState::Pressed));
        desk.point_with(1, 0, button(23, ButtonState::Released));
    });
    assert_eq!(grab(&compositor), Some((1, 21)));
    assert!(client.finish());
    Ok(())
}

/// Opens the popups that `lines` name, each with a click on the strip.
fn open_menus(compositor: &Scripted, client: &mut Client, lines: &[&str]) {
    for (at, line) in lines.iter().enumerate() {
        client.say(&format!("on up {line}"));
        settle(compositor, client);
        let new = compositor.with(move |desk| {
            let on = desk.surfaces.iter().rposition(|one| one.alive);
            let on = on.filter(|_| at > 0).unwrap_or(0);
            desk.point(on, |pointer, surface| pointer.enter(20, surface, 90.0, 5.0));
            desk.point(on, button(21, ButtonState::Pressed));
            desk.point(on, button(22, ButtonState::Released));
            desk.point(on, |pointer, surface| pointer.leave(23, surface));
            desk.surfaces.len()
        });
        shown(compositor, new);
    }
    said(compositor, client);
}

fn a_menu_on_a_popup_without_a_grab_has_none() -> Result<(), String> {
    let compositor = Scripted::start("loose", offer(&[PLAIN]));
    let mut client = start(&compositor);
    let tip = "open menu root below 10 4 40 20 100 60";
    open_menus(&compositor, &mut client, &[tip, MORE]);
    assert_eq!(grabs(&compositor), [None, None]);
    assert!(client.finish());
    let compositor = Scripted::start("chain", offer(&[PLAIN]));
    let mut client = start(&compositor);
    open_menus(&compositor, &mut client, &[MENU, MORE]);
    assert_eq!(grabs(&compositor), [Some((0, 21)), Some((0, 21))]);
    assert!(client.finish());
    Ok(())
}

/// Returns the grab of each popup that is there.
pub(crate) fn grabs(compositor: &Scripted) -> Vec<Option<(usize, u32)>> {
    compositor.with(|desk| {
        let each = desk.popups().filter_map(|one| one.popup.as_ref());
        each.map(|popup| popup.grab).collect()
    })
}

/// Clicks on the surface numbered `on` at `x`, with `serial` and the next two.
fn click(desk: &mut Desk, on: usize, x: f64, serial: u32) {
    desk.point(on, |pointer, surface| {
        pointer.enter(serial, surface, x, 5.0)
    });
    desk.point(on, button(serial + 1, ButtonState::Pressed));
    desk.point(on, button(serial + 2, ButtonState::Released));
}

fn a_drag_counts_for_the_button_that_went_down_last() -> Result<(), String> {
    let compositor = Scripted::start("buttons", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say(&format!("on drag {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.point(0, |pointer, surface| pointer.enter(20, surface, 11.0, 5.0));
        desk.point(0, button(21, ButtonState::Pressed));
        desk.point(0, |pointer, _| {
            pointer.button(22, 0, 0x111, ButtonState::Pressed);
        });
        desk.point(0, |pointer, _| pointer.motion(0, 12.0, 5.0));
    });
    assert_eq!(grab(&compositor), Some((0, 22)));
    assert!(client.finish());
    Ok(())
}

/// A menu can get a key before its first frame, and open another one on it.
fn a_key_that_comes_early_keeps_its_press() -> Result<(), String> {
    let compositor = Scripted::start("early-key", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = true;
        click(desk, 0, 20.0, 20);
    });
    compositor.wait("no menu", |desk| desk.surfaces.get(1).map(|_| ()));
    settle(&compositor, &mut client);
    client.say(&format!("on key {MORE}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(1, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(1, key(60, 30, KeyState::Pressed));
        desk.type_at(1, key(61, 30, KeyState::Released));
    });
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = false;
        desk.resize(1, (100, 60));
    });
    shown(&compositor, 2);
    assert_eq!(grabs(&compositor), [Some((0, 21)), Some((0, 60))]);
    assert!(client.finish());
    Ok(())
}

/// The key went down before the strip had the keyboard.
fn a_release_alone_is_no_press() -> Result<(), String> {
    let compositor = Scripted::start("loose-key", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    client.say(&format!("on release {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(0, key(61, 30, KeyState::Released));
    });
    assert_eq!(grab(&compositor), None);
    assert!(client.finish());
    Ok(())
}

/// Returns whether the surface numbered `at` asked for the keyboard.
fn asks(desk: &Desk, at: usize) -> bool {
    let surface = desk.surfaces.get(at);
    surface.is_some_and(|surface| surface.trace.iter().any(|request| request == "grab"))
}

fn a_press_gives_one_menu_the_keyboard() -> Result<(), String> {
    let other = "open other root below 60 4 90 20 70 60 grab";
    for when in ["on drag", "later"] {
        let compositor = Scripted::start("once", offer(&[PLAIN]));
        let errors = compositor.write("errors", b"");
        let file = File::create(&errors).expect("the directory is writable");
        let mut client = start_with(&compositor, "menus", |command| {
            command.stderr(file);
        });
        client.say(&format!("on down {MENU} ; {when} {other}"));
        settle(&compositor, &mut client);
        compositor.with(|desk| {
            desk.point(0, |pointer, surface| pointer.enter(20, surface, 11.0, 5.0));
            desk.point(0, button(21, ButtonState::Pressed));
        });
        compositor.wait("no menu takes the keyboard", |desk| {
            asks(desk, 1).then_some(())
        });
        compositor.with(|desk| desk.point(0, |pointer, _| pointer.motion(0, 12.0, 5.0)));
        shown(&compositor, 2);
        assert!(!compositor.with(|desk| asks(desk, 2)), "{when}");
        assert!(client.finish());
        assert_eq!(reports(&errors, "the press of another one"), 1, "{when}");
    }
    Ok(())
}

fn a_seat_that_is_gone_gives_no_menu_the_keyboard() -> Result<(), String> {
    let offer = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("gone-seat", offer);
    let mut client = start(&compositor);
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    let pointers = |desk: &Desk| (desk.pointers() == 2).then_some(());
    compositor.wait("one mouse is missing", pointers);
    compositor.with(|desk| {
        desk.point_with(0, 0, |pointer, surface| {
            pointer.enter(20, surface, 20.0, 5.0);
        });
        desk.point_with(0, 0, button(21, ButtonState::Pressed));
        desk.point_with(0, 0, button(22, ButtonState::Released));
        desk.unplug_seat();
    });
    assert_eq!(grab(&compositor), None);
    client.say(&format!("on up {MORE}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.point_with(1, 1, |pointer, surface| {
            pointer.enter(30, surface, 20.0, 5.0);
        });
        desk.point_with(1, 1, button(31, ButtonState::Pressed));
        desk.point_with(1, 1, button(32, ButtonState::Released));
    });
    shown(&compositor, 2);
    assert_eq!(grabs(&compositor), [None, None]);
    assert!(client.finish());
    Ok(())
}

fn a_menu_that_closes_on_a_press_hears_no_release() -> Result<(), String> {
    let compositor = Scripted::start("closed", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    open_menus(&compositor, &mut client, &[MENU]);
    client.say("on key close menu ; on release open other root below 60 4 90 20 70 60");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.type_at(1, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(1, key(40, 30, KeyState::Pressed));
        desk.type_at(1, key(41, 30, KeyState::Released));
    });
    skip_to(&client, "menu is Closed");
    settle(&compositor, &mut client);
    assert_eq!(grabs(&compositor), [], "it heard the release");
    assert!(client.finish());
    Ok(())
}

/// The menu opens on a mere move, or has no frame yet, when the press comes.
fn a_press_after_a_menu_opened_closes_it() -> Result<(), String> {
    for on in ["move", "up"] {
        let compositor = Scripted::start(on, offer(&[PLAIN]));
        let mut client = start(&compositor);
        client.say(&format!("on {on} {MENU}"));
        settle(&compositor, &mut client);
        compositor.with(move |desk| {
            desk.silent = true;
            if on == "up" {
                click(desk, 0, 20.0, 20);
            }
            desk.point(0, |pointer, surface| pointer.enter(30, surface, 60.0, 5.0));
            desk.point(0, |pointer, _| pointer.motion(0, 61.0, 5.0));
            desk.point(0, button(31, ButtonState::Pressed));
        });
        skip_to(&client, "menu is Closed");
        settle(&compositor, &mut client);
        assert_eq!(grabs(&compositor), [], "on {on}");
        assert!(client.finish());
    }
    Ok(())
}

/// The keyboard goes back only when the protocol objects of the menu go, and only
/// the popup that opened last may.
fn a_menu_takes_the_later_popups_along() -> Result<(), String> {
    let compositor = Scripted::start("along", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("open old root above 10 4 40 20 30 10");
    shown(&compositor, 1);
    open_menus(&compositor, &mut client, &[MENU]);
    client.say("open tip root above 10 4 40 20 40 10");
    shown(&compositor, 3);
    settle(&compositor, &mut client);
    client.say("close menu");
    assert_eq!(left(&compositor, &[1]), [(40, 10), (100, 60)]);
    let mut heard = said(&compositor, &mut client);
    heard.sort_unstable();
    assert_eq!(heard, ["menu is Closed", "tip is Closed"]);
    assert!(client.finish());
    Ok(())
}

/// The compositor takes the strip away right after the click on it.
fn a_strip_that_goes_opens_no_menu() -> Result<(), String> {
    let compositor = Scripted::start("inert", offer(&[PLAIN, WIDE]));
    let mut client = start_with(&compositor, "shell-menus", |_| {});
    shown(&compositor, 0);
    client.say(&format!("on up {MENU}"));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        click(desk, 0, 20.0, 20);
        desk.unplug(PLAIN.name);
    });
    skip_to(&client, "menu is Failed(Refused)");
    settle(&compositor, &mut client);
    assert_eq!(grabs(&compositor), []);
    assert!(client.finish());
    Ok(())
}

fn a_press_elsewhere_closes_the_menus_above_it() -> Result<(), String> {
    let tip = "open tip root above 10 4 40 20 30 10";
    let menu = "menu is Closed";
    let more = "more is Closed";
    for (at, x, wanted) in [
        (0, 60.0, &[more, menu, "root down, open tip"][..]),
        (0, 20.0, &[more, "root down, open menu tip"]),
        (2, 50.0, &["menu down, open menu more tip"]),
        (3, 5.0, &["more down, open menu more tip"]),
    ] {
        let compositor = Scripted::start("elsewhere", offer(&[PLAIN]));
        let mut client = start(&compositor);
        client.say(tip);
        shown(&compositor, 1);
        open_menus(&compositor, &mut client, &[MENU, MORE]);
        compositor.with(move |desk| {
            desk.point(at, |pointer, surface| pointer.enter(40, surface, x, 10.0));
            desk.point(at, button(41, ButtonState::Pressed));
        });
        let mut heard = said(&compositor, &mut client);
        heard.sort_by_key(|line| line.contains(" down"));
        assert_eq!(heard, wanted, "a press at {x} on the surface {at}");
        let tips = compositor.with(|desk| {
            let small =
                |one: &&Surface| one.popup.as_ref().is_some_and(|one| one.rules.size.0 == 30);
            desk.popups().filter(small).count()
        });
        assert_eq!(tips, 1, "a popup without a grab stays");
        assert!(client.finish());
    }
    let compositor = Scripted::start("item", offer(&[PLAIN]));
    let mut client = start(&compositor);
    let more_menu = "open more menu after 0 0 100 6 80 40 grab";
    open_menus(&compositor, &mut client, &[MENU, more_menu]);
    compositor.with(|desk| {
        desk.point(1, |pointer, surface| pointer.enter(40, surface, 50.0, 30.0));
        desk.point(1, button(41, ButtonState::Pressed));
    });
    let mut heard = said(&compositor, &mut client);
    heard.sort_by_key(|line| line.contains(" down"));
    assert_eq!(heard, [more, "menu down, open menu"]);
    assert!(client.finish());
    Ok(())
}

fn a_new_menu_takes_the_place_of_the_open_ones() -> Result<(), String> {
    let compositor = Scripted::start("next", offer(&[PLAIN]));
    let mut client = start(&compositor);
    open_menus(&compositor, &mut client, &[MENU, MORE]);
    client.say("on key open other root below 60 4 90 20 70 60 grab");
    settle(&compositor, &mut client);
    send_keymap(&compositor, KEYMAP);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new());
        });
        desk.type_at(0, key(50, 30, KeyState::Pressed));
        desk.type_at(0, key(51, 30, KeyState::Released));
    });
    shown(&compositor, 3);
    assert_eq!(compositor.with(|desk| desk.popups().count()), 1);
    assert_eq!(grab(&compositor), Some((0, 50)));
    let mut heard = said(&compositor, &mut client);
    heard.retain(|line| line.ends_with("Closed"));
    heard.sort_unstable();
    assert_eq!(heard, ["menu is Closed", "more is Closed"]);
    assert!(client.finish());
    Ok(())
}

fn escape_closes_the_menu_that_has_the_keyboard() -> Result<(), String> {
    const ESCAPE: u32 = 1;
    let compositor = Scripted::start("escape", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start(&compositor);
    open_menus(&compositor, &mut client, &[MENU, MORE]);
    for (at, wanted) in [(2, "more is Closed"), (1, "menu is Closed")] {
        compositor.with(move |desk| {
            desk.type_at(at, |keyboard, surface| {
                keyboard.enter(1, surface, Vec::new());
            });
            desk.type_at(at, key(50, ESCAPE, KeyState::Pressed));
            desk.type_at(at, key(51, ESCAPE, KeyState::Released));
        });
        compositor.wait("the menu stays", move |desk| {
            (desk.popups().count() == at - 1).then_some(())
        });
        let mut heard = said(&compositor, &mut client);
        heard.retain(|line| line.ends_with("Closed"));
        assert_eq!(heard, [wanted]);
    }
    assert!(client.finish());
    Ok(())
}

fn a_menu_of_a_panel_takes_the_keys_and_gives_them_back() -> Result<(), String> {
    const A: u32 = 30;
    const ESCAPE: u32 = 1;
    const Q: u32 = 16;
    let session = Wayland::start("menu", &[("zwlr_layer_shell_v1", 4)])?;
    let window = Client::start(session.client(&this("types-window")));
    wait_for_window(&session, &window);
    let mut client = Client::start(session.client(&this("menus")));
    client.say("where");
    let (_, here) = client.until(|line| line.starts_with("on "));
    let here = here.expect("a monitor");
    let (_, left) = here.rsplit_once(' ').expect("a name and a place");
    let left: u32 = left.parse().expect("a place");
    let tap = |code: u32| {
        session.key(code, true);
        session.key(code, false);
    };
    for end in ["escape", "press", "nested"] {
        client.say(&format!("on up {MENU}"));
        client.say("ready");
        skip_to(&client, "ready");
        session.click(left + 24, 12);
        skip_to(&window, "it focused false");
        tap(A);
        skip_to(&client, "menu key 'a'");
        match end {
            "nested" => {
                client.say(&format!("on up {MORE}"));
                client.say("ready");
                skip_to(&client, "ready");
                session.click(left + 64, 60);
                skip_to(&client, "menu focused false");
                tap(A);
                skip_to(&client, "more key 'a'");
                tap(ESCAPE);
                skip_to(&client, "more is Closed");
                skip_to(&client, "menu focused true");
                tap(A);
                skip_to(&client, "menu key 'a'");
                tap(ESCAPE);
            }
            "escape" => tap(ESCAPE),
            _ => session.click(left + 600, 400),
        }
        skip_to(&client, "menu is Closed");
        skip_to(&window, "it focused true");
        tap(Q);
        skip_to(&window, "it left down 'q' \"q\"");
    }
    assert!(client.finish());
    assert!(window.finish());
    Ok(())
}

/// Waits until one of the monitors of `session` shows the popups and nothing else
/// of their color at `wanted`, which are logical pixels at `scale`. Returns the
/// number of the monitor.
fn find_popups(session: &Wayland, scale: f32, wanted: [f32; 4]) -> usize {
    let mut last = Vec::new();
    let shown = wait_for(|| {
        let blue = |picture: Picture| picture.bounds(|pixel| pixel == [255, 0, 0]);
        last = session.pictures().into_iter().map(blue).collect();
        let near = |found: &Option<[u32; 4]>| {
            let each = |found: [u32; 4]| found.into_iter().zip(wanted);
            let near = |(found, wanted): (u32, f32)| (found as f32 - wanted * scale).abs() < 1.5;
            found.is_some_and(|found| each(found).all(near))
        };
        let others = last.iter().flatten().count();
        last.iter().position(near).filter(|_| others == 1)
    });
    shown.unwrap_or_else(|| panic!("no popup at {wanted:?} at the scale {scale}: {last:?}"))
}

fn a_popup_stays_on_its_monitor_at_every_scale() -> Result<(), String> {
    let needs = [
        ("zwlr_layer_shell_v1", 4),
        ("zwlr_output_manager_v1", 1),
        ("zwlr_screencopy_manager_v1", 1),
    ];
    let session = Wayland::start("edges", &needs)?;
    for (size, scale) in [((1280, 720), 1.0), ((1280, 720), 1.25), ((1600, 900), 2.0)] {
        session.arrange(size, scale.into());
        let mut client = Client::start(session.client(&this("menus")));
        let (width, height) = (size.0 as f32 / scale, size.1 as f32 / scale);
        let right = width - 38.0;
        let below = [14.0, 22.0, 114.0, 82.0];
        let slides = [width - 100.0, 22.0, width, 82.0];
        for (open, wanted) in [
            (String::from("below 10 4 40 20 100 60"), below),
            (String::from("above 10 4 40 20 100 60"), below),
            (
                format!("below {right} 4 {} 20 100 60", right + 20.0),
                slides,
            ),
            (
                String::from("below 10 4 40 20 100 5000"),
                [14.0, 0.0, 114.0, height],
            ),
        ] {
            client.say(&format!("open menu root {open}"));
            find_popups(&session, scale, wanted);
            if wanted == slides {
                client.say("open more menu after 0 0 100 20 80 40");
                find_popups(&session, scale, [width - 180.0, 22.0, width, 82.0]);
            }
            client.say("close menu");
            assert!(gone(&session), "a popup stays");
        }
        let strip = || {
            let white = |one: Picture| one.bounds(|pixel| pixel == [255; 3]).is_some();
            session.pictures().into_iter().position(white)
        };
        let before = strip();
        client.say("where");
        let (_, here) = client.until(|line| line.starts_with("on "));
        let there = match here.as_deref() {
            Some(on) if on.starts_with("on HEADLESS-1") => "HEADLESS-2",
            _ => "HEADLESS-1",
        };
        client.say(&format!("move {there}"));
        let moved = wait_for(|| strip().filter(|now| Some(*now) != before));
        assert!(moved.is_some(), "the strip stays on its monitor");
        client.say("open menu root below 10 4 40 20 100 60");
        let on = find_popups(&session, scale, below);
        assert_eq!(Some(on), moved, "it is on the monitor of its strip");
        assert!(client.finish());
    }
    Ok(())
}

/// Waits until no monitor of `session` shows a popup.
fn gone(session: &Wayland) -> bool {
    let none = |one: Picture| one.bounds(|pixel| pixel == [255, 0, 0]).is_none();
    wait_for(|| session.pictures().into_iter().all(none).then_some(())).is_some()
}

/// A window of the client that can have popups.
struct Opened {
    /// The scope of its content, in which its popups open.
    scope: Owner,
    size: RwSignal<Size>,
}

thread_local! {
    static OPENED: RefCell<HashMap<String, Opened>> = RefCell::default();
    static HANDLES: RefCell<HashMap<String, WindowHandle>> = RefCell::default();
    /// An event and what to do when it happens.
    static ARMED: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// What the strip does in its next frame.
    static LATER: RefCell<Option<RwSignal<String>>> = const { RefCell::new(None) };
}

/// Remembers the scope that runs as the window `name`.
fn note(name: &str, size: RwSignal<Size>) {
    let scope = Owner::current().expect("a build has a scope");
    OPENED.with_borrow_mut(|all| all.insert(name.to_owned(), Opened { scope, size }));
}

/// The content of the popup `name`.
fn content(name: &str, size: RwSignal<Size>) -> Element<Panel> {
    note(name, size.clone());
    let height = size.clone();
    listens(name)
        .width(move || px(size.get().width))
        .height(move || px(height.get().height))
        .background(Color::rgb(0, 0, 255))
}

/// An element that tells what happens to the window `name`, and does what waits
/// for that.
fn listens(name: &str) -> Element<Panel> {
    let (down, drags) = (name.to_owned(), Rc::new(Cell::new(false)));
    let (pressed, released) = (Rc::clone(&drags), Rc::clone(&drags));
    let keys = name.to_owned();
    let (shows, mut before) = (name.to_owned(), window::focused());
    RenderEffect::new(move || {
        let focused = window::focused();
        if std::mem::replace(&mut before, focused) != focused {
            println!("{shows} focused {focused}");
        }
    });
    panel()
        .on_pointer_down(move |_| {
            pressed.set(true);
            println!("{down} down, open {}", still_open().join(" "));
            happens("down");
        })
        .on_pointer_move(move |_| happens(if drags.get() { "drag" } else { "move" }))
        .on_pointer_up(move |_| {
            released.set(false);
            happens("up");
        })
        .on_long_press(|_| happens("long"))
        .focusable()
        .autofocus()
        .on_key(move |event| {
            if let Key::Character(key) = &event.key {
                if event.pressed && !event.repeat {
                    println!("{keys} key '{key}'");
                }
                happens(match (event.pressed, event.repeat) {
                    (true, false) => "key",
                    (true, true) => "again",
                    _ => "release",
                });
            }
            Handled::No
        })
}

/// Returns the names of the popups that are open.
fn still_open() -> Vec<String> {
    let mut open: Vec<_> = HANDLES.with_borrow(|all| {
        let open = all.iter().filter(|(_, handle)| !handle.state().is_over());
        open.map(|(name, _)| name.clone()).collect()
    });
    open.sort_unstable();
    open
}

/// Does what waits for `event`, once.
fn happens(event: &str) {
    let armed = ARMED.with_borrow_mut(|armed| armed.take_if(|(on, _)| on == event));
    if let Some((_, line)) = armed {
        follow(&line);
    }
}

/// Opens a popup as `words` say: its name, that of its parent, the side, further
/// words on the place, the edges of the anchor, the size, and whether it grabs.
fn open(words: &[&str]) {
    let mut words = words.to_vec();
    let grab = words.last() == Some(&"grab");
    words.truncate(words.len() - usize::from(grab));
    let (words, numbers) = words.split_at(words.len() - 6);
    let numbers: Vec<f32> = numbers
        .iter()
        .map(|number| number.parse().expect("a number"))
        .collect();
    let mut place = PopupPlace::new(Rect::new(numbers[0], numbers[1], numbers[2], numbers[3]));
    for word in &words[2..] {
        place = match *word {
            "below" => place.side(PopupSide::Below),
            "above" => place.side(PopupSide::Above),
            "after" => place.side(PopupSide::After),
            "before" => place.side(PopupSide::Before),
            "end" => place.align(PopupAlign::End),
            "left" => place.direction(WritingDirection::RightToLeft),
            "shaded" => place.shadow(SHADOW),
            other => panic!("no place is {other}"),
        };
    }
    let place = place.grab(grab);
    let size = RwSignal::new(Size::new(numbers[4], numbers[5]));
    let name = words[0].to_owned();
    let scope = OPENED.with_borrow(|all| all[words[1]].scope.clone());
    let attributes = WindowAttributes::new()
        .role(SurfaceRole::Popup(place))
        .clear_color(Color::TRANSPARENT);
    let shows = name.clone();
    let handle = scope.with(|| window::open(attributes, move || content(&shows, size)));
    HANDLES.with_borrow_mut(|all| all.insert(name.clone(), handle.clone()));
    let app = OPENED.with_borrow(|all| all["app"].scope.clone());
    app.with(|| {
        RenderEffect::new(move || {
            if handle.state().is_over() {
                println!("{name} is {:?}", handle.state());
            }
        });
    });
}

/// Does what `line` says, and returns whether it knows it.
///
/// A semicolon joins two of them, the second of which waits for the event that the
/// first one names, if it does.
fn follow(line: &str) -> bool {
    if let Some((one, next)) = line.split_once(" ; ") {
        if let Some(armed) = one.strip_prefix("on ") {
            let (event, then) = armed.split_once(' ').expect("an event and a deed");
            ARMED.set(Some((event.to_owned(), format!("{then} ; {next}"))));
            return true;
        }
        return follow(one) && follow(next);
    }
    let words: Vec<_> = line.split(' ').collect();
    match words[..] {
        ["on", event, ..] => {
            let then = words[2..].join(" ");
            ARMED.set(Some((event.to_owned(), then)));
        }
        ["ready"] => println!("ready"),
        ["later", ..] => LATER.with_borrow(|later| {
            let later = later.as_ref().expect("the strip is built");
            later.set(words[1..].join(" "));
        }),
        ["soon", ..] => {
            let then = words[1..].join(" ");
            let root = OPENED.with_borrow(|all| all["root"].scope.clone());
            root.with(|| {
                timer::after(Duration::from_millis(100), move || {
                    follow(&then);
                });
            });
        }
        ["open", ..] => open(&words[1..]),
        ["close", name] => {
            HANDLES.with_borrow(|all| all[name].clone()).close();
        }
        ["take", name, output] => {
            let scope = OPENED.with_borrow(|all| all[name].scope.clone());
            scope.with(|| window::set_output(monitor(output)));
        }
        ["where"] => {
            let root = OPENED.with_borrow(|all| all["root"].scope.clone());
            root.with(|| {
                RenderEffect::new(|| {
                    if let Some(output) = window::output() {
                        let name = output.name.unwrap_or_default();
                        println!("on {name} {}", output.position.x);
                    }
                });
            });
        }
        ["narrow", name, ref edges @ ..] => {
            let edge = |at: usize| edges[at].parse().expect("a number");
            let part = Rect::new(edge(0), edge(1), edge(2), edge(3));
            let scope = OPENED.with_borrow(|all| all[name].scope.clone());
            scope.with(|| window::set_input_region(Some(vec![part])));
        }
        ["size", name, width, height] => {
            let size = OPENED.with_borrow(|all| all[name].size.clone());
            let number = |word: &str| word.parse().expect("a number");
            size.set(Size::new(number(width), number(height)));
        }
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let options = match name {
        "menus" => strip().into(),
        "hidden-menus" | "shell-menus" => hidden(RendererChoice::Cpu),
        "window-menus" => WindowAttributes::new()
            .size(Size::new(200.0, 100.0))
            .clear_color(Color::WHITE)
            .transparent(true)
            .into(),
        _ => return None,
    };
    let is_window = name == "window-menus";
    if name == "shell-menus" {
        let build = || {
            note("app", RwSignal::new(Size::default()));
            window::open(strip(), || {
                note("root", RwSignal::new(Size::default()));
                listens("root").width(pct(100.0)).height(pct(100.0))
            });
            panel()
        };
        return Some(exit(run_with(options, build, |_| listen_for(follow))));
    }
    let build = move || {
        note("app", RwSignal::new(Size::default()));
        note("root", RwSignal::new(Size::default()));
        if !window::supports(Capability::Popup) {
            println!("no popups");
        }
        if is_window {
            RenderEffect::new(|| {
                println!("clear {}", window::supports(Capability::Transparency));
            });
        }
        let later = RwSignal::new(String::new());
        LATER.set(Some(later.clone()));
        RenderEffect::new(move || {
            let line = later.get();
            if !line.is_empty() {
                follow(&line);
            }
        });
        listens("root").width(pct(100.0)).height(pct(100.0))
    };
    Some(exit(run_with(options, build, |_| listen_for(follow))))
}
