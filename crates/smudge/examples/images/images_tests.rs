use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::clipboard::{Clipboard as _, CopiedImage, MemoryClipboard};
use smudge::core::input::{GesturePhase, InputEvent, Pointer, PointerButton, PointerId};
use smudge::core::paint::{DisplayItem, PaintOp};
use smudge::core::semantics::Role;
use smudge::core::timer::VirtualClock;

use super::*;

fn painted_images(app: &mut App) -> Vec<(u32, u32, u64)> {
    app.frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Image { image, .. }) => {
                Some((image.width(), image.height(), image.id()))
            }
            _ => None,
        })
        .collect()
}

fn wait_for_gallery(app: &mut App, wake: &Receiver<()>, svg_size: u32) -> Vec<(u32, u32, u64)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let pictures = painted_images(app);
        if missing_file_is_reported(app)
            && pictures.len() == 5
            && pictures
                .iter()
                .any(|&(w, h, _)| (w, h) == (svg_size, svg_size))
        {
            return pictures;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "the demo assets did not reach the frame: {pictures:?}"
        );
        if !app.needs_frame() {
            let _ = wake.recv_timeout(remaining);
        }
    }
}

fn missing_file_is_reported(app: &App) -> bool {
    app.semantics_nodes()
        .iter()
        .any(|node| node.value.as_deref() == Some("image file not found"))
}

#[test]
fn the_gallery_draws_bundled_assets_and_reports_the_missing_file() {
    TextSystem::bundled_only().install();
    let clock = VirtualClock::new(Instant::now());
    let mut app = App::with_clock(
        AppConfig {
            viewport: WINDOW_SIZE,
            scale: 1.0,
            clear_color: CLEAR.into(),
            repaint: RepaintMode::Damage,
        },
        clock.clone().into(),
        gallery,
    );
    let (send, wake) = mpsc::channel();
    app.set_remote_waker(move || {
        let _ = send.send(());
    });
    let first = wait_for_gallery(&mut app, &wake, 96);
    let nodes = app.semantics_nodes();
    let heading = nodes
        .iter()
        .find(|node| {
            node.role == Role::Heading && node.label.as_deref() == Some("Evening on the ridge")
        })
        .expect("the field note has a heading");
    let picture = nodes
        .iter()
        .find(|node| {
            node.role == Role::Image && node.label.as_deref() == Some("A mountain range at sunset")
        })
        .expect("the image is named by its description");
    let caption = nodes
        .iter()
        .find(|node| node.value.as_deref() == Some("Last light over the western ridge."))
        .expect("the field note has a caption");
    assert!(heading.bounds.y1 <= picture.bounds.y0 && picture.bounds.y1 <= caption.bounds.y0);
    assert!(
        nodes
            .iter()
            .any(|node| node.value.as_deref() == Some("3 km out and back"))
    );
    let mountains: Vec<_> = first
        .iter()
        .filter(|&&(w, h, _)| (w, h) == (160, 100))
        .collect();
    assert_eq!(mountains.len(), 3);
    assert_eq!(
        mountains[1].2, mountains[2].2,
        "the byte card and Markdown share a decode"
    );

    let orbit_id = |pictures: &[(u32, u32, u64)]| {
        pictures
            .iter()
            .find(|&&(w, h, _)| (w, h) == (112, 112))
            .expect("the orbit frame draws")
            .2
    };
    clock.advance(Duration::from_millis(90));
    assert_ne!(orbit_id(&painted_images(&mut app)), orbit_id(&first));
    app.set_viewport(WINDOW_SIZE, 2.0);
    let _ = wait_for_gallery(&mut app, &wake, 192);
}

/// Shows a picture of 160 by 100 that zooms.
fn one_picture() -> App {
    App::new(
        AppConfig {
            viewport: WINDOW_SIZE,
            scale: 1.0,
            clear_color: CLEAR.into(),
            repaint: RepaintMode::Damage,
        },
        || {
            panel().align_items(Align::Start).child(zoomable(
                load_image_bytes(MOUNTAINS),
                160.0,
                100.0,
            ))
        },
    )
}

/// Returns where the picture is that is twice as wide now.
fn zoomed(app: &mut App) -> Rect {
    let mut zoomed = None;
    app.visit_nodes(|_, _, rect| {
        if rect.width() == 320.0 {
            zoomed = Some(rect);
        }
    });
    zoomed.expect("the picture is twice as wide")
}

#[test]
fn a_pinch_zooms_a_picture_around_the_place_under_the_fingers() {
    let mut app = one_picture();
    app.frame();
    let finger = |id| Pointer::touch(PointerId(id));
    for (id, x) in [(1, 60.0), (2, 100.0)] {
        app.handle_event(InputEvent::PointerDown {
            position: Point { x, y: 50.0 },
            button: PointerButton::Primary,
            pointer: finger(id),
        });
    }
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 140.0, y: 50.0 },
        pointer: finger(2),
    });
    app.frame();
    let zoomed = zoomed(&mut app);
    assert_eq!((zoomed.x0, zoomed.y0, zoomed.y1), (-60.0, -50.0, 150.0));
}

#[test]
fn a_pinch_on_a_touchpad_zooms_a_picture_around_the_pointer() {
    let mut app = one_picture();
    app.frame();
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 60.0, y: 50.0 },
        pointer: Pointer::MOUSE,
    });
    for (phase, scale) in [
        (GesturePhase::Started, 1.0),
        (GesturePhase::Changed, 1.6),
        (GesturePhase::Changed, 1.25),
        (GesturePhase::Ended, 1.0),
    ] {
        app.handle_event(InputEvent::Pinch { phase, scale });
    }
    app.frame();
    let zoomed = zoomed(&mut app);
    assert_eq!((zoomed.x0, zoomed.y0, zoomed.y1), (-60.0, -50.0, 150.0));
}

#[test]
fn the_frame_shows_a_pasted_picture_and_copies_it() {
    let mut app = App::new(
        AppConfig {
            viewport: WINDOW_SIZE,
            scale: 1.0,
            clear_color: CLEAR.into(),
            repaint: RepaintMode::Damage,
        },
        || panel().child(clipboard_frame()),
    );
    let mut clipboard = MemoryClipboard::default();
    app.set_clipboard(Box::new(clipboard.clone()));
    let picture = Image::from_premultiplied_rgba(30, 20, vec![255; 30 * 20 * 4]);
    let picture = picture.expect("a picture");
    let copy = CopiedImage {
        image: picture.clone(),
        text: None,
        encode: |_| None,
    };
    assert!(clipboard.try_set_image(copy));
    app.frame();
    assert!(painted_images(&mut app).is_empty());
    for pressed in [true, false] {
        let (position, button) = (Point { x: 20.0, y: 20.0 }, PointerButton::Primary);
        let pointer = Pointer::MOUSE;
        app.handle_event(if pressed {
            InputEvent::PointerDown {
                position,
                button,
                pointer,
            }
        } else {
            InputEvent::PointerUp {
                position,
                button,
                pointer,
            }
        });
    }
    app.handle_event(InputEvent::Clipboard(ClipboardAction::Paste));
    app.frame();
    assert_eq!(painted_images(&mut app), [(30, 20, picture.id())]);
    app.handle_event(InputEvent::Clipboard(ClipboardAction::Copy));
    let text = clipboard.get();
    assert_eq!(text.as_deref(), Some("A picture from the Smudge gallery"));
}
