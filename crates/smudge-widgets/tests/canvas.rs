//! The canvas: what it draws, where, and when it draws again.

use smudge_core::theme::ColorScheme;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::brush::{Extend, Gradient};
use smudge_core::element::show;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::image::Image;
use smudge_core::path::{Path, Stroke};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Length, px};
use smudge_core::theme::{ColorToken, ColorValue, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{FontFamily, FontWeight, GenericFamily, TextStyle, TextSystem};
use smudge_widgets::{CanvasExt, ScrollExt, canvas, column, scroll, stack};

/// One frame of a 60-hertz display.
const TICK: Duration = Duration::from_millis(16);

/// The color the tests draw with.
const INK: Color = Color::rgb(200, 30, 30);

/// Returns whether the pixel at `x`, `y` is the ink color.
fn inked(harness: &Harness, x: u32, y: u32) -> bool {
    harness.pixel(x, y) == Some([INK.r, INK.g, INK.b, 255])
}

#[test]
fn a_canvas_draws_in_its_own_coordinates_and_knows_its_size() {
    let mut harness = Harness::new(100.0, 80.0, 1.0, || {
        panel().padding(px(10.0)).child(
            canvas(|painter| {
                let size = painter.size();
                painter.fill_rect(
                    Rect::new(
                        size.width - 10.0,
                        size.height - 10.0,
                        size.width,
                        size.height,
                    ),
                    Corners::ZERO,
                    INK,
                );
            })
            .width(px(40.0))
            .height(px(30.0)),
        )
    });
    harness.frame();

    assert!(
        inked(&harness, 45, 35),
        "the bottom right corner of the canvas"
    );
    assert!(!inked(&harness, 39, 29), "and nothing above or left of it");
    assert!(!inked(&harness, 50, 40), "nor past the canvas");
}

#[test]
fn a_canvas_draws_again_when_a_signal_it_read_changes() {
    let at = RwSignal::new(20.0_f32);
    let runs = Rc::new(Cell::new(0u32));
    let (moved, counted) = (at.clone(), Rc::clone(&runs));
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let (moved, counted) = (moved.clone(), Rc::clone(&counted));
        panel().child(
            canvas(move |painter| {
                counted.set(counted.get() + 1);
                painter.fill(
                    &Path::circle(
                        Point {
                            x: moved.get(),
                            y: 30.0,
                        },
                        8.0,
                    ),
                    INK,
                );
            })
            .width(Length::Percent(100.0))
            .height(px(60.0)),
        )
    });
    harness.frame();
    assert!(inked(&harness, 20, 30), "the first frame draws it");
    harness.settle();
    let settled = runs.get();
    harness.frame();
    assert_eq!(runs.get(), settled, "an idle canvas draws nothing again");

    at.set(70.0);
    harness.frame();
    assert_eq!(runs.get(), settled + 1, "a change draws once");
    assert!(inked(&harness, 70, 30), "the circle moved");
    assert!(!inked(&harness, 20, 30), "and left nothing behind");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_moving_stroke_repaints_exactly_what_a_full_repaint_draws() {
    TextSystem::bundled_only().install();
    let angle = RwSignal::new(0.0_f32);
    let turned = angle.clone();
    let mut harness = Harness::new(120.0, 120.0, 1.5, move || {
        let turned = turned.clone();
        panel().child(
            canvas(move |painter| {
                let center = Point { x: 60.0, y: 60.0 };
                let angle = turned.get();
                let tip = Point {
                    x: center.x + 50.0 * angle.cos(),
                    y: center.y + 50.0 * angle.sin(),
                };
                painter.stroke(
                    &Path::line(center, tip),
                    Stroke::new(5.0, INK).with_cap(smudge_core::path::LineCap::Round),
                );
                painter.stroke(&Path::circle(center, 30.0), Stroke::new(1.5, Color::BLACK));
                painter.text("dial", Point { x: 4.0, y: 4.0 }, 12.0, Color::BLACK);
            })
            .width(px(120.0))
            .height(px(120.0)),
        )
    });
    harness.frame();
    for step in 1..12 {
        angle.set(step as f32 * 0.55);
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_path_repainted_in_part_matches_a_full_repaint() {
    let shown = RwSignal::new(false);
    let toggled = shown.clone();
    let mut harness = Harness::new(160.0, 120.0, 1.25, move || {
        let toggled = toggled.clone();
        stack()
            .width(px(160.0))
            .height(px(120.0))
            .child(canvas(|painter| {
                let size = painter.size();
                painter.stroke(
                    &Path::new().move_to(Point { x: 3.3, y: 7.1 }).cubic_to(
                        Point { x: 40.7, y: 140.0 },
                        Point { x: 120.2, y: -30.0 },
                        Point {
                            x: size.width - 2.9,
                            y: size.height - 5.4,
                        },
                    ),
                    Stroke::new(7.3, INK),
                );
                painter.fill(
                    &Path::circle(Point { x: 81.7, y: 59.3 }, 37.9),
                    Color::rgba(20, 90, 200, 140),
                );
            }))
            .child(
                panel()
                    .width(px(13.0))
                    .height(px(11.0))
                    .margin(px(51.0))
                    .background(move || {
                        smudge_core::theme::ColorValue::from(if toggled.get() {
                            Color::rgba(250, 200, 40, 120)
                        } else {
                            Color::TRANSPARENT
                        })
                    }),
            )
    });
    harness.frame();
    for _ in 0..4 {
        shown.update(|shown| *shown = !*shown);
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn gradients_repainted_in_part_match_a_full_repaint() {
    let shown = RwSignal::new(false);
    let toggled = shown.clone();
    let mut harness = Harness::new(160.0, 120.0, 1.25, move || {
        let toggled = toggled.clone();
        stack()
            .width(px(160.0))
            .height(px(120.0))
            .child(canvas(|painter| {
                let two = |gradient: Gradient| {
                    let stops = gradient.with_stop(0.0, INK);
                    stops.with_stop(0.8, Color::TRANSPARENT)
                };
                let (start, end) = (Point { x: 9.3, y: 60.1 }, Point { x: 150.0, y: 71.0 });
                let middle = Point { x: 60.7, y: 58.3 };
                let rings = two(Gradient::radial(middle, 13.0)).with_extend(Extend::Reflect);
                painter.fill(&Path::circle(middle, 37.9), rings);
                let trail = Stroke::new(6.0, two(Gradient::linear(end, start)));
                painter.stroke(&Path::line(start, end), trail.with_blur(8.0));
                let turn = Stroke::new(5.0, two(Gradient::conic(middle, 0.4)));
                painter.stroke(&Path::circle(middle, 29.0), turn);
            }))
            .child(
                panel()
                    .width(px(13.0))
                    .height(px(11.0))
                    .margin(px(51.0))
                    .background(move || {
                        smudge_core::theme::ColorValue::from(if toggled.get() {
                            Color::rgba(250, 200, 40, 120)
                        } else {
                            Color::TRANSPARENT
                        })
                    }),
            )
    });
    harness.frame();
    for _ in 0..4 {
        shown.update(|shown| *shown = !*shown);
        harness.frame();
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_gradient_counts_from_the_corner_of_the_canvas() {
    let mut harness = Harness::new(100.0, 40.0, 1.0, || {
        let ends = [0.0, 40.0].map(|x| Point { x, y: 0.0 });
        let hard = Gradient::linear(ends[0], ends[1])
            .with_stop(0.5, Color::TRANSPARENT)
            .with_stop(0.5, INK);
        let bar = Path::line(Point { x: 0.0, y: 10.0 }, Point { x: 40.0, y: 10.0 });
        let square = [(0.0, 0.0), (40.0, 0.0), (40.0, 5.0), (0.0, 5.0)];
        let square = Path::polygon(square.map(|(x, y)| Point { x, y }));
        let shown = canvas(move |painter| {
            painter.fill(&square, hard.clone());
            painter.stroke(&bar, Stroke::new(8.0, hard.clone()));
        });
        panel()
            .padding(px(20.0))
            .child(shown.width(px(40.0)).height(px(20.0)))
    });
    harness.frame();
    for (y, name) in [(22, "the fill"), (30, "the line")] {
        assert!(!inked(&harness, 38, y), "{name}");
        assert!(inked(&harness, 42, y), "{name}");
    }
}

#[test]
fn text_on_a_canvas_reports_its_size_and_draws_ink() {
    TextSystem::bundled_only().install();
    let measured = Rc::new(Cell::new(0.0_f32));
    let size = Rc::clone(&measured);
    let mut harness = Harness::new(120.0, 40.0, 1.0, move || {
        let size = Rc::clone(&size);
        panel().child(
            canvas(move |painter| {
                let drawn = painter.text("Grid", Point { x: 10.0, y: 6.0 }, 16.0, Color::BLACK);
                size.set(drawn.width);
            })
            .width(px(120.0))
            .height(px(40.0)),
        )
    });
    harness.frame();

    assert!(measured.get() > 20.0, "{}", measured.get());
    let ink = harness.ink_bounds().expect("the text drew");
    assert!(ink.x0 >= 10.0 && ink.y0 >= 6.0, "{ink:?}");
}

#[test]
fn a_canvas_draws_once_as_it_shows_and_once_per_resize() {
    let width = RwSignal::new(40.0_f32);
    let runs = Rc::new(Cell::new(0u32));
    let (sized, counted) = (width.clone(), Rc::clone(&runs));
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let counted = Rc::clone(&counted);
        let sized = sized.clone();
        panel().child(
            canvas(move |painter| {
                counted.set(counted.get() + 1);
                let size = painter.size();
                painter.fill_rect(
                    Rect::new(size.width - 4.0, 0.0, size.width, 4.0),
                    Corners::ZERO,
                    INK,
                );
            })
            .width(move || px(sized.get()))
            .height(px(20.0)),
        )
    });
    harness.settle();
    assert_eq!(runs.get(), 1, "showing draws once");
    assert!(inked(&harness, 38, 2));

    width.set(80.0);
    harness.frame();
    assert_eq!(
        harness.frame().nodes_painted,
        0,
        "the drawing a resize made is not painted twice"
    );
    harness.settle();
    assert_eq!(runs.get(), 2, "a resize draws once");
    assert!(inked(&harness, 78, 2), "at the new size");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_canvas_draws_again_in_the_colors_of_a_new_theme() {
    let mut harness = Harness::new(60.0, 40.0, 1.0, || {
        panel().child(
            canvas(|painter| {
                let color = painter.theme().color(ColorToken::ACCENT);
                painter.fill_rect(Rect::new(0.0, 0.0, 20.0, 20.0), Corners::ZERO, color);
            })
            .width(px(20.0))
            .height(px(20.0)),
        )
    });
    harness.settle();
    let accent = |theme: &Theme| {
        let color = theme.color(ColorToken::ACCENT);
        [color.r, color.g, color.b, 255]
    };
    assert_eq!(harness.pixel(10, 10), Some(accent(&Theme::light())));

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.settle();
    assert_eq!(harness.pixel(10, 10), Some(accent(&Theme::dark())));
    harness.assert_matches_full_repaint();
}

#[test]
fn a_canvas_that_asks_for_the_theme_only_later_draws_in_the_current_one() {
    let fancy = RwSignal::new(false);
    let read = fancy.clone();
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            canvas(move |painter| {
                let color = if read.get() {
                    painter.theme().color(ColorToken::ACCENT)
                } else {
                    INK
                };
                painter.fill_rect(Rect::new(0.0, 0.0, 20.0, 20.0), Corners::ZERO, color);
            })
            .width(px(20.0))
            .height(px(20.0)),
        )
    });
    harness.settle();
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.settle();

    fancy.set(true);
    harness.settle();
    let accent = Theme::dark().color(ColorToken::ACCENT);
    assert_eq!(
        harness.pixel(10, 10),
        Some([accent.r, accent.g, accent.b, 255])
    );
}

#[test]
fn a_drawing_past_the_canvas_stays_inside_it() {
    let width = RwSignal::new(60.0_f32);
    let sized = width.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let sized = sized.clone();
        panel().child(
            canvas(|painter| {
                painter.fill(&Path::circle(Point { x: 50.0, y: 20.0 }, 8.0), INK);
            })
            .width(move || px(sized.get()))
            .height(px(40.0)),
        )
    });
    harness.settle();
    assert!(
        inked(&harness, 50, 20),
        "the mark shows inside a wide canvas"
    );

    width.set(40.0);
    harness.settle();
    assert!(!inked(&harness, 50, 20), "and is cut off past a narrow one");
    assert!(!inked(&harness, 50, 45), "nothing spills below it either");
    harness.assert_matches_full_repaint();
}

