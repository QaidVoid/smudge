//! Tests for an app that a host program drives.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use smudge_core::channel::channel;
use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{Element, IntoElement, Placement};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::input::{Handled, InputEvent, KeyEvent, Modifiers, Pointer, PointerButton};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::timer;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget, panel};
use smudge_core::window::{
    self, BlurRegion, Capability, Cursor, LayerAttributes, OpenUrlError, Output, OutputId,
    PopupPlace, PopupSide, ResizeEdge, SurfaceError, SurfaceId, SurfaceRole, SurfaceState,
    TiledEdges, WindowAttributes, WindowCommand, WindowHandle, WindowState,
};

use super::{
    BadTarget, EmbedError, Embedded, FrameToken, HostRequest, PixelFormat, PixelTarget,
    Presentation, key_from_keysym,
};

/// The logical size the surfaces of these tests have.
const SIZE: Size = Size {
    width: 40.0,
    height: 20.0,
};

thread_local! {
    /// How many surfaces of a test were cleaned up.
    static CLEANED: Cell<usize> = const { Cell::new(0) };
}

fn attributes() -> WindowAttributes {
    WindowAttributes::new().clear_color(Color::WHITE)
}

fn embed<E: IntoElement + 'static>(build: impl FnOnce() -> E + 'static) -> Embedded {
    Embedded::new(
        Instant::now,
        [Capability::SeveralWindows],
        attributes(),
        build,
    )
}

/// Creates an app whose clock is the returned cell.
fn clocked<E: IntoElement + 'static>(
    build: impl FnOnce() -> E + 'static,
) -> (Embedded, Rc<Cell<Instant>>) {
    let time = Rc::new(Cell::new(Instant::now()));
    let read = Rc::clone(&time);
    let app = Embedded::new(
        move || read.get(),
        [Capability::SeveralWindows],
        attributes(),
        build,
    );
    (app, time)
}

/// Returns the first surface of `app`, configured at `scale` with its requests
/// taken.
fn shown(app: &mut Embedded, scale: f32) -> SurfaceId {
    let root = app.surfaces().next().expect("the app has a surface");
    app.configure(root, SIZE, scale);
    app.take_requests();
    root
}

/// Draws a surface into `pixels`, which hold it at its size.
fn draw(app: &mut Embedded, surface: SurfaceId, pixels: &mut [u8], age: u8) -> Drawn {
    let (width, height) = app.pixel_size(surface).expect("the surface is configured");
    let frame = app
        .render_cpu(
            surface,
            &mut PixelTarget {
                pixels,
                width,
                height,
                stride: width * 4,
                format: PixelFormat::Xbgr8888,
                age,
            },
        )
        .expect("the target fits");
    Drawn {
        token: frame.token,
        damage: frame.damage.to_vec(),
        written: frame.written.to_vec(),
    }
}

struct Drawn {
    token: FrameToken,
    damage: Vec<PixelRect>,
    written: Vec<PixelRect>,
}

fn buffer(app: &Embedded, surface: SurfaceId) -> Vec<u8> {
    let (width, height) = app.pixel_size(surface).expect("the surface is configured");
    vec![0xcd; (width * height * 4) as usize]
}

/// Draws into a new buffer and shows the frame.
fn show(app: &mut Embedded, surface: SurfaceId) -> Vec<u8> {
    let mut pixels = buffer(app, surface);
    let drawn = draw(app, surface, &mut pixels, 0);
    app.presented(drawn.token, Presentation::Shown);
    pixels
}

fn whole(app: &Embedded, surface: SurfaceId) -> Vec<PixelRect> {
    let (width, height) = app.pixel_size(surface).expect("the surface is configured");
    vec![PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }]
}

/// Asserts that `pixels` show what a surface draws from nothing.
fn assert_full(app: &mut Embedded, surface: SurfaceId, pixels: &[u8]) {
    let mut expected = buffer(app, surface);
    let drawn = draw(app, surface, &mut expected, 0);
    app.presented(drawn.token, Presentation::Discarded);
    assert!(
        pixels == expected,
        "the buffer differs from a full repaint of its surface"
    );
}

fn click(app: &mut Embedded, surface: SurfaceId, position: Point) {
    let (pointer, button) = (Pointer::MOUSE, PointerButton::Primary);
    app.handle_event(surface, InputEvent::PointerMoved { position, pointer });
    for event in [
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
    ] {
        app.handle_event(surface, event);
    }
}

/// A box of its own color at the place `at`, which `on` turns black.
fn lamps(on: [RwSignal<bool>; 2]) -> impl IntoElement {
    on.into_iter().enumerate().fold(panel(), |lamps, (at, on)| {
        lamps.child(
            panel()
                .absolute()
                .inset(Edges {
                    left: px(4.0 + 20.0 * at as f32),
                    top: px(5.0),
                    right: Length::Auto,
                    bottom: Length::Auto,
                })
                .width(px(8.0))
                .height(px(6.0))
                .background(move || {
                    if on.get() {
                        Color::BLACK
                    } else {
                        Color::rgb(200, 90, 30)
                    }
                    .into()
                }),
        )
    })
}

fn switches() -> [RwSignal<bool>; 2] {
    [RwSignal::new(false), RwSignal::new(false)]
}

#[test]
fn a_surface_waits_for_a_size_and_then_draws() {
    let mut app = embed(panel);
    let root = app.surfaces().next().expect("the app has a surface");
    let [
        HostRequest::OpenSurface {
            surface, parent, ..
        },
    ] = &app.take_requests()[..]
    else {
        panic!("the first surface reaches the host");
    };
    assert_eq!((*surface, *parent), (root, None));
    assert_eq!(app.wants_advance(), None);
    assert!(!app.needs_render(root));
    let mut none = [];
    let refused = app.render_cpu(
        root,
        &mut PixelTarget {
            pixels: &mut none,
            width: 0,
            height: 0,
            stride: 0,
            format: PixelFormat::Xrgb8888,
            age: 0,
        },
    );
    assert_eq!(refused.err(), Some(EmbedError::NotConfigured));

    app.configure(root, SIZE, 1.5);
    assert_eq!(app.pixel_size(root), Some((60, 30)));
    assert!(app.needs_render(root));
    show(&mut app, root);
    assert!(!app.needs_render(root));
    assert_eq!(app.wants_advance(), None);
}

#[test]
fn a_first_surface_without_a_size_lets_the_host_sleep() {
    let on = switches();
    let build = on.clone();
    let mut app = embed(move || lamps(build));
    let bar = open(&mut app, panel).id();
    app.configure(bar, SIZE, 1.0);
    show(&mut app, bar);
    app.take_requests();
    on[0].set(true);
    app.advance();
    assert_eq!(app.wants_advance(), None);
}

#[test]
fn a_size_without_pixels_stops_a_surface_until_the_next_one() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    for (size, scale) in [
        (Size::new(0.0, 20.0), 1.0),
        (SIZE, 0.0),
        (SIZE, f32::NAN),
        (Size::new(f32::INFINITY, 20.0), 1.0),
        (Size::new(-4.0, 20.0), 1.0),
    ] {
        app.configure(root, size, scale);
        assert_eq!(app.pixel_size(root), None, "{size:?} at {scale}");
        app.configure(root, SIZE, 1.0);
        let mut pixels = buffer(&app, root);
        let drawn = draw(&mut app, root, &mut pixels, 1);
        assert_eq!(drawn.written, whole(&app, root));
        app.presented(drawn.token, Presentation::Shown);
    }
}

/// Opens a second window from inside `app` and returns its handle.
fn open<E: IntoElement + 'static>(
    app: &mut Embedded,
    build: impl FnOnce() -> E + 'static,
) -> WindowHandle {
    app.with_app(|_| window::open(attributes().title("Second"), build))
}

#[test]
fn a_second_surface_opens_scales_and_closes_through_the_host() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    let closed = Rc::new(Cell::new(0));
    let count = Rc::clone(&closed);
    let handle = open(&mut app, move || {
        Owner::on_cleanup(move || count.set(count.get() + 1));
        lamps(switches())
    });
    let second = handle.id();
    let [
        HostRequest::OpenSurface {
            surface,
            parent,
            attributes,
        },
    ] = &app.take_requests()[..]
    else {
        panic!("the second surface reaches the host");
    };
    assert_eq!((*surface, *parent), (second, Some(root)));
    assert_eq!(attributes.title, "Second");
    assert_eq!(app.pixel_size(second), None);
    assert!(!app.needs_render(second));
    assert_eq!(handle.state(), SurfaceState::Opening);

    app.configure(second, SIZE, 1.0);
    assert_eq!(handle.state(), SurfaceState::Open);
    let pixels = show(&mut app, second);
    assert_full(&mut app, second, &pixels);

    app.configure(second, SIZE, 2.0);
    let mut pixels = buffer(&app, second);
    let drawn = draw(&mut app, second, &mut pixels, 1);
    assert_eq!(drawn.damage, whole(&app, second));
    assert_eq!(drawn.written, whole(&app, second));

    app.close_surface(second);
    assert_eq!(handle.state(), SurfaceState::Closed);
    assert_eq!(closed.get(), 1);
    assert!(app.take_requests().is_empty(), "the host closed it itself");
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [root]);
    app.presented(drawn.token, Presentation::Shown);
    app.close_surface(second);
    assert_eq!(closed.get(), 1);
}

#[test]
fn a_surface_that_the_app_closes_reaches_the_host_once() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    let handle = open(&mut app, || panel().on_press(window::close));
    let second = handle.id();
    app.take_requests();
    app.configure(second, SIZE, 1.0);
    show(&mut app, second);
    click(&mut app, second, Point { x: 5.0, y: 5.0 });
    let requests = app.take_requests();
    assert!(
        matches!(requests[..], [HostRequest::CloseSurface(surface)] if surface == second),
        "one request in {}",
        requests.len()
    );
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [root]);

    let unheard = open(&mut app, panel);
    app.with_app(|_| unheard.close());
    assert!(app.take_requests().is_empty(), "nobody heard of it");
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [root]);
}

