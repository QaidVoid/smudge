//! How a background and a border join a live text color.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::{Element, Placement};
use smudge_core::geometry::{Color, Point};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::Harness;

const INSIDE: Point = Point { x: 20.0, y: 15.0 };
const OUTSIDE: Point = Point { x: 70.0, y: 15.0 };
const CURRENT: &str = ".fill { background: currentColor; border-color: currentColor; }";
const CLEAR: &str = ".fill { background: transparent; border-color: transparent; }";
const BLACK: &str = ".fill { background: black; border-color: black; }";

fn add(h: &mut Harness, css: &str) {
    let sheet = Stylesheet::parse("swatch.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    h.app().add_stylesheet(sheet);
}

fn swatch(css: &str) -> Harness {
    let mut h = Harness::new(80.0, 40.0, 1.0, || {
        panel().child(
            panel().class("mid").child(
                panel()
                    .class("fill")
                    .width(px(60.0))
                    .height(px(30.0))
                    .border(4.0)
                    .transition(Spring::SMOOTH),
            ),
        )
    });
    add(&mut h, css);
    h.frame();
    h
}

fn paints(h: &Harness) -> [[u8; 4]; 2] {
    [1, 20].map(|x| h.pixel(x, 15).expect("border and fill"))
}

#[test]
fn a_stationary_ink_springs_like_a_literal_even_when_reversing() {
    for (base, live, literal) in [
        (
            ".fill { color: red; }",
            "background: currentColor; border-color: currentColor;",
            "background: red; border-color: red;",
        ),
        (
            ":root { color: red; }",
            "background: currentColor; border-color: currentColor;",
            "background: red; border-color: red;",
        ),
        (
            ":root { color: red; transition: spring(smooth); --accent: currentColor; }
             :root:hover { color: blue; }
             .mid { --accent: red; color: var(--accent); }",
            "background: currentColor; border-color: currentColor;",
            "background: red; border-color: red;",
        ),
        (
            ":root { color: red; --accent: currentColor; }
             .fill { color: black; background: currentColor; border-color: currentColor; }",
            "color: var(--accent);",
            "color: red;",
        ),
    ] {
        let scene = |target| swatch(&format!("{BLACK} {base} .fill:hover {{ {target} }}"));
        let mut actual = scene(live);
        let mut reference = scene(literal);
        for (point, ms) in [
            (INSIDE, 0),
            (INSIDE, 48),
            (OUTSIDE, 16),
            (INSIDE, 0),
            (INSIDE, 32),
            (INSIDE, 1000),
            (OUTSIDE, 48),
        ] {
            for h in [&mut actual, &mut reference] {
                h.move_to(point);
                h.frame();
                h.advance(Duration::from_millis(ms));
            }
            assert_eq!(
                paints(&actual),
                paints(&reference),
                "{base} {point:?} +{ms}ms"
            );
        }
        actual.app().set_reduced_motion(true);
        actual.frame();
        assert_eq!(paints(&actual), [[0, 0, 0, 255]; 2]);
    }
}

#[test]
fn settled_paints_take_over_moving_local_or_inherited_ink_at_its_live_sample() {
    let inherited = ":root { color: red; transition: spring(smooth); --accent: currentColor; }
                     :root:hover { color: blue; }";
    for (source, rule) in [
        (".fill { color: red; } .fill:hover { color: blue; }", ""),
        (inherited, ""),
        (inherited, ".mid { color: var(--accent); }"),
        (
            inherited,
            ".mid { color: color-mix(in srgb,currentColor,white); }",
        ),
        (
            inherited,
            ".fill { color: color-mix(in srgb,currentColor,white); }",
        ),
        (
            inherited,
            ".mid { --raw: color-mix(in srgb,var(--accent),var(--accent));
                            color: color-mix(in srgb,var(--raw),var(--raw)); }",
        ),
        (
            inherited,
            ".mid { color: green; }
                     .fill { color: color-mix(in srgb,currentColor,var(--accent)); }",
        ),
    ] {
        let ink = format!("{source} {rule}");
        let mut actual = swatch(&format!("{ink} {BLACK}"));
        let mut reference = swatch(&format!("{ink} {CURRENT}"));
        for h in [&mut actual, &mut reference] {
            h.move_to(INSIDE);
            h.frame();
            h.advance(Duration::from_millis(48));
        }
        let [red, _, blue, _] = paints(&reference)[0];
        assert!(red > 0 && blue > 0, "ink is moving: {ink}");
        add(&mut actual, CURRENT);
        actual.frame();
        for ms in [0, 16, 32, 1000] {
            for h in [&mut actual, &mut reference] {
                h.advance(Duration::from_millis(ms));
            }
            assert_eq!(paints(&actual), paints(&reference), "{ink} +{ms}ms");
        }
    }
}