/// A window with one animating canvas that records the time of every
/// drawing in `times`, shown while `shown` reads true and hidden while
/// `hidden` does.
fn animated(
    times: &Rc<Cell<Vec<f64>>>,
    shown: &RwSignal<bool>,
    hidden: &RwSignal<bool>,
) -> Harness {
    let (times, shown, hidden) = (Rc::clone(times), shown.clone(), hidden.clone());
    Harness::new(60.0, 40.0, 1.0, move || {
        let (times, hidden) = (Rc::clone(&times), hidden.clone());
        let shown = shown.clone();
        panel().child(show(
            move || shown.get(),
            move || {
                let (times, hidden) = (Rc::clone(&times), hidden.clone());
                canvas(move |painter| {
                    let mut seen = times.take();
                    seen.push(painter.now());
                    times.set(seen);
                    let x = (painter.now() * 100.0 % 40.0) as f32;
                    painter.fill_rect(Rect::new(x, 0.0, x + 10.0, 10.0), Corners::ZERO, INK);
                })
                .animate(true)
                .hidden(move || hidden.get())
                .width(px(50.0))
                .height(px(20.0))
            },
        ))
    })
}

/// Returns how many drawings `times` holds.
fn drawn(times: &Rc<Cell<Vec<f64>>>) -> usize {
    let seen = times.take();
    let count = seen.len();
    times.set(seen);
    count
}