#[test]
fn a_refused_surface_fails_and_the_fallback_opens() {
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let cleaned = Rc::new(Cell::new(0));
    let count = Rc::clone(&cleaned);
    let handle = open(&mut app, move || {
        Owner::on_cleanup(move || count.set(count.get() + 1));
        panel()
    });
    let fallback = Rc::new(RefCell::new(None));
    let (watched, opened) = (handle.clone(), Rc::clone(&fallback));
    app.with_app(move |_| {
        RenderEffect::new(move || {
            if watched.state() == SurfaceState::Failed(SurfaceError::Refused) {
                *opened.borrow_mut() = Some(window::open(attributes(), panel));
            }
        });
    });
    app.take_requests();

    app.refuse_surface(handle.id(), SurfaceError::Refused);
    assert_eq!(handle.state(), SurfaceState::Failed(SurfaceError::Refused));
    assert_eq!(cleaned.get(), 1);
    let root = app.surfaces().next().expect("the first surface stays");
    show(&mut app, root);
    let fallback = fallback.borrow().clone().expect("the app opened another");
    let requests = app.take_requests();
    assert!(
        matches!(requests[..], [HostRequest::OpenSurface { surface, .. }] if surface == fallback.id())
    );
    app.configure(fallback.id(), SIZE, 1.0);
    assert_eq!(fallback.state(), SurfaceState::Open);
}

#[test]
fn a_host_without_room_for_windows_hears_of_none() {
    let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
    let tried = Rc::new(RefCell::new(None));
    let first = Rc::clone(&tried);
    let build = move || {
        *first.borrow_mut() = Some(window::open(attributes(), panel));
        panel()
    };
    let mut app = Embedded::new(Instant::now, [], attributes(), build);
    let early = tried.borrow().clone().expect("the build opens a window");
    let late = open(&mut app, panel);
    for handle in [early, late] {
        assert_eq!(handle.state(), SurfaceState::Failed(missing));
    }
    let own = app.open_surface(attributes(), || -> ((), Element<Panel>) {
        panic!("nothing is built for a surface nobody shows")
    });
    assert_eq!(own.err(), Some(missing));
    assert_eq!(app.take_requests().len(), 1, "only the first surface asks");
}

#[test]
fn the_first_build_reads_what_the_host_can_do() {
    let known = Rc::new(Cell::new(None));
    let read = Rc::clone(&known);
    let build = move || {
        read.set(Some(
            [Capability::DialogParent, Capability::SeveralWindows].map(window::supports),
        ));
        panel()
    };
    Embedded::new(
        Instant::now,
        [Capability::DialogParent],
        attributes(),
        build,
    );
    assert_eq!(known.get(), Some([true, false]));
}

#[test]
fn a_surface_of_the_host_s_own_takes_its_state_along() {
    let mut app = embed(panel);
    let opened = app.open_surface(attributes(), || {
        let on = switches();
        Owner::on_cleanup(|| CLEANED.set(CLEANED.get() + 1));
        (on.clone(), lamps(on))
    });
    let (bar, on) = opened.expect("the host shows several");
    assert_eq!(app.take_requests().len(), 1, "only the first surface asks");
    app.configure(bar.id(), SIZE, 1.0);
    let before = show(&mut app, bar.id());
    on[0].set(true);
    assert!(app.needs_render(bar.id()));
    assert_ne!(show(&mut app, bar.id()), before);
    app.close_surface(bar.id());
    assert_eq!(CLEANED.get(), 1);
    on[0].set(false);
    assert_eq!(app.wants_advance(), None);
}

#[test]
fn two_surfaces_repair_two_alternating_buffers_each() {
    let first = switches();
    let second = switches();
    let build = first.clone();
    let mut app = embed(move || lamps(build));
    let root = shown(&mut app, 1.25);
    let build = second.clone();
    let other = open(&mut app, move || lamps(build)).id();
    app.configure(other, SIZE, 2.0);
    let mut buffers = [root, other].map(|surface| [buffer(&app, surface), buffer(&app, surface)]);
    for step in 0..8 {
        first[step % 2].update(|on| *on = !*on);
        second[(step / 2) % 2].update(|on| *on = !*on);
        for (at, surface) in [root, other].into_iter().enumerate() {
            let pixels = &mut buffers[at][step % 2];
            let age = if step < 2 { 0 } else { 2 };
            let drawn = draw(&mut app, surface, pixels, age);
            if age == 2 {
                assert_ne!(drawn.written, whole(&app, surface), "step {step}");
            }
            app.presented(drawn.token, Presentation::Shown);
            let reference = [first.clone(), second.clone()][at].clone();
            let mut fresh = embed(move || lamps(reference));
            let scale = [1.25, 2.0][at];
            let fresh_root = shown(&mut fresh, scale);
            assert!(*pixels == show(&mut fresh, fresh_root), "step {step}");
        }
    }
}

#[test]
fn a_bad_target_is_left_alone_and_runs_no_frame() {
    let mut app = embed(|| lamps(switches()));
    let root = shown(&mut app, 1.0);
    let good = (40, 20, 160, 3200);
    for (width, height, stride, length) in [
        (40, 20, 160, 3199),
        (40, 20, 156, 3200),
        (40, 20, 162, 4000),
        (39, 20, 160, 3200),
        (20, 40, 160, 6400),
    ] {
        let mut pixels = vec![7; length];
        let result = app.render_cpu(
            root,
            &mut PixelTarget {
                pixels: &mut pixels,
                width,
                height,
                stride,
                format: PixelFormat::Argb8888,
                age: 0,
            },
        );
        assert!(matches!(result, Err(EmbedError::BadTarget(_))));
        assert!(pixels.iter().all(|&byte| byte == 7));
        assert!(app.needs_render(root), "the frame is still to come");
    }
    let mut pixels = vec![7; good.3];
    let result = app.render_cpu(
        root,
        &mut PixelTarget {
            pixels: &mut pixels[..100],
            width: good.0,
            height: good.1,
            stride: good.2,
            format: PixelFormat::Xrgb8888,
            age: 0,
        },
    );
    let reason = BadTarget::Length { needed: good.3 };
    assert_eq!(result.err(), Some(EmbedError::BadTarget(reason)));
}

#[test]
fn unknown_contents_and_a_changed_target_repaint_everything() {
    let on = switches();
    let build = on.clone();
    let mut app = embed(move || lamps(build));
    let root = shown(&mut app, 1.0);
    let mut pixels = show(&mut app, root);

    on[0].set(true);
    let drawn = draw(&mut app, root, &mut pixels, 0);
    assert_ne!(drawn.damage, whole(&app, root), "only a lamp changed");
    assert_eq!(drawn.written, whole(&app, root));
    app.presented(drawn.token, Presentation::Shown);

    app.target_changed(root);
    assert!(app.needs_render(root));
    let mut pixels = buffer(&app, root);
    let drawn = draw(&mut app, root, &mut pixels, 1);
    assert_eq!(drawn.damage, whole(&app, root));
    assert_eq!(drawn.written, whole(&app, root));
    app.presented(drawn.token, Presentation::Shown);
    assert_full(&mut app, root, &pixels);
}

#[test]
fn the_formats_order_the_channels_and_keep_the_padding() {
    let mut app = Embedded::new(
        Instant::now,
        [],
        attributes().clear_color(Color::rgba(255, 0, 0, 51)),
        panel,
    );
    let root = shown(&mut app, 1.0);
    for (format, pixel) in [
        (PixelFormat::Argb8888, [0, 0, 51, 51]),
        (PixelFormat::Abgr8888, [51, 0, 0, 51]),
    ] {
        let mut pixels = vec![9; 168 * 20];
        let token = app
            .render_cpu(
                root,
                &mut PixelTarget {
                    pixels: &mut pixels,
                    width: 40,
                    height: 20,
                    stride: 168,
                    format,
                    age: 0,
                },
            )
            .expect("the target fits")
            .token;
        app.presented(token, Presentation::Shown);
        assert_eq!(pixels[..4], pixel, "{format:?}");
        assert_eq!(pixels[160..168], [9; 8]);
        assert_eq!(pixels[168..172], pixel);
    }
}

#[test]
fn a_discarded_frame_is_part_of_the_next() {
    let on = switches();
    let build = on.clone();
    let mut app = embed(move || lamps(build));
    let root = shown(&mut app, 1.0);
    let mut one = show(&mut app, root);
    let mut two = buffer(&app, root);

    on[0].set(true);
    let dropped = draw(&mut app, root, &mut two, 0);
    app.presented(dropped.token, Presentation::Discarded);
    assert!(
        app.needs_render(root),
        "the screen still shows the old frame"
    );

    on[1].set(true);
    let drawn = draw(&mut app, root, &mut one, 1);
    assert_ne!(drawn.written, whole(&app, root));
    app.presented(drawn.token, Presentation::Shown);
    assert_full(&mut app, root, &one);
}

#[test]
fn a_frame_after_an_unreported_one_repaints_everything() {
    let on = switches();
    let build = on.clone();
    let mut app = embed(move || lamps(build));
    let root = shown(&mut app, 1.0);
    let mut pixels = show(&mut app, root);
    let first = draw(&mut app, root, &mut pixels, 1);
    assert!(first.written.is_empty(), "nothing changed");
    on[0].set(true);
    let second = draw(&mut app, root, &mut pixels, 1);
    assert_eq!(second.written, whole(&app, root));

    app.presented(first.token, Presentation::Shown);
    on[1].set(true);
    let third = draw(&mut app, root, &mut pixels, 1);
    assert_eq!(third.written, whole(&app, root), "the token was an old one");
    app.presented(third.token, Presentation::Shown);
}

