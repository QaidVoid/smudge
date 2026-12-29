//! TeX math in a markdown view: off by default, its source until an image
//! is ready, and the app's images inline and as a display, driven through
//! the headless harness with the bundled fonts.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::TOOLTIP_DELAY;
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Key, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::semantics::Role;
use smudge_core::style::{pct, px};
use smudge_image::load_image_bytes;
use smudge_markdown::{MarkdownOptions, MarkdownSource, MathImage, MathStyle, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// An 80 by 40 picture the resolvers render every formula to.
const FORMULA: &[u8] = include_bytes!("fixtures/wide.png");

/// The width of the window.
const WIDTH: f32 = 400.0;

/// A harness showing `text` with `options`, with a memory clipboard, and
/// the channel the image loads wake.
fn view_of(text: &str, options: MarkdownOptions) -> (Harness, MemoryClipboard, Receiver<()>) {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(text);
    let mut harness = Harness::new(WIDTH, 300.0, 1.0, move || {
        markdown(&source, options.clone())
            .width(pct(100.0))
            .height(px(300.0))
    });
    let (wake, ready) = mpsc::channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    (harness, clipboard, ready)
}

/// Options whose resolver renders every formula to [`FORMULA`], `depth`
/// below its baseline.
fn rendered(depth: f32) -> MarkdownOptions {
    MarkdownOptions::default().math(move |_, _| {
        Some(MathImage {
            image: load_image_bytes(FORMULA),
            depth,
        })
    })
}

/// Frames until the frame paints an image, and returns its rectangles.
fn wait_for_images(harness: &mut Harness, ready: &Receiver<()>) -> Vec<Rect> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        harness.settle();
        let images = images(harness);
        if !images.is_empty() {
            return images;
        }
        ready
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .expect("the formula loads");
        harness.frame();
    }
}

/// The rectangle of every image the frame paints.
fn images(harness: &mut Harness) -> Vec<Rect> {
    let frame = harness.app().frame();
    frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Image { rect, .. }) => Some(*rect),
            _ => None,
        })
        .collect()
}

/// The baseline of the first glyph the frame paints, and how many fonts
/// its glyph runs use.
fn glyphs(harness: &mut Harness) -> (f32, usize) {
    let frame = harness.app().frame();
    let mut fonts = Vec::new();
    let mut baseline = None;
    for item in frame.list.items() {
        if let DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) = item {
            baseline = baseline.or(run.glyphs.first().map(|glyph| origin.y + glyph.y));
            if !fonts.contains(&run.font) {
                fonts.push(run.font.clone());
            }
        }
    }
    (baseline.expect("the text paints glyphs"), fonts.len())
}

/// The text of every label the view shows, in reading order.
fn texts(harness: &mut Harness) -> Vec<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::Label)
        .filter_map(|node| node.value)
        .collect()
}

/// Selects everything the view shows and copies it.
fn copy_all(harness: &mut Harness, clipboard: &mut MemoryClipboard) -> Option<String> {
    let label = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .expect("a paragraph shows");
    harness.click(Point {
        x: label.bounds.x0 + 1.0,
        y: (label.bounds.y0 + label.bounds.y1) / 2.0,
    });
    harness.frame();
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("a")), command);
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command);
    harness.frame();
    clipboard.get()
}

#[test]
fn without_math_dollar_signs_stay_text() {
    let text = "It costs $5 and $10, and $x$ stays.";
    let (mut harness, _, _) = view_of(&format!("{text}\n"), MarkdownOptions::default());
    assert_eq!(texts(&mut harness), [text]);
    let (_, fonts) = glyphs(&mut harness);
    assert_eq!(fonts, 1, "every dollar sign is prose");
}

#[test]
fn math_with_no_image_shows_its_source_as_code() {
    let text = "It costs $5 and $10, and $x$ stays.";
    let (mut harness, mut clipboard, _) = view_of(
        &format!("{text}\n"),
        MarkdownOptions::default().math(|_, _| None),
    );
    assert_eq!(texts(&mut harness), [text]);
    let (_, fonts) = glyphs(&mut harness);
    assert_eq!(fonts, 2, "the math sets its source in the code font");
    assert!(images(&mut harness).is_empty());
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some(text)
    );
}

