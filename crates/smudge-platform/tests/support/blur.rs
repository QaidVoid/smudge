//! The blur behind the surfaces of a desktop shell, on a compositor that a check
//! scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::{Color, Corners, Rect, Size};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, BlurRegion, Capability, PopupPlace, SurfaceRole, WindowAttributes,
};
use smudge_platform::{ClientFrame, WindowOptions, run_with};
use smudge_widgets::window_frame;
use wayland_server::protocol::wl_shm::Format;

use crate::layers::{PLAIN, exit, listen_for, offer, settle, shown, strip};
use crate::linux::{Check, this};
use crate::popups::SHADOW;
use crate::scripted::{Offer, Scripted};
use crate::server::Client;
use crate::toplevels::{gone, start_native};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_blur_comes_and_goes_with_the_compositor",
        a_blur_comes_and_goes_with_the_compositor,
    ),
    (
        "a_blur_follows_the_size_of_its_window",
        a_blur_follows_the_size_of_its_window,
    ),
    (
        "a_window_that_comes_back_blurs_from_its_first_picture_on",
        a_window_that_comes_back_blurs_from_its_first_picture_on,
    ),
    (
        "a_blur_changes_together_with_the_colors",
        a_blur_changes_together_with_the_colors,
    ),
    (
        "a_transparent_window_shows_what_is_behind_it",
        a_transparent_window_shows_what_is_behind_it,
    ),
    (
        "a_transparent_first_window_blurs_from_its_first_picture_on",
        a_transparent_first_window_blurs_from_its_first_picture_on,
    ),
    (
        "a_transparent_window_blurs_and_shows_through_inside_of_a_frame",
        a_transparent_window_blurs_and_shows_through_inside_of_a_frame,
    ),
    (
        "a_blur_without_sense_does_not_end_the_app",
        a_blur_without_sense_does_not_end_the_app,
    ),
];

fn effects(blurs: bool) -> Offer {
    Offer {
        blurs: Some(blurs),
        ..offer(&[PLAIN])
    }
}

/// Starts a compositor that knows effects and may blur, with a client.
fn start(name: &str, blurs: bool) -> (Scripted, Client) {
    let compositor = Scripted::start(name, effects(blurs));
    let client = Client::start(compositor.client(&this("blurs")));
    (compositor, client)
}

/// Waits until `client` says `line`.
fn hears(client: &Client, line: &str) {
    let (before, last) = client.until(|said| said == line);
    assert!(last.is_some(), "no {line} in {before:#?}");
}

/// Returns what blurs behind the surface numbered `at`.
fn blurred(compositor: &Scripted, at: usize) -> Vec<[i32; 4]> {
    compositor.with(move |desk| desk.surfaces[at].blurred.clone())
}

/// Waits until something else than `old` blurs behind the surface numbered `at`,
/// and returns it. A blur that changes right after a picture waits until the
/// compositor asks for the next one.
fn wait_for_change(compositor: &Scripted, at: usize, old: &[[i32; 4]]) -> Vec<[i32; 4]> {
    let old = old.to_vec();
    compositor.wait("no other blur", move |desk| {
        let blurred = &desk.surfaces[at].blurred;
        (*blurred != old).then(|| blurred.clone())
    })
}

/// Returns what the client asked of the surface numbered `at` since the last call.
fn news(compositor: &Scripted, at: usize) -> Vec<String> {
    compositor.with(move |desk| std::mem::take(&mut desk.surfaces[at].trace))
}

/// Returns whether `rects` fill the window with the corner and the size `frame` but for
/// what round corners of `radius` leave out.
fn fills(rects: &[[i32; 4]], frame: [i32; 4], radius: i32) -> bool {
    let [left, top, width, height] = frame;
    let blurs = |x: i32, y: i32| {
        let holds =
            |[a, b, wide, high]: [i32; 4]| (a..a + wide).contains(&x) && (b..b + high).contains(&y);
        rects.iter().copied().any(holds)
    };
    let (right, bottom) = (left + width - 1, top + height - 1);
    let inside = rects.iter().all(|[x, y, wide, high]| {
        *x >= left && *y >= top && x + wide - 1 <= right && y + high - 1 <= bottom
    });
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let (middle, center) = (left + width / 2, top + height / 2);
    inside
        && corners.iter().all(|(x, y)| blurs(*x, *y) == (radius == 0))
        && [
            (middle, top),
            (middle, bottom),
            (left, center),
            (right, center),
        ]
        .iter()
        .all(|(x, y)| blurs(*x, *y))
        && blurs(left + radius, top + radius)
}