#[test]
fn the_fill_and_border_can_join_different_sources_on_the_same_frame() {
    let base = ":root { color: red; --accent: currentColor; transition: spring(smooth); }
                :root:hover { color: blue; }
                .fill { color: red; }";
    let mut h = swatch(&format!("{base} {BLACK}"));
    let mut reference = swatch(&format!(
        "{base} .fill {{ background: black; border-color: var(--accent); }}"
    ));
    for app in [&mut h, &mut reference] {
        app.move_to(INSIDE);
        app.frame();
        app.advance(Duration::from_millis(48));
    }
    add(
        &mut h,
        ".fill { background: currentColor; border-color: var(--accent); }",
    );
    add(&mut reference, ".fill { background: red; }");
    for ms in [0, 16, 32, 1000] {
        for app in [&mut h, &mut reference] {
            app.advance(Duration::from_millis(ms));
        }
        assert_eq!(paints(&h), paints(&reference), "+{ms}ms");
    }
    assert_eq!(paints(&h), [[0, 0, 255, 255], [255, 0, 0, 255]]);
}

#[test]
fn reversing_a_fade_keeps_the_departing_tint_when_the_new_ink_moves() {
    for ink in [
        "currentColor",
        "color-mix(in srgb,currentColor,currentColor)",
    ] {
        let reverse = |base, target| {
            let mut h = swatch(&format!(
                "{base} :root {{ color: red; }} .fill:hover {{ background: {ink}; border-color: {ink}; }}"
            ));
            h.move_to(INSIDE);
            h.frame();
            h.advance(Duration::from_secs(2));
            assert_eq!(paints(&h), [[255, 0, 0, 255]; 2]);
            h.move_to(OUTSIDE);
            add(&mut h, &format!(":root {{ color: #{target}; }}"));
            h.frame();
            h.advance(Duration::from_millis(16));
            let tail = paints(&h);
            assert_eq!(tail[1], [255, 5, 5, 255]);
            h.move_to(INSIDE);
            h.frame();
            assert_eq!(paints(&h), tail);
            h
        };
        for (start, end, blue) in [("0000ff", "0000fe", 254), ("0000fe", "0000ff", 255)] {
            let mut actual = reverse("", start);
            let mut explicit = reverse(CLEAR, start);
            let mut reference = reverse("", end);
            for h in [&mut actual, &mut explicit] {
                add(h, &format!(":root {{ color: #{end}; }}"));
            }
            for ms in [0, 16, 32, 100, 1000] {
                for h in [&mut actual, &mut explicit, &mut reference] {
                    h.advance(Duration::from_millis(ms));
                }
                assert_eq!(paints(&actual), paints(&reference), "{ink} +{ms}ms");
                assert_eq!(paints(&explicit), paints(&reference), "{ink} +{ms}ms");
            }
            assert_eq!(paints(&actual), [[0, 0, blue, 255]; 2]);
        }
    }
}

