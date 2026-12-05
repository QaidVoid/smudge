//! TeX math in a markdown view: off by default, its source until an image
//! is ready, and the app's images inline and as a display, driven through
//! the headless harness with the bundled fonts.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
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
        if let DisplayItem::Op(PaintOp::Glyphs(run)) = item {
            baseline = baseline.or(run.glyphs.first().map(|glyph| glyph.y));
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
