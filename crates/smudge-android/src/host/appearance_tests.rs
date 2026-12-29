use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::animation::Spring;
use smudge_core::app::App;
use smudge_core::element::IntoElement;
use smudge_core::geometry::Color;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, pct, px};
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::widget::panel;
use smudge_core::window;
use smudge_platform::WindowOptions;

use super::Appearance;
use crate::host::Host;
use crate::{run, wire};

const DARK: Appearance = Appearance {
    dark: true,
    contrast: false,
    reduced_motion: false,
    solid: false,
    accent: None,
};

const ACCENT: Color = Color::rgb(180, 60, 20);

/// What the app read, one entry for each time that something changed.
type Seen = Rc<RefCell<Vec<(ColorScheme, bool)>>>;

/// A phone with an app that notes what it reads and shows three colors of its
/// palette, of which the one of the window moves to a new value.
fn phone(configure: fn(&mut App)) -> (Host, Seen) {
    let seen = Seen::default();
    let noted = Rc::clone(&seen);
    let main = move || {
        let noted = Rc::clone(&noted);
        let view = move || {
            RenderEffect::new(move || {
                let now = (window::color_scheme(), window::reduced_motion());
                noted.borrow_mut().push(now);
            });
            let accent = panel()
                .width(px(20.0))
                .height(px(20.0))
                .background(ColorToken::ACCENT);
            let faded = panel()
                .width(px(20.0))
                .height(px(20.0))
                .background(ColorToken::WINDOW)
                .transition(Spring::SNAPPY);
            let border = panel()
                .width(px(20.0))
                .height(px(20.0))
                .background(ColorToken::BORDER);
            panel().child(accent).child(faded).child(border)
        };
        run::run_with(WindowOptions::default(), view, configure).expect("the options are sound");
    };
    let host = Host::new(main, |_| {}).expect("a pair of sockets");
    (host, seen)
}

fn show(host: &mut Host) {
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
}

fn asks(host: &Host, request: i32) -> bool {
    host.requests() & request != 0
}

/// Whether the last picture has a command with this color.
fn has(host: &Host, command: i32, color: Color) -> bool {
    let color = i32::from_be_bytes([color.a, color.r, color.g, color.b]);
    let encoder = host.canvas.encoder.borrow();
    let ints: Vec<i32> = encoder.ints().iter().map(|int| int.get()).collect();
    ints.windows(2).any(|pair| pair == [command, color])
}

#[test]
fn the_first_frame_has_the_look_that_was_told_before_the_app_started() {
    let (mut host, seen) = phone(|_| {});
    host.appearance(Appearance {
        reduced_motion: true,
        accent: Some(ACCENT),
        ..DARK
    });
    show(&mut host);
    assert!(asks(&host, wire::PICTURE));
    let window = Color::rgb(0x1e, 0x1e, 0x1e);
    assert!(has(&host, wire::CLEAR, window));
    assert!(
        has(&host, wire::RECT, window),
        "nothing fades in from light"
    );
    assert!(has(&host, wire::RECT, ACCENT));
    assert_eq!(seen.borrow().last(), Some(&(ColorScheme::Dark, true)));
}