/// Waits until the surface numbered `at` shows a picture of `size`, whose commit
/// brought a blur that [fills](fills) `frame`. The blur of the first picture may come
/// in an earlier commit, because nothing shows before that picture.
fn wait_for_blur(compositor: &Scripted, at: usize, size: (i32, i32), frame: [i32; 4], radius: i32) {
    let there = compositor.wait("no picture of the size", move |desk| {
        let surface = desk.surfaces.get(at)?;
        let picture = surface.picture.as_ref()?;
        (picture.size == size).then(|| (surface.blurred.clone(), surface.trace.clone()))
    });
    let (rects, trace) = there;
    assert!(fills(&rects, frame, radius), "{rects:?}");
    let picture = format!("attach {} {}", size.0, size.1);
    let first = trace.iter().position(|one| *one == picture);
    let first = first.expect("a picture of the size");
    let before = &trace[..first];
    let since = before.iter().rposition(|one| one == "commit");
    let since = since.filter(|_| before.iter().any(|one| one.starts_with("attach")));
    let since = since.map_or(0, |at| at + 1);
    assert!(
        trace[since..first].contains(&String::from("set_blur_region")),
        "the picture came without its blur: {trace:#?}"
    );
}

fn a_blur_comes_and_goes_with_the_compositor() -> Result<(), String> {
    let compositor = Scripted::start("no-blur", offer(&[PLAIN]));
    let mut client = Client::start(compositor.client(&this("blurs")));
    hears(&client, "blurs false");
    client.say("all strip 8");
    settle(&compositor, &mut client);
    assert!(client.finish());

    let (compositor, mut client) = start("blur", false);
    hears(&client, "blurs false");
    shown(&compositor, 0);
    client.say("all strip 8");
    settle(&compositor, &mut client);
    let asks = |one: &String| one.contains("blur") || one.contains("effect");
    let asked = |compositor: &Scripted| news(compositor, 0).into_iter().filter(asks).count();
    assert_eq!(asked(&compositor), 0, "nothing blurs yet");

    compositor.with(|desk| desk.let_blur(true));
    hears(&client, "blurs true");
    settle(&compositor, &mut client);
    let rects = blurred(&compositor, 0);
    assert!(fills(&rects, [0, 0, 800, 32], 8), "{rects:?}");

    news(&compositor, 0);
    compositor.with(|desk| desk.let_blur(false));
    hears(&client, "blurs false");
    settle(&compositor, &mut client);
    assert_eq!(asked(&compositor), 0, "the compositor stopped by itself");

    compositor.with(|desk| {
        desk.surfaces[0].blurred.clear();
        desk.let_blur(true);
    });
    hears(&client, "blurs true");
    settle(&compositor, &mut client);
    assert_eq!(blurred(&compositor, 0), rects, "it does not come back");

    compositor.with(|desk| desk.let_blur(false));
    hears(&client, "blurs false");
    client.say("none strip");
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.let_blur(true));
    hears(&client, "blurs true");
    settle(&compositor, &mut client);
    assert_eq!(blurred(&compositor, 0), [[0; 4]; 0], "the app took it back");
    assert!(client.finish());
    Ok(())
}