#[test]
fn a_token_counts_for_its_own_surface_only() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    let other = open(&mut app, panel).id();
    app.configure(other, SIZE, 1.0);
    let mut pixels = buffer(&app, root);
    let mut second = buffer(&app, other);
    let drawn = draw(&mut app, root, &mut pixels, 0);
    let foreign = draw(&mut app, other, &mut second, 0);
    app.presented(foreign.token, Presentation::Shown);
    let again = draw(&mut app, root, &mut pixels, 1);
    assert_eq!(again.written, whole(&app, root), "the first was unreported");
    assert_ne!(drawn.token, foreign.token);
}

#[test]
fn focus_moves_between_surfaces_and_takes_the_keys_along() {
    let typed = Rc::new(RefCell::new(Vec::new()));
    let focused = Rc::new(RefCell::new(BTreeSet::new()));
    let field = |name: &'static str| {
        let (typed, focused) = (Rc::clone(&typed), Rc::clone(&focused));
        move || {
            RenderEffect::new(move || {
                if window::focused() {
                    focused.borrow_mut().insert(name);
                } else {
                    focused.borrow_mut().remove(name);
                }
            });
            panel().focusable().autofocus().on_key(move |event| {
                typed.borrow_mut().push((name, event.key.clone()));
                Handled::Yes
            })
        }
    };
    let mut app = embed(field("first"));
    let root = shown(&mut app, 1.0);
    let other = open(&mut app, field("second")).id();
    app.configure(other, SIZE, 1.0);
    show(&mut app, root);
    show(&mut app, other);
    assert!(focused.borrow().is_empty());
    let enter = key_from_keysym(0xff0d, None).expect("the keysym names a key");
    for (surface, name) in [(root, "first"), (other, "second"), (root, "first")] {
        app.set_focus(Some(surface));
        show(&mut app, root);
        show(&mut app, other);
        assert_eq!(*focused.borrow(), BTreeSet::from([name]));
        app.handle_event(
            surface,
            InputEvent::Key(KeyEvent {
                key: enter.clone(),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }),
        );
        assert_eq!(*typed.borrow(), [(name, enter.clone())]);
        typed.borrow_mut().clear();
    }
    app.handle_event(root, InputEvent::WindowFocus(false));
    show(&mut app, root);
    assert!(focused.borrow().is_empty());
}

#[cfg(feature = "a11y")]
#[test]
fn an_assistive_tool_focuses_and_clicks_through_the_host() {
    use accesskit::{Action, ActionRequest, Role, TreeId};

    let presses = RwSignal::new(0);
    let (count, shown_count) = (presses.clone(), presses.clone());
    let mut app = embed(move || {
        panel()
            .width(px(30.0))
            .height(px(10.0))
            .focusable()
            .role(smudge_core::semantics::Role::Button)
            .accessible_label(move || format!("Pressed {}", shown_count.get()))
            .on_press(move || count.update(|count| *count += 1))
    });
    let root = shown(&mut app, 1.0);
    app.set_focus(Some(root));
    assert!(app.accessibility(root).is_none(), "no frame ran yet");
    show(&mut app, root);
    let tree = app.accessibility(root).expect("the whole tree");
    assert!(tree.tree.is_some());
    assert!(app.accessibility(root).is_none(), "nothing changed since");
    let (button, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Button)
        .expect("the tree has the button");
    for action in [Action::Focus, Action::Click] {
        app.accessibility_action(
            root,
            ActionRequest {
                action,
                target_tree: TreeId::ROOT,
                target_node: *button,
                data: None,
            },
        );
    }
    assert_eq!(presses.get(), 1);
    while app.needs_render(root) {
        show(&mut app, root);
    }
    let update = app.accessibility(root).expect("the tree changed");
    assert_eq!(update.focus, *button);
    let mut nodes = update.nodes.iter();
    assert!(nodes.any(|(id, node)| id == button && node.label() == Some("Pressed 1")));
}

#[test]
fn an_advance_runs_a_timer_without_a_period_once() {
    for animated in [false, true] {
        let fired = Rc::new(Cell::new(0));
        let count = Rc::clone(&fired);
        let (mut app, time) = clocked(move || {
            timer::every(Duration::ZERO, move || count.set(count.get() + 1)).detach();
            panel()
        });
        if animated {
            app.driver.app.set_tick(|_| {});
        }
        let root = shown(&mut app, 1.0);
        show(&mut app, root);
        app.advance();
        for _ in 0..20 {
            time.set(time.get() + Duration::from_millis(30));
            let before = fired.get();
            app.advance();
            assert_eq!(fired.get() - before, 1, "animated {animated}");
        }
    }
}