#[test]
fn inline_math_shows_its_image_its_depth_below_the_baseline() {
    let (mut harness, mut clipboard, ready) = view_of("Area $x_1$ here.\n", rendered(10.0));
    let [image] = wait_for_images(&mut harness, &ready)[..] else {
        panic!("one formula paints");
    };
    assert!((image.width() - 80.0).abs() < 0.01 && (image.height() - 40.0).abs() < 0.01);
    let (baseline, _) = glyphs(&mut harness);
    assert!(
        (image.y1 - baseline - 10.0).abs() < 0.5,
        "the formula reaches its depth below the baseline: {image:?} at {baseline}"
    );
    assert_eq!(
        texts(&mut harness),
        ["Area $x_1$ here."],
        "a screen reader reads the source"
    );
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some("Area $x_1$ here.")
    );
}

#[test]
fn display_math_alone_shows_centered_and_reads_its_source() {
    let (mut harness, _, ready) = view_of("Before.\n\n$$\nx^2\n$$\n\nAfter.\n", {
        MarkdownOptions::default().math(|tex, style| {
            assert_eq!((tex, style), ("\nx^2\n", MathStyle::Display));
            Some(MathImage {
                image: load_image_bytes(FORMULA),
                depth: 0.0,
            })
        })
    });
    let [image] = wait_for_images(&mut harness, &ready)[..] else {
        panic!("one formula paints");
    };
    assert!(
        ((image.x0 + image.x1) / 2.0 - WIDTH / 2.0).abs() < 1.0,
        "the display sits in the middle of the column: {image:?}"
    );
    let formula = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Image)
        .expect("the display projects as an image");
    assert_eq!(formula.label.as_deref(), Some("$$\nx^2\n$$"));
}

/// Adds a link handler to `options` that records each destination.
fn recording(options: MarkdownOptions) -> (MarkdownOptions, Rc<RefCell<Vec<String>>>) {
    let followed = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&followed);
    let options =
        options.on_link(move |destination| record.borrow_mut().push(destination.to_owned()));
    (options, followed)
}