fn a_blur_follows_the_size_of_its_window() -> Result<(), String> {
    let (compositor, mut client) = start("blur-size", true);
    hears(&client, "blurs true");
    shown(&compositor, 0);
    client.say("all strip 8");
    settle(&compositor, &mut client);
    client.say("open window");
    wait_for_blur(&compositor, 1, (300, 200), [0, 0, 300, 200], 8);
    client.say("open popup");
    wait_for_blur(&compositor, 2, (116, 76), [8, 4, 100, 60], 8);
    settle(&compositor, &mut client);
    for (at, size, frame) in [
        (0, (700, 40), [0, 0, 700, 40]),
        (1, (320, 240), [0, 0, 320, 240]),
        (2, (120, 80), [8, 4, 120, 80]),
    ] {
        news(&compositor, at);
        compositor.with(move |desk| desk.resize(at, size));
        let shadow = if at == 2 { (16, 16) } else { (0, 0) };
        let size = (size.0 as i32 + shadow.0, size.1 as i32 + shadow.1);
        wait_for_blur(&compositor, at, size, frame, 8);
    }
    let whole = blurred(&compositor, 1);
    client.say("parts window 10,10,50,40,4 300,200,900,900,0 -50,-50,-10,-10,0");
    let rects = wait_for_change(&compositor, 1, &whole);
    let (last, part) = rects.split_last().expect("two parts");
    assert!(fills(part, [10, 10, 40, 30], 4), "{rects:?}");
    assert_eq!(*last, [300, 200, 20, 40], "it ends with the window");
    client.say("none window");
    assert_eq!(wait_for_change(&compositor, 1, &rects), [[0; 4]; 0]);
    assert!(client.finish());
    Ok(())
}

fn a_window_that_comes_back_blurs_from_its_first_picture_on() -> Result<(), String> {
    let (compositor, mut client) = start("blur-hides", true);
    hears(&client, "blurs true");
    shown(&compositor, 0);
    client.say("open window");
    wait_for_blur(&compositor, 1, (300, 200), [0, 0, 300, 200], 8);
    client.say("hide window");
    gone(&compositor, 1);
    let left = compositor.with(|desk| desk.surfaces[1].has_effect());
    assert!(!left, "the effect outlives its surface");
    client.say("show window");
    wait_for_blur(&compositor, 2, (300, 200), [0, 0, 300, 200], 8);
    client.say("hide window");
    gone(&compositor, 2);
    client.say("all window 0");
    client.say("show window");
    wait_for_blur(&compositor, 3, (300, 200), [0, 0, 300, 200], 0);

    compositor.with(|desk| desk.silent = true);
    client.say("open later");
    compositor.wait("no window opens", |desk| desk.surfaces.get(4).map(|_| ()));
    client.say("all later 0");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.silent = false;
        desk.tell(4, (0, 0), &[]);
    });
    wait_for_blur(&compositor, 4, (300, 200), [0, 0, 300, 200], 0);
    assert!(client.finish());
    Ok(())
}

/// Returns whether the surface numbered `at` is opaque, and its first and its last pixel.
fn shows(compositor: &Scripted, at: usize) -> (bool, [u8; 4], [u8; 4]) {
    let picture = compositor.with(move |desk| desk.surfaces[at].picture.clone());
    let picture = picture.expect("it shows something");
    assert_eq!(picture.format, Format::Argb8888);
    let pixels = picture.pixels.as_chunks::<4>().0;
    (picture.opaque, pixels[0], pixels[pixels.len() - 1])
}

/// Waits until the surface numbered `at` lets what is behind it through, with this
/// first pixel and a clear last one.
fn wait_for_color(compositor: &Scripted, at: usize, first: [u8; 4]) {
    compositor.wait("no picture of the color", move |desk| {
        let picture = desk.surfaces[at].picture.as_ref()?;
        let pixels = picture.pixels.as_chunks::<4>().0;
        let clear = !picture.opaque && pixels[pixels.len() - 1] == [0; 4];
        (clear && pixels[0] == first).then_some(())
    });
}

fn a_transparent_window_shows_what_is_behind_it() -> Result<(), String> {
    let (compositor, mut client) = start("transparent", false);
    hears(&client, "blurs false");
    shown(&compositor, 0);
    client.say("open window");
    shown(&compositor, 1);
    client.say("open glass");
    shown(&compositor, 2);
    let shows = |at: usize| shows(&compositor, at);
    let color = shows(1);
    assert!(color.0, "nothing is behind an ordinary window");
    assert_eq!(color.2[3], 255);
    let blue = [128, 0, 0, 128];
    assert_eq!(shows(2), (false, blue, [0; 4]));
    client.say("paint glass");
    wait_for_color(&compositor, 2, [0, 0, 128, 128]);
    compositor.with(|desk| desk.resize(2, (320, 240)));
    compositor.wait("no picture of the size", |desk| {
        let picture = desk.surfaces[2].picture.as_ref()?;
        (picture.size == (320, 240)).then_some(())
    });
    client.say("paint glass");
    wait_for_color(&compositor, 2, [0, 0, 64, 128]);
    assert!(client.finish());
    Ok(())
}

