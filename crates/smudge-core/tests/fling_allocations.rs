//! The allocation check for the frames of a flung scroll.
//!
//! This file is its own test binary so that its counting allocator sees no
//! other test's allocations while it measures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{Handled, InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::timer::VirtualClock;
use smudge_core::widget::panel;

/// How many allocations have been made.
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

/// A wrapper around the system allocator that counts allocations.
struct Counting;

// SAFETY: forwarding to the system allocator with an atomic counter update,
// which is thread-safe and keeps the allocator contract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller of this allocator hook guarantees a valid layout,
        // and the system allocator upholds the pointer contract for it.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` came from `alloc` above with the same layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_frame_of_a_fling_allocates_no_more_than_a_wheel_frame() {
    let clock = VirtualClock::new(Instant::now());
    let offset = RwSignal::new(0.0_f32);
    let mut app = App::with_clock(
        AppConfig {
            viewport: Size {
                width: 100.0,
                height: 60.0,
            },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        clock.clone().into(),
        || {
            let (room, write, wheeled, shown) = (
                offset.clone(),
                offset.clone(),
                offset.clone(),
                offset.clone(),
            );
            panel()
                .on_pan(
                    move || Rect::new(0.0, -room.get(), 0.0, 1000.0 - room.get()),
                    move |step| write.update(|offset| *offset += step.y),
                )
                .on_wheel(move |delta| {
                    wheeled.update(|offset| *offset += delta.y);
                    Handled::Yes
                })
                .scroll_offset(move || Point {
                    x: 0.0,
                    y: shown.get(),
                })
                .child(panel().width(px(100.0)).height(px(1000.0)))
        },
    );
    app.frame();
    let at = |y| Point { x: 50.0, y };
    let (button, pointer) = (PointerButton::Primary, Pointer::touch(PointerId(1)));
    app.handle_event(InputEvent::PointerDown {
        position: at(55.0),
        button,
        pointer,
    });
    for step in 1..=4 {
        clock.advance(Duration::from_millis(8));
        app.handle_event(InputEvent::PointerMoved {
            position: at(55.0 - 12.0 * step as f32),
            pointer,
        });
        app.frame();
    }
    app.handle_event(InputEvent::PointerUp {
        position: at(7.0),
        button,
        pointer,
    });
    let mut measure = |wheel: bool| {
        (0..8)
            .map(|_| {
                clock.advance(Duration::from_millis(16));
                let from = offset.get();
                let before = ALLOCATIONS.load(Ordering::Relaxed);
                if wheel {
                    app.handle_event(InputEvent::Wheel {
                        delta: Point { x: 0.0, y: 5.0 },
                    });
                }
                let _ = app.frame();
                let count = ALLOCATIONS.load(Ordering::Relaxed) - before;
                assert_ne!(offset.get(), from, "the frame scrolled");
                count
            })
            .skip(4)
            .max()
    };
    let flung = measure(false);
    let wheeled = measure(true);
    assert!(flung <= wheeled, "{flung:?} against {wheeled:?}");
}