#[test]
fn a_timer_fires_when_the_host_reaches_its_deadline() {
    let fired = Rc::new(Cell::new(0));
    let count = Rc::clone(&fired);
    let (mut app, time) = clocked(move || {
        timer::after(Duration::from_millis(100), move || {
            count.set(count.get() + 1)
        });
        panel()
    });
    let start = time.get();
    let woken = Arc::new(AtomicUsize::new(0));
    let wakes = Arc::clone(&woken);
    app.set_waker(move || {
        wakes.fetch_add(1, Ordering::Relaxed);
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    let due = start + Duration::from_millis(100);
    assert_eq!(app.wants_advance(), Some(due));
    time.set(start + Duration::from_millis(99));
    app.advance();
    assert_eq!((fired.get(), app.wants_advance()), (0, Some(due)));
    time.set(due);
    app.advance();
    assert_eq!((fired.get(), app.wants_advance()), (1, None));
    time.set(start);
    app.advance();
    time.set(due + Duration::from_secs(5));
    app.advance();
    assert_eq!((fired.get(), app.wants_advance()), (1, None));
    assert_eq!(woken.load(Ordering::Relaxed), 0);
}

#[test]
fn a_message_from_another_thread_wakes_the_host_once() {
    let heard = Rc::new(Cell::new(0));
    let sum = Rc::clone(&heard);
    let sender = Rc::new(RefCell::new(None));
    let given = Rc::clone(&sender);
    let mut app = embed(move || {
        *given.borrow_mut() = Some(channel(move |value: u32| sum.set(sum.get() + value)));
        panel()
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    let woken = Arc::new(AtomicUsize::new(0));
    let wakes = Arc::clone(&woken);
    app.set_waker(move || {
        wakes.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(app.wants_advance(), None);
    for round in 1..=2 {
        let sender = sender.borrow().clone().expect("the build made a sender");
        std::thread::spawn(move || {
            assert!(sender.send(1).is_ok() && sender.send(2).is_ok());
        })
        .join()
        .expect("the thread sends");
        assert_eq!(woken.load(Ordering::Relaxed), round);
        assert!(app.wants_advance().is_some());
        app.advance();
        assert_eq!(heard.get(), 3 * round as u32);
        assert_eq!(app.wants_advance(), None);
    }
}

#[test]
fn a_hidden_surface_keeps_its_frame_and_lets_the_host_sleep() {
    let on = switches();
    let build = on.clone();
    let mut app = embed(move || lamps(build));
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    app.set_visible(root, false);
    on[0].set(true);
    assert!(app.wants_advance().is_some(), "the effects wait");
    app.advance();
    assert_eq!(app.wants_advance(), None);
    assert!(!app.needs_render(root), "nobody sees it");
    app.set_visible(root, true);
    assert!(app.needs_render(root));
}

#[test]
fn the_look_of_a_window_and_its_commands_reach_the_host() {
    let title = RwSignal::new(String::from("One"));
    let bound = title.clone();
    let mut app = embed(move || {
        RenderEffect::new(move || window::set_title(bound.get()));
        panel()
            .cursor(Cursor::Pointer)
            .on_pointer_down(|_| window::start_move())
            .on_press(window::quit)
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    app.take_requests();
    title.set(String::from("Two"));
    show(&mut app, root);
    let requests = app.take_requests();
    assert!(
        matches!(&requests[..], [HostRequest::Title(surface, title)] if *surface == root && title == "Two")
    );
    click(&mut app, root, Point { x: 5.0, y: 5.0 });
    let requests = app.take_requests();
    assert!(matches!(
        requests[..],
        [
            HostRequest::Cursor(_, Cursor::Pointer),
            HostRequest::Window(_, WindowCommand::Move),
            ..
        ]
    ));
    app.with_app(|_| window::quit());
    let requests = app.take_requests();
    assert!(matches!(
        requests[..],
        [HostRequest::Window(surface, WindowCommand::Quit)] if surface == root
    ));
    show(&mut app, root);
}

#[test]
fn the_host_hears_how_a_window_should_open_before_and_after_it_gave_a_size() {
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let scope = Rc::new(RefCell::new(None));
    let own = Rc::clone(&scope);
    let second = open(&mut app, move || {
        own.replace(Owner::current());
        window::set_size(SIZE);
        window::set_resizable(false);
        panel()
    })
    .id();
    app.advance();
    let requests = app.take_requests();
    assert!(matches!(
        requests[..],
        [
            HostRequest::OpenSurface { surface: opened, .. },
            HostRequest::Window(first, WindowCommand::SetSize(SIZE)),
            HostRequest::Window(then, WindowCommand::SetResizable(false)),
        ] if [opened, first, then] == [second; 3]
    ));
    app.configure(second, SIZE, 1.0);
    let scope = scope.take().expect("a build has a scope");
    let inside = |app: &mut Embedded, act: fn()| app.with_app(|_| scope.with(act));
    inside(&mut app, || assert!(!window::resizable()));
    inside(&mut app, || window::set_resizable(true));
    let requests = app.take_requests();
    assert!(matches!(
        requests[..],
        [HostRequest::Window(surface, WindowCommand::SetResizable(true))] if surface == second
    ));
    inside(&mut app, || assert!(!window::resizable()));
    app.set_window_state(second, WindowState::default());
    inside(&mut app, || assert!(window::resizable()));
}

#[test]
fn the_host_hears_once_where_a_window_takes_clicks() {
    let capabilities = [Capability::SeveralWindows, Capability::InputRegion];
    let mut app = Embedded::new(Instant::now, capabilities, attributes(), panel);
    shown(&mut app, 1.0);
    let second = open(&mut app, || {
        window::set_input_region(Some(Vec::new()));
        panel()
    })
    .id();
    app.advance();
    app.configure(second, SIZE, 1.0);
    let heard = |one: &HostRequest| {
        matches!(one, HostRequest::Window(surface, WindowCommand::SetInputRegion(Some(parts)))
            if *surface == second && parts.is_empty())
    };
    assert_eq!(
        app.take_requests().iter().filter(|one| heard(one)).count(),
        1
    );
}

#[test]
fn the_host_hears_of_a_blur_that_it_does_not_name() {
    let mut app = Embedded::new(
        Instant::now,
        [Capability::SeveralWindows],
        attributes(),
        panel,
    );
    shown(&mut app, 1.0);
    let radius = RwSignal::new(8.0);
    let scope = Rc::new(RefCell::new(None));
    let inner = Rc::clone(&scope);
    let followed = radius.clone();
    let second = open(&mut app, move || {
        inner.replace(Owner::current());
        RenderEffect::new(move || {
            let corners = Corners::all(followed.get());
            window::request_attention();
            window::set_background_blur(None);
            window::set_background_blur(Some(BlurRegion::Window(corners)));
            window::request_attention();
        });
        panel()
    })
    .id();
    app.advance();
    app.configure(second, SIZE, 1.0);
    let blurs = |app: &mut Embedded| {
        let requests = app.take_requests().into_iter();
        let each = requests.filter_map(|one| match one {
            HostRequest::Window(surface, WindowCommand::SetBackgroundBlur(region)) => {
                assert_eq!(surface, second);
                Some(region)
            }
            _ => None,
        });
        each.collect::<Vec<_>>()
    };
    let whole = |radius| BlurRegion::Window(Corners::all(radius));
    assert_eq!(blurs(&mut app).last(), Some(&Some(whole(8.0))));
    show(&mut app, second);
    app.take_requests();

    radius.set(4.0);
    let mut pixels = buffer(&app, second);
    let drawn = draw(&mut app, second, &mut pixels, 0);
    let asked = app.take_requests().into_iter().filter_map(|one| match one {
        HostRequest::Window(surface, command) if surface == second => Some(command),
        _ => None,
    });
    let expected = [
        WindowCommand::SetBackgroundBlur(Some(whole(4.0))),
        WindowCommand::RequestAttention,
        WindowCommand::RequestAttention,
    ];
    assert_eq!(
        asked.collect::<Vec<_>>(),
        expected,
        "it belongs to the frame"
    );
    app.presented(drawn.token, Presentation::Shown);
    show(&mut app, second);
    assert_eq!(blurs(&mut app), [], "the host hears of it once");

    let scope = scope.take().expect("a build has a scope");
    app.with_app(|_| scope.with(|| window::set_background_blur(None)));
    assert_eq!(blurs(&mut app), [None]);
}

#[test]
fn a_transparent_window_has_its_clear_color_where_nothing_shows_through() {
    const WHITE: [u8; 4] = [255; 4];
    let layer = || attributes().layer(LayerAttributes::new());
    let shows = |capabilities: &[Capability], attributes: WindowAttributes| {
        let known = capabilities
            .iter()
            .copied()
            .chain([Capability::SeveralWindows, Capability::LayerShell]);
        let transparent = attributes.transparent(true);
        let mut app = Embedded::new(Instant::now, known, transparent.clone(), panel);
        let first = shown(&mut app, 1.0);
        let opened = app.with_app(|app| app.open_surface(transparent, panel));
        app.configure(opened.id(), SIZE, 1.0);
        [first, opened.id()].map(|surface| {
            let (width, height) = app.pixel_size(surface).expect("a size");
            let mut pixels = buffer(&app, surface);
            let mut target = PixelTarget {
                pixels: &mut pixels,
                width,
                height,
                stride: width * 4,
                format: PixelFormat::Argb8888,
                age: 0,
            };
            app.render_cpu(surface, &mut target)
                .expect("the target fits");
            pixels.as_chunks::<4>().0[0]
        })
    };
    assert_eq!(shows(&[], attributes()), [WHITE; 2]);
    assert_eq!(
        shows(&[Capability::Transparency], attributes()),
        [[0; 4]; 2]
    );
    assert_eq!(shows(&[Capability::Transparency], layer()), [WHITE; 2]);
}

#[test]
fn a_frame_that_closes_its_own_surface_draws_nothing_to_show() {
    let closes = RwSignal::new(false);
    let read = closes.clone();
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let second = open(&mut app, move || {
        RenderEffect::new(move || {
            if read.get() {
                window::close();
            }
        });
        panel()
    })
    .id();
    app.configure(second, SIZE, 1.0);
    show(&mut app, second);
    app.take_requests();
    closes.set(true);
    let mut pixels = buffer(&app, second);
    let result = app.render_cpu(
        second,
        &mut PixelTarget {
            pixels: &mut pixels,
            width: 40,
            height: 20,
            stride: 160,
            format: PixelFormat::Xrgb8888,
            age: 0,
        },
    );
    assert_eq!(result.err(), Some(EmbedError::NotConfigured));
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::CloseSurface(_)]
    ));
}

#[test]
fn the_clipboard_of_the_host_replaces_the_app_s_own() {
    let mut app = embed(panel);
    let mut clipboard = MemoryClipboard::default();
    Clipboard::set(&mut clipboard, "from outside".to_owned());
    app.set_clipboard(Box::new(clipboard));
    let read =
        app.with_app(|_| smudge_core::clipboard::with(|clipboard| clipboard.get()).flatten());
    assert_eq!(read.as_deref(), Some("from outside"));
}

#[test]
fn an_app_without_a_clipboard_of_the_host_copies_and_pastes_in_memory() {
    let mut app = embed(panel);
    let mut with_clipboard = |act: &dyn Fn(&mut dyn Clipboard) -> Option<String>| {
        app.with_app(|_| smudge_core::clipboard::with(|clipboard| act(clipboard)).flatten())
    };
    assert_eq!(with_clipboard(&|clipboard| clipboard.get()), None);
    with_clipboard(&|clipboard| {
        clipboard.set("copied".to_owned());
        None
    });
    let pasted = with_clipboard(&|clipboard| clipboard.get());
    assert_eq!(pasted.as_deref(), Some("copied"));
}

#[test]
fn a_link_of_an_embedded_app_is_unavailable_and_the_screen_may_go_off() {
    let answers = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&answers);
    let asks = RwSignal::new(false);
    let asked = asks.clone();
    let mut app = embed(move || {
        let awake = Cell::new(None);
        RenderEffect::new(move || {
            awake.set(asked.get().then(window::inhibit_idle));
            if asked.get() {
                let heard = Rc::clone(&heard);
                window::open_url("https://example.com", move |answer| {
                    heard.borrow_mut().push(answer);
                });
            }
        });
        panel()
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);

    asks.set(true);
    show(&mut app, root);
    app.advance();
    assert_eq!(*answers.borrow(), [Err(OpenUrlError::Unavailable)]);
    assert!(app.take_requests().is_empty(), "the host is asked nothing");

    asks.set(false);
    show(&mut app, root);
    app.advance();
    assert!(app.take_requests().is_empty());
    assert_eq!(answers.borrow().len(), 1);
}

/// A panel that fills its surface, starts a timer of half a second with a
/// press, and counts the timers that fired.
fn delayed(fired: Rc<Cell<usize>>) -> impl IntoElement {
    panel().grow(1.0).on_pointer_down(move |_| {
        let fired = Rc::clone(&fired);
        timer::after(Duration::from_millis(500), move || {
            fired.set(fired.get() + 1);
        });
    })
}

fn press() -> InputEvent {
    InputEvent::pointer_down(Point { x: 5.0, y: 5.0 }, PointerButton::Primary)
}

#[test]
fn a_timer_that_an_event_starts_after_a_long_sleep_counts_from_the_event() {
    let fired = Rc::new(Cell::new(0));
    let count = Rc::clone(&fired);
    let (mut app, time) = clocked(move || delayed(count));
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    time.set(time.get() + Duration::from_secs(10));
    app.handle_event(root, press());
    app.advance();
    let due = time.get() + Duration::from_millis(500);
    assert_eq!((fired.get(), app.wants_advance()), (0, Some(due)));
    time.set(due);
    app.advance();
    assert_eq!(fired.get(), 1);
}

#[test]
fn a_timer_of_a_surface_the_host_opens_after_a_long_sleep_counts_from_then() {
    let (mut app, time) = clocked(panel);
    time.set(time.get() + Duration::from_secs(10));
    let (_, fired) = app
        .open_surface(attributes(), || {
            let fired = Rc::new(Cell::new(false));
            let fires = Rc::clone(&fired);
            timer::after(Duration::from_secs(5), move || fires.set(true));
            (fired, panel())
        })
        .expect("the app shows several surfaces");
    app.take_requests();
    app.advance();
    assert!(!fired.get());
    assert_eq!(
        app.wants_advance(),
        Some(time.get() + Duration::from_secs(5))
    );
}

#[test]
fn a_timer_that_a_new_state_or_title_starts_counts_from_the_report() {
    let (mut app, time) = clocked(panel);
    let (bar, _effect) = app
        .open_surface(attributes(), || {
            let effect = RenderEffect::new(|| {
                let titled = !window::title().is_empty();
                if window::maximized() || titled {
                    timer::after(Duration::from_secs(5), || {});
                }
            });
            (effect, panel())
        })
        .expect("the app shows several surfaces");
    app.advance();
    let state = WindowState::default().with_maximized(true);
    let reports: [&dyn Fn(&mut Embedded); 2] =
        [&|app| app.set_window_state(bar.id(), state), &|app| {
            app.set_title(bar.id(), "Editor")
        }];
    app.take_requests();
    for report in reports {
        time.set(time.get() + Duration::from_secs(10));
        app.advance();
        time.set(time.get() + Duration::from_secs(10));
        report(&mut app);
        app.advance();
        assert_eq!(
            app.wants_advance(),
            Some(time.get() + Duration::from_secs(5))
        );
    }
}

#[test]
fn what_the_host_does_itself_wants_its_next_turn() {
    let color = RwSignal::new("#ff0000");
    let bound = color.clone();
    let mut app = embed(panel);
    app.with_app(|app| {
        app.bind_stylesheet(move || {
            let css = format!(".lit {{ background-color: {}; }}", bound.get());
            Stylesheet::parse("lit.css", &css)
        });
    });
    let bar = open(&mut app, || panel().class("lit").grow(1.0));
    app.configure(bar.id(), SIZE, 1.0);
    app.advance();
    show(&mut app, bar.id());
    app.take_requests();
    assert_eq!(app.wants_advance(), None);

    color.set("#00ff00");
    assert!(app.wants_advance().is_some(), "a written signal waits");
    app.advance();
    assert!(app.needs_render(bar.id()));
    assert_eq!(&show(&mut app, bar.id())[..3], [0, 255, 0]);
    assert_eq!(app.wants_advance(), None);

    app.take_requests();
    bar.close();
    assert!(app.wants_advance().is_some(), "a command waits");
    app.advance();
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::CloseSurface(surface)] if surface == bar.id()
    ));
    assert_eq!(app.wants_advance(), None);
}

#[test]
fn a_frame_that_changes_nothing_asks_for_no_other_one() {
    for outcome in [Presentation::Shown, Presentation::Discarded] {
        let mut app = embed(panel);
        let root = shown(&mut app, 1.0);
        let mut pixels = show(&mut app, root);
        let empty = draw(&mut app, root, &mut pixels, 1);
        assert_eq!(empty.damage, []);
        app.presented(empty.token, outcome);
        assert!(!app.needs_render(root), "{outcome:?}");
        assert_eq!(app.wants_advance(), None, "{outcome:?}");
    }
}

#[test]
fn closing_the_first_surface_cleans_up_what_its_build_made() {
    let fired = Rc::new(Cell::new(0));
    let count = Rc::clone(&fired);
    let (mut app, time) = clocked(move || {
        Owner::on_cleanup(|| CLEANED.set(CLEANED.get() + 1));
        let ticks = timer::every(Duration::from_millis(100), move || {
            count.set(count.get() + 1);
        });
        panel().on_hover(move |_| {
            let _ = &ticks;
        })
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    let bar = open(&mut app, panel).id();
    app.configure(bar, SIZE, 1.0);
    show(&mut app, bar);
    let cleaned = CLEANED.get();
    app.close_surface(root);
    assert_eq!(CLEANED.get(), cleaned + 1);
    app.advance();
    assert_eq!(app.wants_advance(), None);
    time.set(time.get() + Duration::from_secs(1));
    app.advance();
    assert_eq!(fired.get(), 0);
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [bar]);
    app.configure(root, SIZE, 1.0);
    assert_eq!(app.pixel_size(root), None);
}

#[test]
fn a_request_made_while_drawing_wants_the_next_turn() {
    let done = RwSignal::new(false);
    let read = done.clone();
    let mut app = embed(move || {
        RenderEffect::new(move || {
            if read.get() {
                window::quit();
            }
        });
        panel()
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    done.set(true);
    show(&mut app, root);
    assert!(!app.needs_render(root));
    assert!(app.wants_advance().is_some());
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::Window(_, WindowCommand::Quit)]
    ));
    assert_eq!(app.wants_advance(), None);
}

#[test]
fn a_timer_is_told_apart_from_surfaces_that_wait_for_their_displays() {
    let ms = Duration::from_millis;
    let fired = Rc::new(RefCell::new(Vec::new()));
    let fires = Rc::clone(&fired);
    let (mut app, time) = clocked(panel);
    let start = time.get();
    let read = Rc::clone(&time);
    let ticks = app.with_app(move |_| {
        timer::every(ms(5), move || fires.borrow_mut().push(read.get() - start))
    });
    let displays = [ms(16), ms(7)].map(|period| {
        let bar = app.open_surface(attributes(), || {
            let on = switches();
            (on.clone(), lamps(on))
        });
        let (bar, on) = bar.expect("the app shows several surfaces");
        app.configure(bar.id(), SIZE, 1.0);
        show(&mut app, bar.id());
        (bar.id(), on, period)
    });
    app.take_requests();
    let mut drawn = [0; 2];
    let mut rounds = 0;
    while time.get() < start + ms(112) {
        rounds += 1;
        assert!(rounds < 100, "the host polls");
        app.advance();
        for (at, (surface, on, period)) in displays.iter().enumerate() {
            let passed = time.get() - start;
            let refresh = passed.as_millis() % period.as_millis() == 0;
            if refresh && app.needs_render(*surface) {
                show(&mut app, *surface);
                drawn[at] += 1;
                on[0].update(|on| *on = !*on);
                app.advance();
            } else if passed.is_zero() {
                on[0].set(true);
                app.advance();
            }
        }
        let next = displays.iter().filter_map(|(surface, _, period)| {
            let passed = (time.get() - start).as_millis() / period.as_millis();
            let refresh = start + *period * (passed as u32 + 1);
            app.needs_render(*surface).then_some(refresh)
        });
        let next = next.chain(app.wants_advance()).min();
        time.set(next.expect("the timer goes on"));
    }
    app.advance();
    let due: Vec<_> = (1..=22).map(|at| ms(5 * at)).collect();
    assert_eq!(*fired.borrow(), due);
    assert_eq!(drawn, [6, 15]);
    drop(ticks);
}

#[test]
fn a_surface_without_pixels_hears_no_input_and_lets_go_of_its_press() {
    let clicks = Rc::new(Cell::new(0));
    let count = Rc::clone(&clicks);
    let focused = Rc::new(Cell::new(false));
    let sees = Rc::clone(&focused);
    let mut app = embed(move || {
        RenderEffect::new(move || sees.set(window::focused()));
        panel()
            .grow(1.0)
            .on_press(move || count.set(count.get() + 1))
    });
    let root = shown(&mut app, 1.0);
    app.set_focus(Some(root));
    show(&mut app, root);
    let place = Point { x: 5.0, y: 5.0 };
    let release = InputEvent::pointer_up(place, PointerButton::Primary);
    click(&mut app, root, place);
    assert_eq!((clicks.get(), focused.get()), (1, true));

    app.handle_event(root, press());
    app.configure(root, Size::default(), 1.0);
    app.configure(root, SIZE, 1.0);
    show(&mut app, root);
    app.handle_event(root, release);
    assert_eq!((clicks.get(), focused.get()), (1, true));

    app.configure(root, Size::default(), 1.0);
    click(&mut app, root, place);
    app.advance();
    assert_eq!((clicks.get(), focused.get()), (1, false));
}

#[test]
fn news_for_a_surface_that_is_gone_or_shown_changes_nothing() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    let focused = Rc::new(Cell::new(false));
    let sees = Rc::clone(&focused);
    let live = open(&mut app, move || {
        RenderEffect::new(move || sees.set(window::focused()));
        panel()
    });
    app.configure(live.id(), SIZE, 1.0);
    app.close_surface(root);
    app.set_focus(Some(live.id()));
    app.handle_event(root, InputEvent::WindowFocus(true));
    app.set_focus(Some(root));
    app.advance();
    assert!(focused.get(), "the live surface keeps the focus");

    app.refuse_surface(live.id(), SurfaceError::Refused);
    assert_eq!(live.state(), SurfaceState::Open);
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [live.id()]);
}