fn a_transparent_first_window_blurs_from_its_first_picture_on() -> Result<(), String> {
    let compositor = Scripted::start("blur-first", effects(true));
    let mut client = start_native(&compositor, "blurs-first");
    wait_for_blur(&compositor, 0, (300, 200), [0, 0, 300, 200], 8);
    let blue = [128, 0, 0, 128];
    assert_eq!(shows(&compositor, 0), (false, blue, [0; 4]));
    compositor.with(|desk| desk.resize(0, (320, 240)));
    wait_for_blur(&compositor, 0, (320, 240), [0, 0, 320, 240], 8);
    settle(&compositor, &mut client);
    assert_eq!(shows(&compositor, 0), (false, blue, [0; 4]));
    assert!(client.finish());
    Ok(())
}

fn a_transparent_window_blurs_and_shows_through_inside_of_a_frame() -> Result<(), String> {
    let offer = Offer {
        decorations: false,
        ..effects(true)
    };
    let compositor = Scripted::start("blur-framed", offer);
    let mut client = start_native(&compositor, "blurs-framed");
    let looks = |client: &mut Client, at: usize, size: (i32, i32)| {
        wait_for_blur(&compositor, at, size, [0, 0, size.0, size.1], 8);
        settle(&compositor, client);
        let picture = compositor.with(move |desk| desk.surfaces[at].picture.clone());
        let picture = picture.expect("it shows something");
        assert!(!picture.opaque);
        let pixels = picture.pixels.as_chunks::<4>().0;
        let pixel = |x: i32, y: i32| pixels[(y * size.0 + x) as usize];
        let (right, bottom) = (size.0 - 1, size.1 - 1);
        for (x, y) in [
            (0, 0),
            (right, 0),
            (3, 20),
            (3, bottom - 20),
            (right, bottom),
        ] {
            assert_eq!(pixel(x, y)[3], 255, "the frame at {x} {y} of {size:?}");
        }
        assert_eq!(pixel(60, 50), [128, 0, 0, 128], "the color of the app");
        assert_eq!(pixel(right - 10, bottom - 10), [0; 4], "nothing is there");
    };
    looks(&mut client, 0, (300, 200));
    compositor.with(|desk| desk.tell(0, (320, 240), &[]));
    looks(&mut client, 0, (320, 240));
    client.say("hide glass");
    gone(&compositor, 0);
    client.say("show glass");
    looks(&mut client, 1, (320, 240));
    assert!(client.finish());
    Ok(())
}

/// Returns what each commit of `trace` brought, without those that brought nothing.
fn commits(trace: &[String]) -> Vec<Vec<&str>> {
    let each = trace.split(|one| one == "commit").map(|commit| {
        let news = commit.iter().map(String::as_str);
        news.filter(|one| *one != "frame").collect::<Vec<_>>()
    });
    each.filter(|commit| !commit.is_empty()).collect()
}