#[test]
fn an_animating_canvas_draws_every_frame_at_the_frame_time_while_it_shows() {
    let times = Rc::new(Cell::new(Vec::new()));
    let (shown, hidden) = (RwSignal::new(true), RwSignal::new(false));
    let mut harness = animated(&times, &shown, &hidden);
    harness.frame();
    assert!(harness.app().is_animating(), "it asks for the next frame");

    let before = drawn(&times);
    harness.advance(TICK);
    harness.advance(TICK);
    let seen = times.take();
    assert_eq!(seen.len(), before + 2, "each frame draws once: {seen:?}");
    assert!(
        seen[seen.len() - 1] > seen[seen.len() - 2],
        "each at a later time: {seen:?}"
    );
    harness.assert_matches_full_repaint();

    hidden.set(true);
    harness.frame();
    assert!(
        !harness.app().is_animating(),
        "a hidden canvas asks for none"
    );
    let report = harness.advance(TICK);
    assert_eq!(report.nodes_painted, 0, "so time passing wakes nothing");

    hidden.set(false);
    harness.frame();
    assert!(harness.app().is_animating(), "showing it again resumes");

    shown.set(false);
    harness.frame();
    assert!(
        !harness.app().is_animating(),
        "an unmounted canvas asks for none"
    );
}