#[test]
fn a_press_lives_until_the_host_takes_it_for_a_move() {
    for command in [WindowCommand::Move, WindowCommand::Resize(ResizeEdge::East)] {
        for taken in [false, true] {
            let clicks = Rc::new(Cell::new(0));
            let count = Rc::clone(&clicks);
            let resizes = command != WindowCommand::Move;
            let mut app = embed(move || {
                panel()
                    .grow(1.0)
                    .on_pointer_down(move |_| {
                        if resizes {
                            window::start_resize(ResizeEdge::East);
                        } else {
                            window::start_move();
                        }
                    })
                    .on_press(move || count.set(count.get() + 1))
            });
            let root = shown(&mut app, 1.0);
            show(&mut app, root);
            app.handle_event(root, press());
            let asked = app.take_requests();
            assert!(asked.iter().any(
                |request| matches!(request, HostRequest::Window(_, asked) if *asked == command)
            ));
            if taken {
                let pointer = Pointer::MOUSE;
                app.handle_event(root, InputEvent::PointerCancelled { pointer });
            }
            let place = Point { x: 5.0, y: 5.0 };
            app.handle_event(root, InputEvent::pointer_up(place, PointerButton::Primary));
            assert_eq!(clicks.get(), usize::from(!taken), "{command:?}");
        }
    }
}