#[test]
fn the_root_is_built_with_the_look_already_there() {
    let built = Rc::new(Cell::new(None));
    let noted = Rc::clone(&built);
    let main = move || {
        let noted = Rc::clone(&noted);
        let view = move || {
            noted.set(Some((window::color_scheme(), window::reduced_motion())));
            panel()
        };
        run::run_with(WindowOptions::default(), view, |_| {}).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.appearance(Appearance {
        reduced_motion: true,
        ..DARK
    });
    host.create(1, 200, 100, 2.0);
    assert_eq!(built.get(), Some((ColorScheme::Dark, true)));
}

#[test]
fn a_change_while_the_app_runs_takes_one_frame_and_the_same_values_none() {
    let (mut host, seen) = phone(|_| {});
    host.appearance(Appearance::default());
    show(&mut host);
    let before = seen.borrow().len();
    host.appearance(Appearance::default());
    assert!(!asks(&host, wire::FRAME));
    host.appearance(Appearance {
        reduced_motion: true,
        ..DARK
    });
    assert!(asks(&host, wire::FRAME));
    host.frame(1, 0);
    assert!(asks(&host, wire::PICTURE));
    assert!(has(&host, wire::CLEAR, Color::rgb(0x1e, 0x1e, 0x1e)));
    assert!(!asks(&host, wire::FRAME));
    assert!(seen.borrow().len() > before);
    assert_eq!(seen.borrow().last(), Some(&(ColorScheme::Dark, true)));
}

#[test]
fn more_contrast_changes_the_palette() {
    let (mut host, _) = phone(|_| {});
    show(&mut host);
    assert!(has(&host, wire::RECT, Color::rgb(0xcc, 0xcc, 0xcc)));
    host.appearance(Appearance {
        contrast: true,
        ..Appearance::default()
    });
    host.frame(1, 0);
    assert!(has(&host, wire::RECT, Color::rgb(0x62, 0x62, 0x62)));
}

#[test]
fn what_the_app_chose_for_itself_counts_more() {
    let (mut host, seen) = phone(|app| {
        app.set_color_scheme(Some(ColorScheme::Light));
        app.set_reduced_motion(false);
    });
    host.appearance(Appearance {
        reduced_motion: true,
        ..DARK
    });
    show(&mut host);
    assert!(has(&host, wire::CLEAR, Color::WHITE));
    assert_eq!(seen.borrow().last(), Some(&(ColorScheme::Light, false)));
}

#[test]
fn an_app_that_starts_again_has_the_look_too() {
    let (mut host, seen) = phone(|_| {});
    host.appearance(DARK);
    show(&mut host);
    host.stopped(1);
    host.destroyed(1, true);
    seen.borrow_mut().clear();
    host.create(2, 200, 100, 2.0);
    assert_eq!(seen.borrow().last(), Some(&(ColorScheme::Dark, false)));
}

/// Whether the last picture asks for dark icons at the top and at the bottom.
fn icons(host: &Host) -> [bool; 2] {
    assert!(asks(host, wire::PICTURE));
    [wire::DARK_ICONS, wire::DARK_ICONS_BELOW].map(|bar| asks(host, bar))
}

#[test]
fn the_icons_of_the_bars_follow_each_picture() {
    let (mut host, _) = phone(|_| {});
    show(&mut host);
    assert_eq!(icons(&host), [true; 2]);
    host.appearance(DARK);
    host.frame(1, 0);
    assert_eq!(icons(&host), [false; 2]);
}

/// Shows `view` on a phone of 100 by 200 logical pixels with bars of 24 and
/// 16, whose default color behind everything is white.
fn screen<E: IntoElement + 'static>(view: impl Fn() -> E + Clone + 'static) -> Host {
    let main = move || {
        run::run_with(WindowOptions::default(), view.clone(), |_| {}).expect("sound options");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    host.create(1, 200, 400, 2.0);
    host.insets(
        1,
        Edges {
            top: 48,
            right: 0,
            bottom: 32,
            left: 0,
        },
        0,
        false,
    );
    host.started(1);
    host.frame(1, 0);
    host
}

#[test]
fn a_dark_root_over_a_light_window_has_light_icons() {
    let host = screen(|| {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(Color::rgb(24, 26, 32))
    });
    assert_eq!(icons(&host), [false; 2]);
}

#[test]
fn a_header_counts_for_its_own_bar_also_when_something_else_changes() {
    let number = Rc::new(RefCell::new(None));
    let kept = Rc::clone(&number);
    let mut host = screen(move || {
        let width = RwSignal::new(10.0);
        kept.replace(Some(width.clone()));
        let header = panel()
            .width(pct(100.0))
            .height(px(60.0))
            .background(Color::rgb(24, 26, 32));
        let bar = panel()
            .width(move || px(width.get()))
            .height(px(10.0))
            .background(ColorToken::ACCENT);
        panel()
            .column()
            .width(pct(100.0))
            .height(pct(100.0))
            .child(header)
            .child(bar)
    });
    assert_eq!(icons(&host), [false, true]);
    let width = number.take().expect("the view was built");
    width.set(20.0);
    host.frame(1, 16_000_000);
    assert_eq!(icons(&host), [false, true]);
}