/// The text each link of the view covers, in reading order.
fn link_texts(harness: &mut Harness) -> Vec<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .flat_map(|node| {
            let value = node.value.unwrap_or_default();
            node.links
                .into_iter()
                .map(|range| value[range].to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A point inside the first line of the first label.
fn first_label(harness: &mut Harness) -> Point {
    let bounds = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .expect("a paragraph shows")
        .bounds;
    Point {
        x: bounds.x0 + 6.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn a_link_around_math_follows_a_click_and_enter_in_both_forms() {
    for (text, label) in [("[$x$](guide)\n", "$x$"), ("[$$x$$](guide)\n", "$$x$$")] {
        for loaded in [false, true] {
            let math = if loaded {
                rendered(4.0)
            } else {
                MarkdownOptions::default().math(|_, _| None)
            };
            let (options, followed) = recording(math);
            let (mut harness, mut clipboard, ready) = view_of(text, options);
            let at = if loaded {
                let image = wait_for_images(&mut harness, &ready)[0];
                Point {
                    x: (image.x0 + image.x1) / 2.0,
                    y: (image.y0 + image.y1) / 2.0,
                }
            } else {
                let bounds = harness
                    .app()
                    .semantics_nodes()
                    .into_iter()
                    .find(|node| node.value.as_deref() == Some(label))
                    .expect("the source shows")
                    .bounds;
                Point {
                    x: bounds.x0 + 6.0,
                    y: (bounds.y0 + bounds.y1) / 2.0,
                }
            };
            assert_eq!(link_texts(&mut harness), [label], "loaded: {loaded}");
            harness.click(at);
            harness.settle();
            assert_eq!(*followed.borrow(), ["guide"], "{label}, loaded: {loaded}");
            harness.press_key(Key::Tab);
            harness.settle();
            harness.press_key(Key::Enter);
            harness.settle();
            assert_eq!(
                *followed.borrow(),
                ["guide", "guide"],
                "{label}, loaded: {loaded}"
            );
            let command = Modifiers {
                control: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Modifiers::default()
            };
            harness.press_key_with(Key::Character(String::from("a")), command);
            harness.press_key_with(Key::Character(String::from("c")), command);
            assert_eq!(clipboard.get().as_deref(), Some(label));
        }
    }
}

#[test]
fn linked_display_math_stays_centered() {
    let (options, _) = recording(rendered(0.0));
    let (mut harness, _, ready) = view_of("[$$x$$](guide)\n", options);
    let image = wait_for_images(&mut harness, &ready)[0];
    assert!(
        ((image.x0 + image.x1) / 2.0 - WIDTH / 2.0).abs() < 1.0,
        "{image:?}"
    );
}

#[test]
fn math_in_a_link_without_a_handler_is_not_a_link() {
    let (mut harness, _, _) = view_of(
        "[$x$](guide)\n",
        MarkdownOptions::default()
            .math(|_, _| None)
            .link_hints(true),
    );
    assert!(link_texts(&mut harness).is_empty());
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(harness.app().focused_stop(), None);
}

#[test]
fn a_math_link_shows_its_destination_only_with_link_hints() {
    for loaded in [false, true] {
        for hints in [false, true] {
            let math = if loaded {
                rendered(4.0)
            } else {
                MarkdownOptions::default().math(|_, _| None)
            };
            let (options, _) = recording(math.link_hints(hints));
            let (mut harness, _, ready) = view_of("[$x$](guide)\n", options);
            let at = if loaded {
                let image = wait_for_images(&mut harness, &ready)[0];
                Point {
                    x: image.x0 + 6.0,
                    y: image.y0 + 6.0,
                }
            } else {
                first_label(&mut harness)
            };
            harness.move_to(at);
            harness.advance(TOOLTIP_DELAY + Duration::from_millis(10));
            harness.frame();
            let nodes = harness.app().semantics_nodes();
            let shown = nodes.iter().any(|node| node.role == Role::Tooltip);
            assert_eq!(shown, hints, "loaded: {loaded}");
            let destination = nodes.iter().any(|node| {
                node.value.as_deref() == Some("guide") || node.label.as_deref() == Some("guide")
            });
            assert_eq!(destination, hints, "loaded: {loaded}");
        }
    }
}

#[test]
fn a_label_of_text_and_math_is_one_link_and_neighbours_stay_apart() {
    for loaded in [false, true] {
        let math = if loaded {
            rendered(4.0)
        } else {
            MarkdownOptions::default().math(|_, _| None)
        };
        let (options, followed) = recording(math);
        let (mut harness, _, ready) = view_of("[see $x$ now](one)[$y$](two)[$z$](two)\n", options);
        if loaded {
            wait_for_images(&mut harness, &ready);
        }
        assert_eq!(link_texts(&mut harness), ["see $x$ now", "$y$", "$z$"]);
        let mut stops = Vec::new();
        for _ in 0..4 {
            harness.press_key(Key::Tab);
            harness.settle();
            stops.extend(harness.app().focused_stop().map(|(_, stop)| stop));
            harness.press_key(Key::Enter);
            harness.settle();
        }
        assert_eq!(stops, [0, 1, 2]);
        assert_eq!(*followed.borrow(), ["one", "two", "two"]);
    }
}

#[test]
fn a_footnote_beside_bracketed_math_opens_its_note() {
    let (options, followed) = recording(MarkdownOptions::default().math(|_, _| None));
    let (mut harness, _, _) = view_of("[$x$[^n]](guide)\n\n[^n]: Note.\n", options);
    assert_eq!(link_texts(&mut harness), ["\u{b9}", "^"]);
    harness.press_key(Key::Tab);
    harness.settle();
    harness.press_key(Key::Enter);
    harness.settle();
    assert!(followed.borrow().is_empty(), "the note takes the press");
}