#[test]
fn a_tick_that_an_idle_app_gets_runs_in_every_frame_from_then_on() {
    let mut app = embed(panel);
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    assert!(!app.needs_render(root));
    let ticks = Rc::new(Cell::new(0));
    let count = Rc::clone(&ticks);
    app.with_app(move |app| app.set_tick(move |_| count.set(count.get() + 1)));
    for frame in 1..4 {
        assert!(app.needs_render(root));
        show(&mut app, root);
        assert_eq!(ticks.get(), frame);
    }
}

#[test]
fn a_surface_whose_first_size_is_empty_has_no_focus_to_keep() {
    let focused = Rc::new(Cell::new(false));
    let sees = Rc::clone(&focused);
    let mut app = embed(move || {
        RenderEffect::new(move || sees.set(window::focused()));
        panel()
    });
    let root = app.surfaces().next().expect("the app has a surface");
    app.set_focus(Some(root));
    app.configure(root, Size::default(), 1.0);
    app.advance();
    assert!(!focused.get());
    app.set_focus(None);
    app.configure(root, SIZE, 1.0);
    app.advance();
    assert!(!focused.get(), "the host took the focus away");
    app.set_focus(Some(root));
    app.advance();
    assert!(focused.get());
}

#[test]
fn a_first_surface_that_closes_in_its_own_build_asks_for_nothing() {
    let mut app = embed(|| {
        window::close();
        panel()
    });
    assert_eq!(app.surfaces().count(), 0);
    assert!(app.take_requests().is_empty());
}

#[test]
fn a_timer_that_came_due_waits_for_the_host_to_advance() {
    let fired = Rc::new(Cell::new(0));
    let count = Rc::clone(&fired);
    let (mut app, time) = clocked(move || {
        timer::after(Duration::from_millis(100), move || {
            count.set(count.get() + 1)
        });
        panel()
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    let due = time.get() + Duration::from_millis(100);
    time.set(due + Duration::from_millis(1));
    let (position, pointer) = (Point { x: 5.0, y: 5.0 }, Pointer::MOUSE);
    app.handle_event(root, InputEvent::PointerMoved { position, pointer });
    app.set_focus(Some(root));
    app.with_app(|_| ());
    app.configure(root, SIZE, 2.0);
    assert_eq!((fired.get(), app.wants_advance()), (0, Some(due)));
    app.advance();
    assert_eq!((fired.get(), app.wants_advance()), (1, None));
}

#[test]
fn the_state_the_host_reports_outlives_a_resize_and_a_request_to_change_it() {
    let mut app = embed(panel);
    let (bar, state) = app
        .open_surface(attributes().resizable(false), || {
            let state = Rc::new(RefCell::new(None));
            let seen = Rc::clone(&state);
            RenderEffect::new(move || {
                let now = (window::maximized(), window::tiled(), window::resizable());
                *seen.borrow_mut() = Some(now);
            });
            (state, panel().on_press(window::toggle_maximize))
        })
        .expect("the app shows several surfaces");
    let floating = TiledEdges::default();
    let fixed = Some((false, floating, false));
    assert_eq!(
        *state.borrow(),
        fixed,
        "a surface that asked not to be resized is built that way"
    );
    app.configure(bar.id(), SIZE, 1.0);
    assert_eq!(*state.borrow(), fixed);

    let left = TiledEdges {
        left: true,
        ..floating
    };
    let reported = WindowState::default().with_maximized(true).with_tiled(left);
    app.set_window_state(bar.id(), reported);
    assert_eq!(*state.borrow(), Some((true, left, true)));

    app.configure(bar.id(), Size::new(60.0, 20.0), 2.0);
    show(&mut app, bar.id());
    app.take_requests();
    for event in [
        InputEvent::pointer_down(Point { x: 5.0, y: 5.0 }, PointerButton::Primary),
        InputEvent::pointer_up(Point { x: 5.0, y: 5.0 }, PointerButton::Primary),
    ] {
        app.handle_event(bar.id(), event);
    }
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::Window(_, WindowCommand::ToggleMaximize)]
    ));
    assert_eq!(
        *state.borrow(),
        Some((true, left, true)),
        "only the host knows whether the window changed"
    );
}

#[test]
fn a_state_reported_before_the_first_size_holds_with_it() {
    let mut app = embed(panel);
    let (bar, maximized) = app
        .open_surface(attributes(), || {
            let maximized = Rc::new(Cell::new(false));
            let seen = Rc::clone(&maximized);
            RenderEffect::new(move || seen.set(window::maximized()));
            (maximized, panel())
        })
        .expect("the app shows several surfaces");
    app.set_window_state(bar.id(), WindowState::default().with_maximized(true));
    assert!(maximized.get());
    app.configure(bar.id(), SIZE, 1.0);
    assert!(maximized.get());
    app.close_surface(bar.id());
    app.set_window_state(bar.id(), WindowState::default());
}

#[test]
fn a_title_from_the_host_does_not_come_back_to_it() {
    let mut app = embed(panel);
    let (bar, title) = app
        .open_surface(attributes().title("Opened"), || {
            let title = Rc::new(RefCell::new(String::new()));
            let seen = Rc::clone(&title);
            RenderEffect::new(move || *seen.borrow_mut() = window::title());
            (title, panel().on_press(|| window::set_title("Opened")))
        })
        .expect("the app shows several surfaces");
    app.configure(bar.id(), SIZE, 1.0);
    assert_eq!(*title.borrow(), "Opened");
    app.take_requests();

    app.set_title(bar.id(), "A client's document");
    show(&mut app, bar.id());
    assert_eq!(*title.borrow(), "A client's document");
    assert!(app.take_requests().is_empty());

    for event in [
        InputEvent::pointer_down(Point { x: 5.0, y: 5.0 }, PointerButton::Primary),
        InputEvent::pointer_up(Point { x: 5.0, y: 5.0 }, PointerButton::Primary),
    ] {
        app.handle_event(bar.id(), event);
    }
    assert!(matches!(
        &app.take_requests()[..],
        [HostRequest::Title(surface, title)] if *surface == bar.id() && title == "Opened"
    ));
}

#[test]
fn a_surface_of_the_host_closes_only_when_the_host_says_so() {
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let (bar, ()) = app
        .open_surface(attributes(), || {
            ((), panel().grow(1.0).on_press(window::close))
        })
        .expect("the app shows several surfaces");
    app.configure(bar.id(), SIZE, 1.0);
    show(&mut app, bar.id());
    app.take_requests();
    click(&mut app, bar.id(), Point { x: 5.0, y: 5.0 });
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::Window(surface, WindowCommand::Close)] if surface == bar.id()
    ));
    assert!(app.surfaces().any(|open| open == bar.id()));
    app.close_surface(bar.id());
    assert_eq!(bar.state(), SurfaceState::Closed);
    assert!(app.take_requests().is_empty());

    let own = open(&mut app, || panel().grow(1.0).on_press(window::close));
    app.configure(own.id(), SIZE, 1.0);
    show(&mut app, own.id());
    app.take_requests();
    click(&mut app, own.id(), Point { x: 5.0, y: 5.0 });
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::CloseSurface(surface)] if surface == own.id()
    ));
}

#[test]
fn a_surface_of_the_host_that_closes_in_its_build_only_asks() {
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let (bar, ()) = app
        .open_surface(attributes(), || {
            window::close();
            ((), panel())
        })
        .expect("the app shows several surfaces");
    assert_eq!(bar.state(), SurfaceState::Opening);
    assert!(matches!(
        app.take_requests()[..],
        [HostRequest::Window(surface, WindowCommand::Close)] if surface == bar.id()
    ));
}

#[test]
fn what_the_host_tells_before_the_first_size_holds_after_it() {
    let mut app = embed(panel);
    shown(&mut app, 1.0);
    let (bar, size) = app
        .open_surface(attributes().title("Notes"), || {
            let size = RwSignal::new(Size::default());
            let seen = size.clone();
            RenderEffect::new(move || seen.set(window::size()));
            (
                size,
                panel().grow(1.0).on_press(|| window::set_title("Notes")),
            )
        })
        .expect("the app shows several surfaces");
    let state = WindowState::default().with_maximized(true);
    app.set_window_state(bar.id(), state.with_size(Size::new(900.0, 700.0)));
    app.set_title(bar.id(), "Draft");
    app.advance();
    assert_eq!(size.get(), Size::default(), "the host gave no size");

    app.configure(bar.id(), SIZE, 1.0);
    show(&mut app, bar.id());
    #[cfg(feature = "a11y")]
    {
        let tree = app.accessibility(bar.id()).expect("the whole tree");
        let names = |(_, node): &(_, accesskit::Node)| node.label() == Some("Draft");
        assert!(tree.nodes.iter().any(names), "the root has the title");
    }
    app.take_requests();
    click(&mut app, bar.id(), Point { x: 5.0, y: 5.0 });
    let requests = app.take_requests();
    assert!(
        requests
            .iter()
            .any(|request| matches!(request, HostRequest::Title(_, title) if title == "Notes"))
    );
}

/// Opens a surface whose content is as high as the returned signal says, on
/// the color that the other one holds.
fn growing(app: &mut Embedded) -> (SurfaceId, RwSignal<f32>, RwSignal<Color>) {
    let build = || {
        let height = RwSignal::new(20.0);
        let color = RwSignal::new(Color::WHITE);
        let (tall, shade) = (height.clone(), color.clone());
        let view = panel()
            .background(move || shade.get().into())
            .child(panel().width(px(60.0)).height(move || px(tall.get())));
        ((height, color), view)
    };
    let opened = app.open_surface(attributes(), build);
    let (window, (height, color)) = opened.expect("the host shows several surfaces");
    app.take_requests();
    (window.id(), height, color)
}

const ROOM: Size = Size::new(500.0, 400.0);