fn a_blur_changes_together_with_the_colors() -> Result<(), String> {
    const BLUR: &str = "set_blur_region";
    const PICTURE: &str = "attach 800 32";
    let (compositor, mut client) = start("blur-color", true);
    hears(&client, "blurs true");
    shown(&compositor, 0);
    settle(&compositor, &mut client);
    news(&compositor, 0);
    let brings = |client: &mut Client, line: &str| {
        client.say(line);
        if line == "grow" {
            hears(client, "grown");
        }
        settle(&compositor, client);
        news(&compositor, 0)
    };
    assert_eq!(commits(&brings(&mut client, "paint strip")), [[PICTURE]]);
    let first = brings(&mut client, "both strip 8");
    assert_eq!(commits(&first), [["get_background_effect", BLUR, PICTURE]]);
    assert_eq!(
        commits(&brings(&mut client, "both strip 6")),
        [[BLUR, PICTURE]]
    );
    assert_eq!(commits(&brings(&mut client, "all strip 4")), [[BLUR]]);
    assert_eq!(commits(&brings(&mut client, "all strip 4")), [[""; 0]; 0]);
    assert_eq!(
        commits(&brings(&mut client, "parts strip 0,0,40,20,0")),
        [[BLUR]]
    );
    assert_eq!(
        commits(&brings(&mut client, "parts strip 0,0,40.5,20,0")),
        [[""; 0]; 0]
    );

    let grows = brings(&mut client, "grow");
    let steps = commits(&grows);
    let pictures = steps.iter().filter(|step| step.contains(&PICTURE));
    assert_eq!(pictures.count(), 5, "{steps:#?}");
    let alone = |step: &Vec<&str>| !step.contains(&BLUR) || !step.contains(&PICTURE);
    assert!(!steps.iter().any(alone), "one of them trails: {steps:#?}");

    compositor.with(|desk| desk.holds_frames = true);
    brings(&mut client, "paint strip");
    let early = brings(&mut client, "both strip 8");
    assert_eq!(commits(&early), [[""; 0]; 0], "the colors wait");
    compositor.with(|desk| desk.holds_frames = false);
    let later = brings(&mut client, "none");
    assert_eq!(commits(&later), [[BLUR, PICTURE]]);
    assert!(client.finish());
    Ok(())
}

fn a_blur_without_sense_does_not_end_the_app() -> Result<(), String> {
    let (compositor, mut client) = start("blur-many", true);
    hears(&client, "blurs true");
    shown(&compositor, 0);
    client.say("all strip NaN");
    settle(&compositor, &mut client);
    assert_eq!(blurred(&compositor, 0), [[0, 0, 800, 32]]);
    client.say("parts strip 0,0,20,20,10");
    settle(&compositor, &mut client);
    let round = blurred(&compositor, 0);
    client.say("all strip 0");
    client.say("parts strip NaN,0,10,10,0 0,0,inf,10,3 10,10,5,5,0 0,0,20,20,1e30");
    settle(&compositor, &mut client);
    assert_eq!(blurred(&compositor, 0), round);
    client.say("many strip");
    settle(&compositor, &mut client);
    let rects = blurred(&compositor, 0);
    assert!((1000..10_000).contains(&rects.len()), "{}", rects.len());
    client.say("all strip 0");
    settle(&compositor, &mut client);
    assert_eq!(blurred(&compositor, 0), [[0, 0, 800, 32]]);
    assert!(client.finish());
    Ok(())
}

/// What a check reaches of a window.
struct Shown {
    scope: Owner,
    color: RwSignal<Color>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<String, Shown>> = RefCell::default();
    /// The step in which the strip grows.
    static GROWN: RefCell<Option<RwSignal<u8>>> = const { RefCell::new(None) };
}

/// The content of the window `name`.
fn content(name: &str) -> Element<Panel> {
    let color = RwSignal::new(Color::rgba(0, 0, 255, 128));
    let shown = Shown {
        scope: Owner::current().expect("a build has a scope"),
        color: color.clone(),
    };
    WINDOWS.with_borrow_mut(|all| all.insert(name.to_owned(), shown));
    let grown = RwSignal::new(0);
    if name == "strip" {
        GROWN.set(Some(grown.clone()));
    }
    let size = grown.clone();
    RenderEffect::new(move || {
        if size.get() > 0 {
            blur_all(&size.get().to_string());
        }
    });
    let whole = panel().background(move || {
        let color = color.get();
        let a = color.a - grown.get();
        Color { a, ..color }.into()
    });
    match name {
        "popup" => whole.width(px(116.0)).height(px(76.0)),
        "glass" => panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .child(whole.width(px(100.0)).height(px(50.0))),
        _ => whole.width(pct(100.0)).height(pct(100.0)),
    }
}

/// Grows the corners of the strip in five steps, each with another color.
fn grow(step: u8) {
    if step > 5 {
        return println!("grown");
    }
    GROWN.with_borrow(|grown| grown.as_ref().expect("the strip is built").set(step));
    timer::after(Duration::from_millis(30), move || grow(step + 1));
}

