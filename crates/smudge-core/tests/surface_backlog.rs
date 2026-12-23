//! What a surface that draws no frames holds on to.
//!
//! This file is its own test binary so that its counting allocator sees no
//! other test's memory while it measures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::show;
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::WindowAttributes;

/// How many bytes are allocated now.
static HELD: AtomicUsize = AtomicUsize::new(0);

/// A wrapper around the system allocator that counts the bytes it holds.
struct Counting;

// SAFETY: forwarding to the system allocator with an atomic counter update,
// which is thread-safe and keeps the allocator contract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller of this allocator hook guarantees a valid layout,
        // and the system allocator upholds the pointer contract for it.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `pointer` came from `alloc` above with the same layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_surface_without_frames_does_not_pile_up_updates() {
    let width = RwSignal::new(0.0_f32);
    let config = AppConfig {
        viewport: Size::new(100.0, 60.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let bar = || {
        let (wide, shown) = (width.clone(), width.clone());
        panel().child(
            panel()
                .width(move || px(wide.get()))
                .height(px(10.0))
                .child(show(move || shown.get() % 2.0 == 0.0, panel)),
        )
    };
    let mut app = App::new(config, bar);
    let hidden = app.open_surface(WindowAttributes::new(), bar);
    app.surface_mut(hidden.id()).expect("it is open").frame();

    let drive = |app: &mut App, writes: u16| {
        for step in 0..writes {
            width.set(f32::from(step % 90));
            app.frame();
        }
    };
    drive(&mut app, 10_000);
    let settled = HELD.load(Ordering::Relaxed);
    drive(&mut app, 10_000);
    let grown = HELD.load(Ordering::Relaxed).saturating_sub(settled);
    assert!(grown < 20_000, "the hidden surface kept {grown} bytes");

    let settled = HELD.load(Ordering::Relaxed);
    for step in 0..10_000 {
        width.set(f32::from(step % 90_u16));
        app.apply_updates();
    }
    let grown = HELD.load(Ordering::Relaxed).saturating_sub(settled);
    assert!(grown < 20_000, "without a frame it kept {grown} bytes");
    drive(&mut app, 10);

    let mut other = app.surface_mut(hidden.id()).expect("it is open");
    other.frame();
    let mut widths = Vec::new();
    other.visit_nodes(|depth, _, rect| {
        if depth == 1 {
            widths.push(rect.width());
        }
    });
    assert_eq!(widths, [9.0], "it shows the last write");
}