#[test]
fn a_clipped_host_joins_a_moving_token_but_springs_to_a_stationary_one() {
    let cover = |color| {
        let mut h = Harness::new(80.0, 40.0, 1.0, || {
            panel().child(
                panel().height(px(0.0)).clip(true).child(
                    panel()
                        .class("host")
                        .height(px(30.0))
                        .shrink(0.0)
                        .transition(Spring::SMOOTH)
                        .overlay(RwSignal::new(true), Placement::Cover, || {
                            panel().class("fill").border(4.0)
                        }),
                ),
            )
        });
        add(
            &mut h,
            &format!(
                ":root {{ color: red; --accent: currentColor; transition: spring(smooth); }}
                 .host {{ color: {color}; }} {CURRENT}"
            ),
        );
        h.frame();
        h
    };
    for moving in [false, true] {
        let mut actual = cover("black");
        let mut reference = cover(if moving { "var(--accent)" } else { "black" });
        if moving {
            for h in [&mut actual, &mut reference] {
                add(h, ":root { color: blue; }");
                h.frame();
                h.advance(Duration::from_millis(48));
            }
            let [red, _, blue, _] = paints(&reference)[0];
            assert!(red > 0 && blue > 0, "token is moving");
        } else {
            add(&mut reference, ".host { color: red; }");
            reference.frame();
        }
        add(&mut actual, ".host { color: var(--accent); }");
        actual.frame();
        for ms in [0, 16, 32, 1000] {
            for h in [&mut actual, &mut reference] {
                h.advance(Duration::from_millis(ms));
            }
            assert_eq!(
                paints(&actual),
                paints(&reference),
                "moving={moving} +{ms}ms"
            );
            actual.assert_matches_full_repaint();
        }
        let end = if moving {
            [0, 0, 255, 255]
        } else {
            [255, 0, 0, 255]
        };
        assert_eq!(paints(&actual), [end; 2]);
    }
}

fn contrast(color: &str) -> (Harness, Rc<Cell<Color>>) {
    struct Sample(Rc<Cell<Color>>);

    impl Widget for Sample {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            let ink = cx.text().color;
            assert_eq!(
                cx.style.text.color.map(|value| value.resolve(cx.theme)),
                Some(ink)
            );
            self.0.set(ink);
            Panel.paint(cx, out);
        }
    }

    let read = Rc::new(Cell::new(Color::BLACK));
    let sample = read.clone();
    let mut h = Harness::new(80.0, 40.0, 1.0, move || {
        panel().child(
            Element::new(Sample(sample))
                .class("fill")
                .width(px(60.0))
                .height(px(30.0)),
        )
    });
    add(
        &mut h,
        &format!(
            ".fill {{ color: {color}; transition: spring(smooth);
                      background: contrast-color(currentColor); }}
             .fill:hover {{ border-radius: 4px; }}"
        ),
    );
    h.frame();
    (h, read)
}

#[test]
fn transparent_ink_keeps_its_contrast_on_an_unrelated_repaint() {
    let expected = (Color::rgba(255, 255, 255, 0), Some([0, 0, 0, 255]));
    for reduced in [true, false] {
        let (mut h, ink) = contrast("#ffffff00");
        assert_eq!((ink.get(), h.pixel(20, 15)), expected);
        if reduced {
            h.app().set_reduced_motion(true);
        } else {
            h.move_to(INSIDE);
        }
        assert!(h.frame().nodes_painted > 0);
        assert_eq!((ink.get(), h.pixel(20, 15)), expected, "reduced={reduced}");
    }
}

#[test]
fn departing_transparent_ink_keeps_its_rgb_until_the_spring_moves() {
    let black = [0, 0, 0, 255];
    for (start, origin, target, tint, contrast_pixel) in [
        (
            "#ffffff00",
            Color::rgba(255, 255, 255, 0),
            "white",
            Color::WHITE,
            black,
        ),
        (
            "#feed4200",
            Color::rgba(254, 237, 66, 0),
            "blue",
            Color::rgb(0, 0, 255),
            [255; 4],
        ),
    ] {
        let (mut h, ink) = contrast(start);
        assert_eq!((ink.get(), h.pixel(20, 15)), (origin, Some(black)));
        add(&mut h, &format!(".fill {{ color: {target}; }}"));
        for _ in 0..2 {
            assert!(h.frame().nodes_painted > 0);
            assert_eq!((ink.get(), h.pixel(20, 15)), (origin, Some(black)));
        }
        for (ms, a) in [(1, 0), (15, 5), (2000, 255)] {
            h.advance(Duration::from_millis(ms));
            assert_eq!(
                (ink.get(), h.pixel(20, 15)),
                (Color { a, ..tint }, Some(contrast_pixel))
            );
        }
    }
}