/// Runs `act` in the window `name`.
fn within(name: &str, act: impl FnOnce()) {
    let scope = WINDOWS.with_borrow(|all| all[name].scope.clone());
    scope.with(act);
}

/// Blurs the whole window whose code calls it, with corners of this `radius`.
fn blur_all(radius: &str) {
    let corners = Corners::all(radius.parse().expect("a radius"));
    window::set_background_blur(Some(BlurRegion::Window(corners)));
}

fn glass() -> WindowAttributes {
    let attributes = WindowAttributes::new().size(Size::new(300.0, 200.0));
    attributes.transparent(true).clear_color(Color::WHITE)
}

/// Opens the window `name`, which blurs from the start.
fn open(name: &str) {
    let attributes = WindowAttributes::new().size(Size::new(300.0, 200.0));
    let attributes = match name {
        "popup" => {
            let place = PopupPlace::new(Rect::new(0.0, 0.0, 20.0, 20.0));
            let role = SurfaceRole::Popup(place.shadow(SHADOW));
            attributes.role(role).clear_color(Color::TRANSPARENT)
        }
        "glass" => glass(),
        _ => attributes,
    };
    let own = name.to_owned();
    within("strip", || {
        window::open(attributes, move || {
            blur_all("8");
            content(&own)
        });
    });
}

/// Gives the window `name` the next of three colors, so that two changes that
/// share a picture still change it.
fn paint(name: &str) {
    WINDOWS.with_borrow(|all| {
        let color = &all[name].color;
        let next = match color.get().r {
            0 => Color::rgba(255, 0, 0, 128),
            255 => Color::rgba(128, 0, 0, 128),
            _ => Color::rgba(0, 0, 255, 128),
        };
        color.set(next);
    });
}

/// Does what `line` says, and returns whether it is known.
fn follow(line: &str) -> bool {
    let part = |text: &str| {
        let mut numbers = text.split(',').map(|one| one.parse().expect("a number"));
        let mut next = || numbers.next().expect("four edges and a radius");
        let edges = Rect::new(next(), next(), next(), next());
        (edges, Corners::all(next()))
    };
    let blur_parts = |parts| window::set_background_blur(Some(BlurRegion::Parts(parts)));
    let show = |name: &str, shows| within(name, || window::set_visible(shows));
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["open", name] => open(name),
        ["hide", name] => show(name, false),
        ["show", name] => show(name, true),
        ["paint", name] => paint(name),
        ["all", name, radius] => within(name, || blur_all(radius)),
        ["both", name, radius] => {
            paint(name);
            within(name, || blur_all(radius));
        }
        ["parts", name, ref parts @ ..] => {
            let parts = parts.iter().map(|text| part(text)).collect();
            within(name, || blur_parts(parts));
        }
        ["many", name] => {
            let stripe =
                |at: usize| Rect::new(0.0, (at % 2 * 2) as f32, 20.0, (at % 2 * 2 + 1) as f32);
            let parts = (0..100_000).map(|at| (stripe(at), Corners::ZERO));
            within(name, || blur_parts(parts.collect()));
        }
        ["grow"] => within("strip", || grow(1)),
        ["none"] => {}
        ["none", name] => within(name, || window::set_background_blur(None)),
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is the one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    if name == "blurs-first" || name == "blurs-framed" {
        let build = || {
            blur_all("8");
            content("glass")
        };
        let options = WindowOptions {
            window: glass(),
            client_frame: (name == "blurs-framed")
                .then(|| Rc::new(|content| window_frame(content).into_any()) as ClientFrame),
            ..WindowOptions::default()
        };
        return Some(exit(run_with(options, build, |_| listen_for(follow))));
    }
    if name != "blurs" {
        return None;
    }
    let build = || {
        RenderEffect::new(|| println!("blurs {}", window::supports(Capability::BackgroundBlur)));
        content("strip")
    };
    let options = strip().clear_color(Color::TRANSPARENT);
    Some(exit(run_with(options, build, |_| listen_for(follow))))
}