#[test]
fn a_surface_is_measured_before_it_has_a_size_and_says_when_that_changes() {
    let mut app = embed(panel);
    let (menu, height, color) = growing(&mut app);
    let wanted = app.wanted_size(menu, ROOM);
    assert_eq!(wanted, Some(Size::new(60.0, 20.0)));
    app.configure(menu, Size::new(60.0, 20.0), 1.0);
    show(&mut app, menu);
    color.set(Color::BLACK);
    app.advance();
    show(&mut app, menu);
    assert!(app.take_requests().is_empty(), "the size is still right");

    height.set(50.0);
    app.advance();
    let requests = app.take_requests();
    assert!(matches!(requests[..], [HostRequest::WantedSize(of)] if of == menu));
    height.set(60.0);
    app.advance();
    show(&mut app, menu);
    assert!(app.take_requests().is_empty(), "the host did not ask again");

    assert_eq!(app.wanted_size(menu, ROOM), Some(Size::new(60.0, 60.0)));
    height.set(70.0);
    show(&mut app, menu);
    assert_eq!(app.wanted_size(menu, ROOM), Some(Size::new(60.0, 70.0)));
    assert!(app.take_requests().is_empty(), "the host knows it already");
}

#[test]
fn a_popup_says_where_it_goes_together_with_its_size() {
    let capabilities = [Capability::SeveralWindows, Capability::Popup];
    let mut app = Embedded::new(Instant::now, capabilities, attributes(), panel);
    let main = app.surfaces().next().expect("there is always a first one");
    let place = PopupPlace::new(Rect::new(8.0, 4.0, 48.0, 28.0)).shadow(Edges::all(8.0));
    let role = attributes().role(SurfaceRole::Popup(place));
    let tall = || ((), panel().width(px(76.0)).height(px(900.0)));
    let opened = app.open_surface(role, tall);
    let (menu, ()) = opened.expect("the host shows popups");
    let wanted = app.wanted_popup(menu.id(), ROOM);
    let size = Size::new(76.0, 416.0);
    let turned = place.direction(WritingDirection::LeftToRight);
    assert_eq!(wanted, Some((turned, size)), "the shadow needs no room");
    assert_eq!(app.wanted_popup(main, ROOM), None);
    app.close_surface(menu.id());
    assert_eq!(app.wanted_popup(menu.id(), ROOM), None);
}

#[test]
fn another_scale_asks_the_host_to_measure_again() {
    let mut app = embed(panel);
    let (menu, ..) = growing(&mut app);
    app.wanted_size(menu, ROOM);
    app.configure(menu, SIZE, 1.5);
    show(&mut app, menu);
    let requests = app.take_requests();
    assert!(matches!(requests[..], [HostRequest::WantedSize(of)] if of == menu));
}

#[test]
fn a_surface_that_nobody_measured_or_that_is_gone_says_nothing_of_its_size() {
    let mut app = embed(panel);
    let (menu, height, _) = growing(&mut app);
    height.set(50.0);
    app.advance();
    assert!(app.take_requests().is_empty());
    app.wanted_size(menu, ROOM);
    height.set(60.0);
    app.advance();
    app.close_surface(menu);
    let requests = app.take_requests();
    assert!(
        !requests
            .iter()
            .any(|request| matches!(request, HostRequest::WantedSize(_)))
    );
    assert_eq!(app.wanted_size(menu, ROOM), None);
}

#[test]
fn a_popup_reaches_the_host_with_its_place_in_the_direction_of_the_app() {
    let capabilities = [Capability::SeveralWindows, Capability::Popup];
    let mut app = Embedded::new(Instant::now, capabilities, attributes(), panel);
    let root = shown(&mut app, 1.0);
    let anchor = Rect::new(4.0, 2.0, 24.0, 12.0);
    let place = PopupPlace::new(anchor).side(PopupSide::After).grab(true);
    let popup = attributes().role(SurfaceRole::Popup(place));
    let handle = app.with_app(|app| {
        app.set_writing_direction(WritingDirection::RightToLeft);
        let mut popup = Some(popup);
        let mut handle = None;
        app.configure(|_| handle = popup.take().map(|popup| window::open(popup, panel)));
        handle.expect("the configure step ran")
    });
    let requests = app.take_requests();
    let [
        HostRequest::OpenSurface {
            surface,
            parent,
            attributes,
        },
    ] = &requests[..]
    else {
        panic!("the host hears of one popup");
    };
    assert_eq!((*surface, *parent), (handle.id(), Some(root)));
    let mirrored = place.direction(WritingDirection::RightToLeft);
    assert_eq!(attributes.role, SurfaceRole::Popup(mirrored));
}

#[test]
fn a_host_without_popups_hears_of_none() {
    let mut app = embed(panel);
    let missing = SurfaceError::Unsupported(Capability::Popup);
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 10.0, 10.0));
    let popup = attributes().role(SurfaceRole::Popup(place));
    app.take_requests();
    let refused = app.open_surface(popup.clone(), || ((), panel()));
    assert_eq!(refused.err(), Some(missing));
    let handle = app.with_app(|app| app.open_surface(popup, panel));
    assert_eq!(handle.state(), SurfaceState::Failed(missing));
    assert!(app.take_requests().is_empty());
}

/// A widget that is ten physical pixels wide for each unit of its scale.
struct Scaled;

impl Widget for Scaled {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        Some(Size::new(10.0 * input.scale, 10.0))
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

#[test]
fn a_popup_is_measured_at_the_scale_of_the_surface_that_opens_it() {
    let capabilities = [Capability::SeveralWindows, Capability::Popup];
    let mut app = Embedded::new(Instant::now, capabilities, attributes(), panel);
    shown(&mut app, 1.0);
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 10.0, 10.0));
    let popup = attributes().role(SurfaceRole::Popup(place));
    let opener = Rc::new(RefCell::new(None));
    let opened = Rc::clone(&opener);
    let bar = open(&mut app, move || {
        panel().on_press(move || {
            let handle = window::open(popup.clone(), || Element::new(Scaled));
            *opened.borrow_mut() = Some(handle);
        })
    });
    app.configure(bar.id(), SIZE, 2.0);
    show(&mut app, bar.id());
    let (position, pointer) = (Point { x: 4.0, y: 4.0 }, Pointer::MOUSE);
    let button = PointerButton::Primary;
    for event in [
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
    ] {
        app.handle_event(bar.id(), event);
    }
    let popup = opener.borrow().clone().expect("the press opened it").id();
    app.take_requests();
    assert_eq!(app.wanted_size(popup, ROOM), Some(Size::new(20.0, 10.0)));
    app.configure(popup, SIZE, 2.0);
    assert!(app.take_requests().is_empty(), "nothing changed");
    app.configure(popup, SIZE, 1.0);
    let requests = app.take_requests();
    assert!(matches!(requests[..], [HostRequest::WantedSize(of)] if of == popup));
}

#[test]
fn a_surface_that_closes_while_it_is_measured_has_no_size() {
    let done = RwSignal::new(false);
    let closes = done.clone();
    let mut app = embed(move || {
        let menu = window::open(attributes(), panel);
        RenderEffect::new(move || {
            if closes.get() {
                menu.close();
            }
        });
        panel()
    });
    let root = shown(&mut app, 1.0);
    let menu = app
        .surfaces()
        .find(|surface| *surface != root)
        .expect("the app opened a menu");
    assert_eq!(app.wanted_size(menu, ROOM), Some(Size::default()));
    done.set(true);
    assert_eq!(app.wanted_size(menu, ROOM), None);
}

#[test]
fn a_closed_first_surface_has_no_size_and_says_nothing_of_it() {
    let mut app = embed(|| panel().size(SIZE));
    let root = shown(&mut app, 1.0);
    assert_eq!(app.wanted_size(root, ROOM), Some(SIZE));
    app.close_surface(root);
    app.advance();
    assert!(app.take_requests().is_empty());
    assert_eq!(app.wanted_size(root, ROOM), None);
}

#[test]
fn a_surface_keeps_the_monitor_its_host_reported_before_it_shows() {
    let on = Rc::new(RefCell::new(None));
    let seen = Rc::clone(&on);
    let mut app = embed(panel);
    let window = open(&mut app, move || {
        RenderEffect::new(move || *seen.borrow_mut() = window::output());
        panel()
    });
    let monitor = Output::new(OutputId::unique());
    app.with_app(|app| {
        app.set_outputs(vec![monitor.clone()]);
        let mut surface = app.surface_mut(window.id()).expect("it is built");
        surface.set_output(Some(monitor.id));
    });
    app.configure(window.id(), SIZE, 1.0);
    show(&mut app, window.id());
    assert_eq!(on.take(), Some(monitor));
}

/// The app of a bar with a menu that is higher than the bar.
struct Menu {
    app: Embedded,
    bar: SurfaceId,
    open: RwSignal<bool>,
    /// How often its entry was pressed.
    pressed: RwSignal<usize>,
    /// Whether a drag that began on the bar came to the entry.
    entered: RwSignal<bool>,
}

/// The color of the menu.
const RED: [u8; 4] = [255, 0, 0, 255];

fn with_menu(capabilities: impl IntoIterator<Item = Capability> + 'static) -> Menu {
    let (open, pressed) = (RwSignal::new(false), RwSignal::new(0));
    let entered = RwSignal::new(false);
    let (is_open, count, over) = (open.clone(), pressed.clone(), entered.clone());
    let mut app = Embedded::new(Instant::now, capabilities, attributes(), move || {
        let menu = move || {
            let (count, over) = (count.clone(), over.clone());
            let entry = panel().width(px(30.0)).height(px(60.0));
            let entry = entry.background(Color::rgb(255, 0, 0)).focusable();
            entry
                .role(smudge_core::semantics::Role::MenuItem)
                .accessible_label("Close")
                .on_press(move || count.update(|count| *count += 1))
                .on_drag_over(move |_| over.set(true))
        };
        let button = panel().width(px(20.0)).height(px(20.0)).on_press(|| ());
        panel().child(button.overlay(is_open, Placement::Below, menu))
    });
    let bar = shown(&mut app, 1.0);
    show(&mut app, bar);
    Menu {
        app,
        bar,
        open,
        pressed,
        entered,
    }
}

