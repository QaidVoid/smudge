//! The popups of the surfaces of a desktop shell, on a compositor that a check
//! scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::ExitCode;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{WritingDirection, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, PopupAlign, PopupPlace, PopupSide, SurfaceRole, WindowAttributes,
    WindowHandle,
};
use smudge_platform::{RendererChoice, run_with};

use crate::layers::{
    PLAIN, WIDE, assert_says, exit, hidden, listen_for, monitor, offer, said, settle, shown,
    start_with, strip,
};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Rules, Scripted};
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
        "popups_close_from_the_top_down",
        popups_close_from_the_top_down,
    ),
    (
        "a_popup_leaves_those_that_opened_later",
        a_popup_leaves_those_that_opened_later,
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
fn rules(compositor: &Scripted, at: usize) -> Rules {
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
    assert_says(&client, &["menu is Closed"]);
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
    assert_says(&client, &["menu is Closed"]);
    assert!(client.finish());
    Ok(())
}

fn a_popup_needs_a_window_that_shows() -> Result<(), String> {
    let compositor = Scripted::start("unseen", offer(&[PLAIN]));
    let mut client = start_with(&compositor, "hidden-menus", |_| {});
    client.say("open menu root below 10 4 40 20 100 60");
    assert_says(&client, &["menu is Failed(Refused)"]);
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
    assert_says(
        &client,
        &["no popups", "menu is Failed(Unsupported(Popup))"],
    );
    assert!(client.finish());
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
            Some("on HEADLESS-1") => "HEADLESS-2",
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
    panel()
        .width(move || px(size.get().width))
        .height(move || px(height.get().height))
        .background(Color::rgb(0, 0, 255))
}

/// Opens a popup as `words` say: its name, that of its parent, the side, further
/// words on the place, the edges of the anchor, and the size.
fn open(words: &[&str]) {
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
            other => panic!("no place is {other}"),
        };
    }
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
fn follow(line: &str) -> bool {
    let words: Vec<_> = line.split(' ').collect();
    match words[..] {
        ["open", ..] => open(&words[1..]),
        ["close", name] => {
            HANDLES.with_borrow(|all| all[name].clone()).close();
        }
        ["take", name, output] => {
            let scope = OPENED.with_borrow(|all| all[name].scope.clone());
            scope.with(|| window::set_output(monitor(output)));
        }
        ["where"] => {
            let output = window::output().and_then(|output| output.name);
            println!("on {}", output.unwrap_or_default());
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
        _ => return None,
    };
    if name == "shell-menus" {
        let build = || {
            note("app", RwSignal::new(Size::default()));
            window::open(strip(), || {
                note("root", RwSignal::new(Size::default()));
                panel()
            });
            panel()
        };
        return Some(exit(run_with(options, build, |_| listen_for(follow))));
    }
    let build = || {
        note("app", RwSignal::new(Size::default()));
        note("root", RwSignal::new(Size::default()));
        if !window::supports(Capability::Popup) {
            println!("no popups");
        }
        panel()
    };
    Some(exit(run_with(options, build, |_| listen_for(follow))))
}
