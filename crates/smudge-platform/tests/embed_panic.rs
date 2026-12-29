//! A panic in the code of an app reaches the host once, and leaves an app that
//! does nothing more.

#![cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Instant;

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::{Capability, SurfaceError, SurfaceId, WindowAttributes};
use smudge_platform::embed::{EmbedError, Embedded, PixelFormat, PixelTarget, Presentation};

const SIZE: Size = Size {
    width: 40.0,
    height: 20.0,
};

fn attributes() -> WindowAttributes {
    WindowAttributes::new().clear_color(Color::WHITE)
}

fn embed<E: IntoElement + 'static>(build: impl FnOnce() -> E + 'static) -> Embedded {
    let several = [Capability::SeveralWindows];
    let mut app = Embedded::new(Instant::now, several, attributes(), build);
    app.configure(root(&app), SIZE, 1.0);
    app
}

fn root(app: &Embedded) -> SurfaceId {
    app.surfaces().next().expect("the app has a surface")
}

fn draw(app: &mut Embedded, surface: SurfaceId) -> Result<Vec<u8>, EmbedError> {
    let mut pixels = vec![0; 40 * 20 * 4];
    let token = app
        .render_cpu(
            surface,
            &mut PixelTarget {
                pixels: &mut pixels,
                width: 40,
                height: 20,
                stride: 160,
                format: PixelFormat::Abgr8888,
                age: 0,
            },
        )?
        .token;
    app.presented(token, Presentation::Shown);
    Ok(pixels)
}

fn click(app: &mut Embedded, surface: SurfaceId) {
    let position = Point { x: 5.0, y: 5.0 };
    let button = PointerButton::Primary;
    for event in [
        InputEvent::pointer_moved(position),
        InputEvent::pointer_down(position, button),
        InputEvent::pointer_up(position, button),
    ] {
        app.handle_event(surface, event);
    }
}

/// Runs `act`, which has to panic, and then checks that the app is over.
fn assert_over(mut app: Embedded, act: impl FnOnce(&mut Embedded, SurfaceId)) {
    let root = root(&app);
    let caught = catch_unwind(AssertUnwindSafe(|| act(&mut app, root)));
    assert!(caught.is_err(), "the panic reaches the host");
    assert!(app.has_panicked());
    click(&mut app, root);
    app.configure(root, Size::new(80.0, 40.0), 2.0);
    app.set_focus(Some(root));
    app.advance();
    app.set_visible(root, false);
    app.target_changed(root);
    assert_eq!(draw(&mut app, root).err(), Some(EmbedError::Panicked));
    let opened = app.open_surface(attributes(), || ((), panel()));
    assert!(matches!(opened, Err(SurfaceError::Lost)));
    app.take_requests();
    assert!(!app.needs_render(root));
    assert_eq!(app.wants_advance(), None);
    app.close_surface(root);
    drop(app);

    let mut next = embed(|| panel().background(Color::BLACK));
    let root = self::root(&next);
    let pixels = draw(&mut next, root).expect("another app on the thread draws");
    assert!(!next.has_panicked());
    assert_eq!(pixels.len(), 40 * 20 * 4);
}

#[test]
fn a_panic_in_a_press_ends_the_app() {
    let app = embed(|| {
        let press = || panic!("a press");
        panel().width(px(40.0)).height(px(20.0)).on_press(press)
    });
    assert_over(app, |app, root| {
        draw(app, root).expect("the first frame is drawn");
        click(app, root);
    });
}

#[test]
fn a_panic_in_an_effect_of_a_frame_ends_the_app() {
    let bad = RwSignal::new(false);
    let write = bad.clone();
    let app = embed(move || {
        panel().background(move || {
            assert!(!bad.get(), "a binding");
            Color::BLACK.into()
        })
    });
    assert_over(app, |app, root| {
        draw(app, root).expect("the first frame is drawn");
        write.set(true);
        draw(app, root).expect("the frame panics");
    });
}

#[test]
fn a_panic_in_the_view_of_a_new_surface_ends_the_app() {
    let app = embed(panel);
    assert_over(app, |app, _| {
        let is_bad = app.has_panicked();
        let build = move || {
            assert!(is_bad, "a view");
            ((), panel())
        };
        let _ = app.open_surface(attributes(), build);
    });
}

#[test]
fn a_panic_of_the_host_beside_the_app_leaves_the_app_alone() {
    let mut app = embed(panel);
    let root = root(&app);
    let caught = catch_unwind(AssertUnwindSafe(|| {
        struct Closing<'a>(&'a mut Embedded, SurfaceId);
        impl Drop for Closing<'_> {
            fn drop(&mut self) {
                self.0.handle_event(self.1, InputEvent::WindowFocus(false));
            }
        }
        let _closing = Closing(&mut app, root);
        panic!("the host");
    }));
    assert!(caught.is_err());
    assert!(!app.has_panicked());
    assert!(draw(&mut app, root).is_ok());
}

#[test]
fn an_app_that_panicked_still_cleans_up_when_it_is_dropped() {
    let cleaned = Rc::new(Cell::new(0));
    let count = Rc::clone(&cleaned);
    let mut app = embed(move || {
        Owner::on_cleanup(move || count.set(count.get() + 1));
        panel()
    });
    let caught = catch_unwind(AssertUnwindSafe(|| app.with_app(|_| panic!("the app"))));
    assert!(caught.is_err() && app.has_panicked());
    assert_eq!(cleaned.get(), 0);
    drop(app);
    assert_eq!(cleaned.get(), 1);
}