impl Menu {
    /// Opens the menu and returns its surface, which the host shows below the bar.
    fn open(&mut self) -> SurfaceId {
        let open = self.open.clone();
        self.app.with_app(|_| open.set(true));
        show(&mut self.app, self.bar);
        let requests = self.app.take_requests();
        let mut opened = requests.iter().filter_map(|request| match request {
            HostRequest::OpenSurface {
                surface,
                parent,
                attributes,
            } => Some((*surface, *parent, attributes.role.clone())),
            _ => None,
        });
        let (menu, parent, role) = opened.next().expect("the menu is a surface");
        assert_eq!(parent, Some(self.bar));
        assert!(matches!(role, SurfaceRole::Popup(place) if place.grab));
        let (place, size) = self.app.wanted_popup(menu, ROOM).expect("it is a popup");
        assert_eq!(place.anchor, Rect::new(0.0, 0.0, 20.0, 20.0));
        assert_eq!(size, Size::new(30.0, 60.0));
        self.app.configure(menu, size, 1.0);
        menu
    }
}

const POPUPS: [Capability; 2] = [Capability::SeveralWindows, Capability::Popup];

#[test]
fn a_menu_that_does_not_fit_is_a_popup_of_the_host() {
    let mut bar = with_menu(POPUPS);
    let menu = bar.open();
    let pixels = show(&mut bar.app, menu);
    assert_eq!(pixels[..4], RED);
    click(&mut bar.app, menu, Point { x: 10.0, y: 50.0 });
    assert_eq!(bar.pressed.get(), 1);

    bar.open.set(false);
    bar.app.advance();
    show(&mut bar.app, bar.bar);
    let requests = bar.app.take_requests();
    let mut requests = requests.iter();
    assert!(requests.any(|one| matches!(one, HostRequest::CloseSurface(id) if *id == menu)));
}

#[test]
fn a_menu_that_the_host_closes_opens_again() {
    let mut bar = with_menu(POPUPS);
    let first = bar.open();
    bar.app.close_surface(first);
    assert!(!bar.open.get(), "the app knows that it is closed");
    show(&mut bar.app, bar.bar);
    bar.app.take_requests();
    let second = bar.open();
    assert_ne!(first, second);
    assert_eq!(show(&mut bar.app, second)[..4], RED);
}

#[test]
fn a_menu_that_the_host_refuses_shows_in_its_window() {
    let mut bar = with_menu(POPUPS);
    bar.open.set(true);
    bar.app.advance();
    show(&mut bar.app, bar.bar);
    let menu = bar.app.surfaces().last().expect("the menu is a surface");
    bar.app
        .refuse_surface(menu, SurfaceError::Unsupported(Capability::Popup));
    let pixels = show(&mut bar.app, bar.bar);
    assert_eq!(pixels[..4], RED);
    assert!(bar.open.get());
}

#[test]
fn a_menu_stays_in_the_window_of_a_host_without_popups() {
    let mut bar = with_menu([Capability::SeveralWindows]);
    bar.open.set(true);
    bar.app.advance();
    let pixels = show(&mut bar.app, bar.bar);
    assert_eq!(pixels[..4], RED);
    assert!(bar.app.take_requests().is_empty());
}

#[test]
fn a_drag_finds_the_menu_where_the_host_put_it() {
    let mut bar = with_menu(POPUPS);
    let menu = bar.open();
    show(&mut bar.app, menu);
    let drag = |bar: &mut Menu, y: f32| {
        let position = Point { x: 10.0, y };
        let pointer = Pointer::MOUSE;
        let moved = InputEvent::PointerMoved { position, pointer };
        bar.entered.set(false);
        bar.app.handle_event(bar.bar, moved);
        bar.entered.get()
    };
    bar.app.handle_event(bar.bar, press());
    assert!(drag(&mut bar, 50.0), "it hangs below the bar at first");
    bar.app.set_popup_position(menu, Point { x: 0.0, y: -60.0 });
    assert!(!drag(&mut bar, 50.0), "nothing is there any more");
    assert!(drag(&mut bar, -30.0));
}

#[test]
fn the_keyboard_goes_to_a_menu_and_back() {
    let mut bar = with_menu(POPUPS);
    bar.app.set_focus(Some(bar.bar));
    let menu = bar.open();
    show(&mut bar.app, menu);
    bar.app.set_focus(Some(menu));
    assert!(bar.open.get(), "the app kept the keyboard");
    let escape = key_from_keysym(0xff1b, None).expect("the keysym names a key");
    let key = KeyEvent {
        key: escape,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    };
    bar.app.handle_event(menu, InputEvent::Key(key));
    assert!(!bar.open.get());
    show(&mut bar.app, bar.bar);
    assert!(bar.app.surfaces().all(|open| open != menu));
    bar.app.set_focus(Some(bar.bar));
    assert!(bar.app.with_app(|_| window::focused()));
}

#[cfg(feature = "a11y")]
#[test]
fn a_menu_is_heard_in_the_tree_of_its_window() {
    let mut bar = with_menu(POPUPS);
    bar.app.accessibility(bar.bar).expect("the whole tree");
    let menu = bar.open();
    show(&mut bar.app, menu);
    assert!(
        bar.app.accessibility(menu).is_none(),
        "it has no other tree"
    );
    show(&mut bar.app, bar.bar);
    let update = bar.app.accessibility(bar.bar).expect("the menu opened");
    let mut nodes = update.nodes.iter();
    assert!(nodes.any(|(_, node)| node.label() == Some("Close")));
}

#[test]
fn the_host_advances_a_task_when_it_is_due() {
    let done = Rc::new(Cell::new(0));
    let step = Rc::clone(&done);
    let (mut app, time) = clocked(panel);
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    app.with_app(|_| {
        smudge_core::task::spawn(async move {
            step.set(1);
            smudge_core::task::sleep(Duration::from_millis(30)).await;
            step.set(2);
        })
        .detach();
    });
    assert_eq!(done.get(), 0, "no call of the host but this one polls");
    assert!(app.wants_advance().is_some_and(|at| at <= time.get()));
    app.advance();
    let due = time.get() + Duration::from_millis(30);
    assert_eq!((done.get(), app.wants_advance()), (1, Some(due)));
    time.set(due);
    app.advance();
    assert_eq!((done.get(), app.wants_advance()), (2, None));
}

#[test]
fn a_frame_fires_the_timers_that_are_due_without_an_advance() {
    let fired = Rc::new(Cell::new(0));
    let count = Rc::clone(&fired);
    let (mut app, time) = clocked(move || {
        timer::after(Duration::from_millis(30), move || {
            count.set(count.get() + 1);
        });
        panel()
    });
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    time.set(time.get() + Duration::from_millis(30));
    assert_eq!(fired.get(), 0);
    show(&mut app, root);
    assert_eq!(fired.get(), 1);
}

#[test]
fn the_mouse_leaves_a_surface_when_it_is_on_another_one() {
    let on = Rc::new(RefCell::new(BTreeSet::new()));
    let view = |name: &'static str| {
        let on = Rc::clone(&on);
        move || {
            panel().size(SIZE).on_hover(move |hovers| {
                match hovers {
                    true => on.borrow_mut().insert(name),
                    false => on.borrow_mut().remove(name),
                };
            })
        }
    };
    let mut app = embed(view("first"));
    let root = shown(&mut app, 1.0);
    let other = open(&mut app, view("second")).id();
    app.configure(other, SIZE, 1.0);
    show(&mut app, root);
    show(&mut app, other);
    let place = Point { x: 5.0, y: 5.0 };
    for (surface, name) in [(root, "first"), (other, "second"), (root, "first")] {
        app.handle_event(surface, InputEvent::pointer_moved(place));
        assert_eq!(*on.borrow(), BTreeSet::from([name]));
    }
    for pointer in [
        Pointer::touch(Pointer::MOUSE.id),
        Pointer::pen(Pointer::MOUSE.id),
    ] {
        let button = PointerButton::Primary;
        app.handle_event(
            other,
            InputEvent::PointerDown {
                position: place,
                button,
                pointer,
            },
        );
        assert!(
            on.borrow().contains("first"),
            "the mouse left for {pointer:?}"
        );
        app.handle_event(
            other,
            InputEvent::PointerUp {
                position: place,
                button,
                pointer,
            },
        );
        app.handle_event(other, InputEvent::PointerLeft { pointer });
    }
    app.handle_event(root, InputEvent::pointer_left());
    assert!(on.borrow().is_empty());
}

#[test]
fn the_host_can_ask_for_the_cursor_of_a_surface() {
    let cursor = RwSignal::new(Cursor::Text);
    let wanted = cursor.clone();
    let mut app = embed(move || panel().size(SIZE).cursor(move || Some(wanted.get())));
    let root = shown(&mut app, 1.0);
    show(&mut app, root);
    assert_eq!(app.cursor(root), Cursor::Default);
    let place = Point { x: 5.0, y: 5.0 };
    app.handle_event(root, InputEvent::pointer_moved(place));
    assert_eq!(app.cursor(root), Cursor::Text);
    cursor.set(Cursor::Hidden);
    show(&mut app, root);
    assert_eq!(app.cursor(root), Cursor::Hidden);
    app.close_surface(root);
    assert_eq!(app.cursor(root), Cursor::Default);
}