#[test]
fn reduced_motion_draws_an_animating_canvas_once_and_stops() {
    let times = Rc::new(Cell::new(Vec::new()));
    let (shown, hidden) = (RwSignal::new(true), RwSignal::new(false));
    let mut harness = animated(&times, &shown, &hidden);
    harness.frame();
    harness.advance(TICK);

    harness.app().set_reduced_motion(true);
    let before = drawn(&times);
    harness.advance(TICK);
    assert_eq!(drawn(&times), before + 1, "the flip draws one frame");
    assert!(!harness.app().is_animating(), "and asks for no more");
    let report = harness.advance(TICK);
    assert_eq!(report.nodes_painted, 0, "time passing wakes nothing");
    assert_eq!(drawn(&times), before + 1);

    harness.app().set_reduced_motion(false);
    harness.advance(TICK);
    assert!(harness.app().is_animating(), "full motion resumes it");
}

#[test]
fn a_canvas_draws_an_image_and_styled_text() {
    TextSystem::bundled_only().install();
    let mut pixels = Vec::new();
    for y in 0..8u8 {
        for x in 0..8u8 {
            pixels.extend_from_slice(&[
                x * 32,
                y * 32,
                160,
                if (x + y) % 2 == 0 { 255 } else { 128 },
            ]);
        }
    }
    let picture = Image::from_straight_rgba(8, 8, pixels).expect("the pixels fill 8 by 8");
    let mut harness = Harness::new(200.0, 80.0, 1.0, move || {
        let picture = picture.clone();
        panel().background(Color::WHITE).child(
            canvas(move |painter| {
                painter.image(&picture, Rect::new(8.0, 8.0, 40.0, 40.0), None);
                painter.image(
                    &picture,
                    Rect::new(48.0, 8.0, 80.0, 40.0),
                    Some(Color::rgb(30, 120, 220)),
                );
                let bold = TextStyle {
                    family: FontFamily::named("Noto Sans Mono"),
                    weight: FontWeight::BOLD,
                    size: 20.0,
                    color: ColorValue::Token(ColorToken::ACCENT),
                    ..TextStyle::default()
                };
                painter.text_styled("mono", Point { x: 90.0, y: 8.0 }, &bold);
                let sans = TextStyle {
                    weight: FontWeight::BOLD,
                    size: 14.0,
                    color: ColorValue::Literal(INK),
                    ..TextStyle::default()
                };
                painter.text_styled("Bold sans", Point { x: 8.0, y: 50.0 }, &sans);
            })
            .width(px(200.0))
            .height(px(80.0)),
        )
    });
    harness.settle();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn styled_text_in_a_theme_color_draws_again_under_a_new_theme() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(80.0, 40.0, 1.0, || {
        panel().child(
            canvas(|painter| {
                let style = TextStyle {
                    size: 24.0,
                    color: ColorValue::Token(ColorToken::ACCENT),
                    ..TextStyle::default()
                };
                let size = painter.text_styled("Accent", Point { x: 0.0, y: 0.0 }, &style);
                assert!(size.width > 40.0 && size.height > 24.0, "{size:?}");
            })
            .width(px(80.0))
            .height(px(40.0)),
        )
    });
    harness.settle();
    let before = harness.png();
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.settle();
    assert_ne!(before, harness.png(), "the text took the dark accent");
    harness.assert_matches_full_repaint();
}

