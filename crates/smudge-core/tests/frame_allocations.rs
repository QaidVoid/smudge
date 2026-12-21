//! Allocation checks for idle frames, one-shot channels, warmed layouts and single accessibility marks.
//!
//! This file is its own test binary so that its counting allocator sees no
//! other test's allocations while it measures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smudge_core::animation::Spring;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::channel;
use smudge_core::element::{Element, Layer, Placement};
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorToken;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_test::Harness;

/// How many allocations have been made.
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

/// Total bytes requested, including temporary storage freed before a call returns.
static ALLOCATED_BYTES: AtomicUsize = AtomicUsize::new(0);

/// A wrapper around the system allocator that counts allocations.
struct Counting;

// SAFETY: forwarding to the system allocator with an atomic counter update,
// which is thread-safe and keeps the allocator contract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        ALLOCATED_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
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

/// The settings for the apps under test.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 100.0,
            height: 60.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// Returns how many allocations one idle frame and one frame check of `app`
/// make, after a few frames have warmed its buffers up.
fn idle_frame_allocations(app: &mut App) -> usize {
    for _ in 0..4 {
        let _ = app.frame();
    }
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    let _ = app.frame();
    let _ = app.needs_frame();
    ALLOCATIONS.load(Ordering::Relaxed) - before
}

#[test]
fn frame_allocations_do_not_grow_for_idle_channels_or_layout_roots() {
    let mut plain = App::new(config(), panel);
    let without = idle_frame_allocations(&mut plain);

    let holder = Rc::new(RefCell::new(Vec::new()));
    let slot = Rc::clone(&holder);
    let mut with_channels = App::new(config(), move || {
        for _ in 0..3 {
            slot.borrow_mut().push(channel::channel(|_: u32| {}));
        }
        panel()
    });
    let with = idle_frame_allocations(&mut with_channels);
    assert_eq!(
        with, without,
        "an idle frame with live channels allocates no more than one without"
    );
    assert_eq!(holder.borrow().len(), 3, "the senders stay alive");
    delivering_and_retiring_a_one_shot_does_not_allocate();
    a_layout_pass_does_not_allocate_a_root_list();
    correcting_a_scroll_range_reuses_its_storage();
    idle_covers_sharing_a_clipped_color_source_do_not_allocate();
    accessible_label_changes_reuse_reachability_storage();
}

fn delivering_and_retiring_a_one_shot_does_not_allocate() {
    let mut app = App::new(config(), panel);
    let mut owner = None;
    app.configure(|_| owner = Some(Owner::new()));
    let owner = owner.expect("configure created the channel owner");
    let received = Rc::new(Cell::new(0));
    for request in 1..=8 {
        let count = Rc::clone(&received);
        let sender = owner.with(|| channel::channel(move |value| count.set(value)));
        sender.send(request).expect("the owner is live");
        drop(sender);
        let before = ALLOCATIONS.load(Ordering::Relaxed);
        app.frame();
        let allocated = ALLOCATIONS.load(Ordering::Relaxed) - before;
        assert_eq!(received.get(), request);
        assert_eq!(Rc::strong_count(&received), 1);
        if request > 4 {
            assert_eq!(allocated, 0);
        }
    }
}

/// Compares a warmed resize with a forced repaint that skips layout.
fn a_layout_pass_does_not_allocate_a_root_list() {
    let mut app = App::new(config(), panel);
    let old = config().viewport;
    let resized = Size {
        width: old.width + 1.0,
        ..old
    };
    for viewport in [old, resized, old, resized, old] {
        app.set_viewport(viewport, 1.0);
        app.frame();
    }

    app.set_viewport(old, 1.0);
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    app.frame();
    let without_layout = ALLOCATIONS.load(Ordering::Relaxed) - before;
    assert!(!app.stats().layout_ran);

    app.set_viewport(resized, 1.0);
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    app.frame();
    let with_layout = ALLOCATIONS.load(Ordering::Relaxed) - before;
    assert!(app.stats().layout_ran);
    assert_eq!(
        with_layout, without_layout,
        "a warmed layout needs no extra allocations"
    );
}

