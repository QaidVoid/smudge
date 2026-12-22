//! An embedded app draws what the headless harness draws.

#![cfg(feature = "embed")]

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge::core::geometry::PixelRect;
use smudge::core::input::{InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton};
use smudge::core::theme::ColorScheme;
use smudge::embed::{Embedded, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;
use smudge_test::Harness;

#[path = "../examples/counter/view.rs"]
mod counter;
#[path = "../examples/form/view.rs"]
mod form;
#[path = "../examples/scrolling/view.rs"]
mod scrolling;

const CLEAR: Color = form::CLEAR;

fn key(key: Key, text: Option<&str>) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: text.map(str::to_owned),
    })
}

fn typed(text: &str) -> InputEvent {
    key(Key::Character(text.to_owned()), Some(text))
}

fn press(x: f32, y: f32) -> [InputEvent; 3] {
    let position = Point { x, y };
    let (button, pointer) = (PointerButton::Primary, Pointer::MOUSE);
    [
        InputEvent::PointerMoved { position, pointer },
        InputEvent::PointerDown {
            position,
            button,
            pointer,
        },
        InputEvent::PointerUp {
            position,
            button,
            pointer,
        },
    ]
}

/// What one frame changed, and what the surface shows after it.
#[derive(PartialEq)]
struct Frame {
    damage: Vec<PixelRect>,
    pixels: Vec<u8>,
}

/// Runs an app without a window and collects a frame after each event, `step`
/// apart.
fn headless<E: IntoElement>(
    size: Size,
    scale: f32,
    step: Duration,
    build: impl FnOnce() -> E,
    events: &[InputEvent],
) -> Vec<Frame> {
    let mut harness = Harness::with_clear_color(size.width, size.height, scale, CLEAR, build);
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    let (width, height) = harness.app().surface_size();
    let mut frames = Vec::new();
    for event in events {
        harness.event(event.clone());
        let damage = harness.advance(step).damage;
        let rows = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let pixels = rows
            .flat_map(|(x, y)| harness.pixel(x, y).expect("the pixel is on the surface"))
            .collect();
        frames.push(Frame { damage, pixels });
    }
    frames
}

/// Does what [`headless`] does as a host, which keeps drawing into one buffer.
fn embedded<E: IntoElement + 'static>(
    size: Size,
    scale: f32,
    step: Duration,
    build: impl FnOnce() -> E + 'static,
    events: &[InputEvent],
) -> Vec<Frame> {
    let time = Rc::new(Cell::new(Instant::now()));
    let now = Rc::clone(&time);
    let attributes = WindowAttributes::new().size(size).clear_color(CLEAR);
    let mut app = Embedded::new(move || now.get(), [], attributes, build);
    app.with_app(|app| app.set_color_scheme(Some(ColorScheme::Dark)));
    let root = app.surfaces().next().expect("the app has a surface");
    app.configure(root, size, scale);
    let (width, height) = app.pixel_size(root).expect("the surface has a size");
    let mut pixels = vec![0; (width * height * 4) as usize];
    let mut frames = Vec::new();
    for event in events {
        app.handle_event(root, event.clone());
        time.set(time.get() + step);
        app.advance();
        let mut target = PixelTarget {
            pixels: &mut pixels,
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Abgr8888,
            age: u8::from(!frames.is_empty()),
        };
        let frame = app.render_cpu(root, &mut target).expect("the target fits");
        let (token, damage) = (frame.token, frame.damage.to_vec());
        assert_eq!(frame.written, damage);
        app.presented(token, Presentation::Shown);
        frames.push(Frame {
            damage,
            pixels: pixels.clone(),
        });
    }
    frames
}

/// Drives the same app both ways, one after the other, because two apps of one
/// thread run each other's effects.
fn compare<E: IntoElement + 'static>(
    size: Size,
    scale: f32,
    step: Duration,
    build: impl Fn() -> E + Clone + 'static,
    events: Vec<InputEvent>,
) {
    TextSystem::bundled_only().install();
    let mut all = vec![InputEvent::WindowFocus(true)];
    all.extend(events);
    let expected = headless(size, scale, step, build.clone(), &all);
    let frames = embedded(size, scale, step, build, &all);
    for (at, (frame, expected)) in frames.iter().zip(&expected).enumerate() {
        assert_eq!(frame.damage, expected.damage, "the damage of frame {at}");
        assert!(frame.pixels == expected.pixels, "the pixels of frame {at}");
    }
    let partial = frames[1..].iter().filter(|frame| !frame.damage.is_empty());
    assert!(partial.count() > 1, "the events changed something");
}

#[test]
fn the_counter_draws_the_same_embedded() {
    let events = [
        press(140.0, 40.0).to_vec(),
        vec![key(Key::Tab, None), key(Key::Enter, None)],
    ];
    compare(
        Size::new(280.0, 140.0),
        1.0,
        Duration::from_millis(16),
        counter::counter,
        events.concat(),
    );
}

#[test]
fn the_form_draws_the_same_embedded() {
    let events = [
        vec![key(Key::Tab, None), typed("S"), typed("m")],
        vec![key(Key::Tab, None), typed("a"), key(Key::Tab, None)],
        press(60.0, 330.0).to_vec(),
        press(60.0, 60.0).to_vec(),
    ];
    let build = || form::form(RwSignal::new(String::new()), RwSignal::new(String::new()));
    let blink = Duration::from_millis(270);
    compare(form::WINDOW_SIZE, 1.5, blink, build, events.concat());
}

#[test]
fn the_scroll_views_draw_the_same_embedded() {
    let wheel = InputEvent::Wheel {
        delta: Point { x: 0.0, y: 60.0 },
    };
    let events = [
        vec![key(Key::Tab, None), key(Key::Tab, None)],
        press(200.0, 250.0).to_vec(),
        vec![wheel; 4],
    ];
    compare(
        Size::new(720.0, 560.0),
        1.0,
        Duration::from_millis(16),
        scrolling::scrolling,
        events.concat(),
    );
}
