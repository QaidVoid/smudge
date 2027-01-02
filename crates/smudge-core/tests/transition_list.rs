//! Springs that a stylesheet gives to single properties, driven on the virtual
//! clock.

use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;

const FRAME: Duration = Duration::from_millis(16);
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A tile of 40 pixels with a border of 4 that turns from red on red to blue on
/// blue while the signal reads `true`, under `transition`.
fn tile(transition: &str) -> (Harness, RwSignal<bool>) {
    let on = RwSignal::new(false);
    let read = on.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .class("tile")
            .class_if("on", move || read.get())
    });
    let css = format!(
        ".tile {{ background: red; border: 4px solid red; transition: {transition}; }}
         .on {{ background: blue; border-color: blue; }}"
    );
    let sheet = Stylesheet::parse("tile.css", &css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    (harness, on)
}

/// Whether the fill and the border are on their way between the two colors, and
/// whether they have arrived, one frame after the switch.
fn after_a_frame(transition: &str) -> [&'static str; 2] {
    let (mut harness, on) = tile(transition);
    on.set(true);
    harness.frame();
    harness.advance(FRAME);
    harness.assert_matches_full_repaint();
    let seen = [(20, 20), (20, 1)].map(|(x, y)| {
        match harness.pixel(x, y).expect("inside of the surface") {
            RED => "waits",
            BLUE => "arrived",
            _ => "moves",
        }
    });
    harness.advance(Duration::from_secs(5));
    for (x, y) in [(20, 20), (20, 1)] {
        assert_eq!(harness.pixel(x, y), Some(BLUE), "{transition}");
    }
    seen
}

#[test]
fn a_property_moves_only_under_a_spring_that_covers_it() {
    for (transition, seen) in [
        ("spring(smooth)", ["moves", "moves"]),
        ("all spring(smooth)", ["moves", "moves"]),
        ("none", ["arrived", "arrived"]),
        ("background-color spring(smooth)", ["moves", "arrived"]),
        ("spring(smooth) border-color", ["arrived", "moves"]),
        ("spring(smooth), background none", ["arrived", "moves"]),
        ("background none, spring(smooth)", ["moves", "moves"]),
        ("opacity spring(smooth)", ["arrived", "arrived"]),
    ] {
        assert_eq!(after_a_frame(transition), seen, "{transition}");
    }
}

#[test]
fn each_property_follows_the_spring_of_its_own() {
    let (mut harness, on) = tile("background-color spring(smooth), border-color spring(2000 90 1)");
    on.set(true);
    harness.frame();
    for _ in 0..4 {
        harness.advance(FRAME);
    }
    let blue = |harness: &mut Harness, y| harness.pixel(20, y).expect("inside")[2];
    let (fill, border) = (blue(&mut harness, 20), blue(&mut harness, 1));
    assert!(fill > 0 && border > fill, "{fill} behind {border}");
}

#[test]
fn a_transition_in_code_covers_every_property() {
    let on = RwSignal::new(false);
    let read = on.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let read = read.clone();
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .class("tile")
            .background(move || {
                let [red, _, blue, _] = if read.get() { BLUE } else { RED };
                Color::rgb(red, 0, blue).into()
            })
            .transition(Spring::SMOOTH)
    });
    let sheet = Stylesheet::parse("tile.css", ".tile { transition: opacity spring(snappy); }");
    harness.app().add_stylesheet(sheet);
    harness.settle();
    on.set(true);
    harness.frame();
    harness.advance(FRAME);
    let shown = harness.pixel(20, 20).expect("inside of the surface");
    assert!(shown != RED && shown != BLUE, "{shown:?}");
}

#[test]
fn a_transition_that_cannot_work_is_reported() {
    for (value, said) in [
        ("width spring(smooth)", "expected a property that moves"),
        ("opacity", "expected none or spring(...)"),
        (
            "opacity color spring(smooth)",
            "one property and one spring",
        ),
        ("opacity spring(smooth) none", "one property and one spring"),
    ] {
        let sheet = Stylesheet::parse("bad.css", &format!(".tile {{ transition: {value}; }}"));
        let said_all = format!("{:?}", sheet.diagnostics());
        assert!(said_all.contains(said), "{value}: {said_all}");
    }
}