#[test]
fn overshooting_transparent_ink_keeps_its_contrast_across_zero_alpha() {
    for (start, target, tint, pixel) in [
        ("white", "#ffffff00", Color::WHITE, [0, 0, 0, 255]),
        ("blue", "#feed4200", Color::rgb(0, 0, 255), [255; 4]),
    ] {
        let (mut h, ink) = contrast(start);
        add(
            &mut h,
            &format!(".fill {{ color: {target}; transition: spring(bouncy); }}"),
        );
        h.frame();
        for (ms, a) in [(160, 0), (160, 16), (176, 0)] {
            h.advance(Duration::from_millis(ms));
            assert!(h.app().is_animating());
            assert_eq!(
                (ink.get(), h.pixel(20, 15)),
                (Color { a, ..tint }, Some(pixel))
            );
        }
        h.advance(Duration::from_secs(3));
        assert_eq!(h.pixel(20, 15), Some([0, 0, 0, 255]));
        assert!(!h.app().is_animating());
    }
}

#[test]
fn overshooting_opaque_ink_does_not_brighten_it_or_flip_its_contrast() {
    let (mut h, ink) = contrast("#70707000");
    add(
        &mut h,
        ".fill { color: #707070ff; transition: spring(bouncy); }",
    );
    h.frame();
    for (ms, a) in [(160, 255), (160, 239), (176, 255)] {
        h.advance(Duration::from_millis(ms));
        assert_eq!(
            (ink.get(), h.pixel(20, 15)),
            (Color::rgba(112, 112, 112, a), Some([255; 4]))
        );
    }
}

#[test]
fn a_fade_uses_premultiplied_ink_until_arrival_at_the_transparent_target() {
    for reduced in [false, true] {
        let (mut h, ink) = contrast("blue");
        add(&mut h, ".fill { color: #feed4200; }");
        h.frame();
        h.advance(Duration::from_millis(48));
        let fading = ink.get();
        assert!(fading.a > 0 && fading.a < 255);
        assert_eq!(fading, Color::rgba(0, 0, 255, fading.a));
        assert_eq!(h.pixel(20, 15), Some([255; 4]));
        if reduced {
            h.app().set_reduced_motion(true);
            h.frame();
        } else {
            h.advance(Duration::from_secs(2));
        }
        assert_eq!(
            (ink.get(), h.pixel(20, 15)),
            (Color::rgba(254, 237, 66, 0), Some([0, 0, 0, 255]))
        );
        assert!(!h.app().is_animating());
    }
}

#[test]
fn a_settled_transparent_paint_joins_live_ink_like_an_absent_paint() {
    for ink in [
        "currentColor",
        "color-mix(in srgb,currentColor,currentColor)",
    ] {
        for moving in [false, true] {
            let color = RwSignal::new(Color::rgb(255, 0, 0));
            let scene = |base| {
                let tint = color.clone();
                let mut h = Harness::new(80.0, 40.0, 1.0, move || {
                    let mut root = panel().text_color(move || tint.get().into());
                    if moving {
                        root = root.transition(Spring::SMOOTH);
                    }
                    root.child(
                        panel()
                            .class("fill")
                            .width(px(60.0))
                            .height(px(30.0))
                            .border(4.0)
                            .transition(Spring::SMOOTH),
                    )
                });
                add(
                    &mut h,
                    &format!("{base} .fill:hover {{ background: {ink}; border-color: {ink}; }}"),
                );
                h.frame();
                h
            };
            let mut explicit = scene(CLEAR);
            let mut omitted = scene("");
            let darker = Color::rgb(128, 0, 0);
            if moving {
                color.set(darker);
            }
            for h in [&mut explicit, &mut omitted] {
                h.frame();
                h.advance(Duration::from_millis(48));
                h.move_to(INSIDE);
                h.frame();
                assert_eq!(paints(h), [[255; 4]; 2], "{ink} moving={moving}");
            }
            if !moving {
                color.set(darker);
            }
            for ms in [0, 48, 100, 1000] {
                for h in [&mut explicit, &mut omitted] {
                    h.advance(Duration::from_millis(ms));
                }
                assert_eq!(
                    paints(&explicit),
                    paints(&omitted),
                    "{ink} moving={moving} +{ms}ms"
                );
            }
            assert_eq!(paints(&explicit), [[128, 0, 0, 255]; 2]);
        }
    }
}