#[test]
fn an_animating_canvas_scrolled_out_of_sight_stops_and_resumes_in_view() {
    let times = Rc::new(Cell::new(Vec::new()));
    let offset = RwSignal::new(0.0_f32);
    let (counted, scrolled) = (Rc::clone(&times), offset.clone());
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let counted = Rc::clone(&counted);
        scroll(
            column()
                .child(
                    canvas(move |painter| {
                        let mut seen = counted.take();
                        seen.push(painter.now());
                        counted.set(seen);
                        let x = (painter.now() * 100.0 % 40.0) as f32;
                        painter.fill_rect(Rect::new(x, 0.0, x + 10.0, 10.0), Corners::ZERO, INK);
                    })
                    .animate(true)
                    .width(px(50.0))
                    .height(px(20.0)),
                )
                .child(panel().height(px(200.0))),
        )
        .offset(scrolled.clone())
        .width(px(60.0))
        .height(px(40.0))
    });
    harness.frame();
    harness.advance(TICK);
    assert!(harness.app().is_animating(), "in view it animates");

    offset.set(100.0);
    harness.advance(TICK);
    harness.advance(TICK);
    assert!(
        !harness.app().is_animating(),
        "scrolled out of sight it asks for no frames"
    );
    let before = drawn(&times);
    harness.advance(TICK);
    harness.advance(TICK);
    assert_eq!(drawn(&times), before, "and its closure stops running");

    offset.set(0.0);
    harness.advance(TICK);
    assert!(drawn(&times) > before, "scrolled back it draws");
    assert!(harness.app().is_animating(), "and animates again");
    let back = drawn(&times);
    harness.advance(TICK);
    assert_eq!(drawn(&times), back + 1, "a frame at a time");
    harness.assert_matches_full_repaint();
}