/// Compares warmed resizes of views that keep and correct their offsets.
fn correcting_a_scroll_range_reuses_its_storage() {
    struct View(bool);
    impl Widget for View {
        fn scroll_range_child_limit(&self) -> Option<usize> {
            Some(usize::MAX)
        }

        fn scroll_end_laid_out(&self, end: Point) -> Option<Point> {
            self.0.then_some(end)
        }

        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
    }

    let [kept, corrected] = [false, true].map(|corrects| {
        let mut app = App::new(config(), move || {
            Element::new(View(corrects))
                .on_reveal(|_| {})
                .child(panel().height(px(200.0)).shrink(0.0))
        });
        let mut before = 0;
        for round in 0..6 {
            let viewport = Size::new(100.0 + (round % 2) as f32, 60.0);
            app.set_viewport(viewport, 1.0);
            before = ALLOCATIONS.load(Ordering::Relaxed);
            app.frame();
        }
        ALLOCATIONS.load(Ordering::Relaxed) - before
    });
    assert_eq!(corrected, kept);
}

fn idle_covers_sharing_a_clipped_color_source_do_not_allocate() {
    let clip = RwSignal::new(false);
    let clipped = clip.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, || {
        let hosts = [0.0, 30.0].map(|offset| {
            panel().overlay(RwSignal::new(true), Placement::Cover, move || {
                panel()
                    .row()
                    .child(panel().width(px(offset)))
                    .child(panel().class("swatch").width(px(20.0)).height(px(20.0)))
            })
        });
        panel().child(
            panel().height(px(0.0)).clip(move || clipped.get()).child(
                panel()
                    .width(px(80.0))
                    .height(px(30.0))
                    .shrink(0.0)
                    .background(Color::BLACK)
                    .text_color(ColorToken("brand"))
                    .transition(Spring::SMOOTH)
                    .children(hosts),
            ),
        )
    });
    harness.app().add_stylesheet(Stylesheet::parse(
        "covers.css",
        ":root { --brand: red } .swatch { background: currentColor }",
    ));
    harness.frame();
    assert_eq!(harness.pixel(60, 10), Some([0, 0, 0, 255]));
    clip.set(true);
    harness.frame();
    assert_eq!(harness.pixel(60, 10), Some([255; 4]));
    for x in [5, 35] {
        assert_eq!(harness.pixel(x, 5), Some([255, 0, 0, 255]));
    }
    assert_eq!(idle_frame_allocations(harness.app()), 0);
}

fn accessible_label_changes_reuse_reachability_storage() {
    fn label(read: &RwSignal<String>) -> Element<Panel> {
        let read = read.clone();
        panel()
            .role(Role::Label)
            .accessible_label(move || read.get())
    }

    let leaf = |depth| {
        label_change_bytes(true, |read| {
            (0..depth).fold(label(&read), |child, _| panel().child(child))
        })
    };
    let behind_dialog = |overlays, labels| {
        label_change_bytes(false, |read| {
            panel()
                .children((0..labels).map(|_| label(&read)))
                .children(
                    (0..overlays)
                        .map(|_| panel().overlay(RwSignal::new(true), Placement::Cover, panel)),
                )
                .overlay_in(Layer::Dialog, RwSignal::new(true), Placement::Cover, || {
                    panel().role(Role::Dialog)
                })
        })
    };
    assert_eq!(leaf(4), leaf(64));
    for labels in [1, 2] {
        let few = behind_dialog(1, labels);
        let many = behind_dialog(64, labels);
        assert_eq!(few, many);
        assert_eq!(many[1], 0, "a warmed hidden batch reuses its storage");
    }
}

fn label_change_bytes(
    visible: bool,
    build: impl FnOnce(RwSignal<String>) -> Element<Panel>,
) -> [usize; 2] {
    let label = RwSignal::new(String::from("Before"));
    let mut app = App::new(config(), || build(label.clone()));
    app.frame();
    let (id, _) = app.with_a11y_projection(|app, _| {
        let nodes = app.semantics_nodes();
        assert_eq!(nodes.len(), 1);
        assert_eq!(
            nodes[0].role,
            if visible { Role::Label } else { Role::Dialog }
        );
        (nodes[0].id, Some(nodes))
    });

    ["After", "Again"].map(|value| {
        label.set(value.to_owned());
        app.frame();
        assert!(app.has_a11y_changes());
        let before = ALLOCATED_BYTES.load(Ordering::Relaxed);
        let changes = app.take_a11y_changes();
        let bytes = ALLOCATED_BYTES.load(Ordering::Relaxed) - before;
        assert!(!changes.reset && !changes.roots_changed);
        if visible {
            assert_eq!(changes.changed, [id]);
        } else {
            assert!(changes.changed.is_empty());
        }
        bytes
    })
}