#[test]
fn an_animating_canvas_in_view_keeps_animating_while_its_drawing_leaves_its_box() {
    let away = RwSignal::new(false);
    let read = away.clone();
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            canvas(move |painter| {
                let x = if read.get() { 200.0 } else { 10.0 };
                painter.fill_rect(Rect::new(x, 0.0, x + 10.0, 10.0), Corners::ZERO, INK);
            })
            .animate(true)
            .width(px(50.0))
            .height(px(20.0)),
        )
    });
    harness.frame();
    away.set(true);
    harness.advance(TICK);
    harness.advance(TICK);
    assert!(
        harness.app().is_animating(),
        "a canvas in view asks for frames whatever it draws"
    );
}

#[test]
fn a_still_canvas_reports_the_time_it_last_drew_at() {
    let times = Rc::new(Cell::new(Vec::new()));
    let color = RwSignal::new(INK);
    let (counted, read) = (Rc::clone(&times), color.clone());
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let (counted, read) = (Rc::clone(&counted), read.clone());
        panel().child(
            canvas(move |painter| {
                let mut seen = counted.take();
                seen.push(painter.now());
                counted.set(seen);
                painter.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Corners::ZERO, read.get());
            })
            .width(px(50.0))
            .height(px(20.0)),
        )
    });
    harness.frame();
    harness.advance(Duration::from_millis(500));
    color.set(Color::BLACK);
    harness.frame();
    let seen = times.take();
    assert_eq!(seen.len(), 2, "a change draws again: {seen:?}");
    assert_eq!(seen[0], seen[1], "at the time it first drew: {seen:?}");
}

#[test]
fn canvas_text_takes_a_font_registered_after_it_drew() {
    TextSystem::bundled_only().install();
    let measured = Rc::new(Cell::new(0.0_f32));
    let runs = Rc::new(Cell::new(0u32));
    let (size, count) = (Rc::clone(&measured), Rc::clone(&runs));
    let mut harness = Harness::new(200.0, 40.0, 1.0, move || {
        let (size, count) = (Rc::clone(&size), Rc::clone(&count));
        canvas(move |painter| {
            count.set(count.get() + 1);
            let drawn = painter.text("iiiiiiii", Point { x: 0.0, y: 0.0 }, 16.0, Color::BLACK);
            size.set(drawn.width);
        })
        .font_family(smudge_core::style::FontFamily::SansSerif)
        .width(px(200.0))
        .height(px(40.0))
    });
    harness.frame();
    let (before, drawn) = (measured.get(), runs.get());

    TextSystem::with(|system| {
        let families = system
            .register_font(include_bytes!(
                "../../smudge-text/assets/fonts/NotoSansMono-Regular.ttf"
            ))
            .expect("the font registers");
        system
            .prefer_family(GenericFamily::SansSerif, &families[0])
            .expect("the family is known");
    });

    assert!(harness.woken(), "a font change asks for a frame");
    harness.frame();
    assert!(runs.get() > drawn, "the closure draws again");
    assert!(
        measured.get() > before + 1.0,
        "narrow letters widen in the monospace font: {before} then {}",
        measured.get()
    );
}

#[test]
fn a_canvas_redraws_for_inherited_fonts_and_colors_only_when_it_uses_them() {
    use smudge_core::style::FontFamily;

    TextSystem::bundled_only().install();
    let family = RwSignal::new(FontFamily::SansSerif);
    let color = RwSignal::new(INK);
    let width = Rc::new(Cell::new(0.0));
    let calls = Rc::new(Cell::new(0));
    let idle = Rc::new(Cell::new(0));
    let (face, ink) = (family.clone(), color.clone());
    let (measured, drawn, unused) = (width.clone(), calls.clone(), idle.clone());
    let mut harness = Harness::new(200.0, 80.0, 1.0, move || {
        column()
            .font_family(move || face.get())
            .text_color(move || ink.get().into())
            .child(
                canvas(move |painter| {
                    drawn.set(drawn.get() + 1);
                    let drawn =
                        painter.text("iiiiiiii", Point { x: 0.0, y: 0.0 }, 16.0, painter.color());
                    measured.set(drawn.width);
                })
                .height(px(32.0)),
            )
            .child(canvas(move |_| unused.set(unused.get() + 1)).height(px(32.0)))
    });
    harness.frame();
    harness.settle();
    let narrow = width.get();
    assert!(narrow > 0.0);
    color.set(Color::BLACK);
    assert!(!harness.frame().layout_ran);
    assert_eq!(calls.get(), 2);
    let black = harness.png();
    family.set(FontFamily::Monospace);
    assert!(harness.frame().layout_ran);
    harness.settle();
    assert!(width.get() > narrow + 1.0);
    assert_ne!(harness.png(), black);
    assert_eq!(calls.get(), 3);
    assert_eq!(idle.get(), 1);
    harness.assert_matches_full_repaint();
}

const UNDEFINED_INK: ColorToken = ColorToken("undefined-canvas-ink");
const MAGENTA: Color = Color::rgb(255, 0, 255);

fn check_canvas_token(inherited: bool, cached: bool) {
    let color = RwSignal::new(if cached {
        ColorValue::from(MAGENTA)
    } else {
        ColorValue::from(UNDEFINED_INK)
    });
    let read = color.clone();
    let calls = Rc::new(Cell::new(0));
    let recorded = Rc::clone(&calls);
    let mut harness = Harness::new(32.0, 32.0, 1.0, move || {
        let view = canvas(move |p| {
            recorded.set(recorded.get() + 1);
            assert_eq!(
                recorded.get(),
                1,
                "a cached drawing does not need recording again"
            );
            p.fill_rect(Rect::new(0.0, 0.0, 32.0, 32.0), Corners::ZERO, p.color());
        })
        .width(px(32.0))
        .height(px(32.0));
        if inherited {
            panel().text_color(move || read.get()).child(view)
        } else {
            panel().child(view.text_color(move || read.get()))
        }
    });
    harness.frame();
    harness.settle();
    if cached {
        assert_eq!(harness.pixel(5, 5), Some([255, 0, 255, 255]));
        color.set(UNDEFINED_INK.into());
        assert!(!harness.frame().layout_ran);
    }
    assert_eq!(harness.pixel(5, 5), Some([255, 0, 255, 255]));
    assert_eq!(calls.get(), 1);
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "the theme defines no color token named \"undefined-canvas-ink\"")
)]
fn a_canvas_checks_its_own_text_token_when_painting() {
    check_canvas_token(false, false);
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "the theme defines no color token named \"undefined-canvas-ink\"")
)]
fn a_canvas_checks_the_inherited_text_token_when_painting() {
    check_canvas_token(true, false);
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "the theme defines no color token named \"undefined-canvas-ink\"")
)]
fn a_canvas_checks_the_inherited_text_token_even_for_identical_cached_ink() {
    check_canvas_token(true, true);
}

#[test]
fn a_canvas_can_ignore_an_undefined_text_token_until_it_uses_color() {
    let color = RwSignal::new(ColorValue::from(UNDEFINED_INK));
    let use_ink = RwSignal::new(false);
    let calls = Rc::new(Cell::new(0));
    let (read, enabled, count) = (color.clone(), use_ink.clone(), Rc::clone(&calls));
    let mut harness = Harness::new(32.0, 32.0, 1.0, move || {
        panel().text_color(move || read.get()).child(
            canvas(move |p| {
                count.set(count.get() + 1);
                let ink = if enabled.get() { p.color() } else { INK };
                p.fill_rect(Rect::new(0.0, 0.0, 32.0, 32.0), Corners::ZERO, ink);
            })
            .width(px(32.0))
            .height(px(32.0)),
        )
    });
    harness.frame();
    harness.settle();
    assert!(inked(&harness, 5, 5));
    color.set(Color::BLACK.into());
    assert!(!harness.frame().layout_ran);
    assert_eq!(calls.get(), 1);
    use_ink.set(true);
    assert!(!harness.frame().layout_ran);
    harness.settle();
    assert_eq!(harness.pixel(5, 5), Some([0, 0, 0, 255]));
    let active = calls.get();
    color.set(INK.into());
    assert!(!harness.frame().layout_ran);
    assert_eq!(calls.get(), active + 1);
    assert!(inked(&harness, 5, 5));
    harness.assert_matches_full_repaint();
}
