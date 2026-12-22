//! Behavior tests for hit testing, hover and press.
//!
//! Every test drives the same `App::handle_event` a window does, through the
//! harness, and observes the handlers the tree runs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::element::{IntoElement, KeepAlive, show};
use smudge_core::geometry::{Color, Point};
use smudge_core::input::{Drag, Handled, InputEvent, PointerButton};
use smudge_core::reactive::{self, RwSignal, prelude::*};
use smudge_core::style::{Overflow, px};
use smudge_core::widget::panel;
use smudge_core::window::Cursor;
use smudge_test::Harness;

/// A counter shared with a handler.
type Count = Rc<Cell<u32>>;

/// A counter with a handler closure that increments it.
fn press_counter() -> (Count, impl FnMut()) {
    let count = Rc::new(Cell::new(0u32));
    let handler = {
        let count = Rc::clone(&count);
        move || count.set(count.get() + 1)
    };
    (count, handler)
}

/// A log of hover changes, shared between a test and its handler.
type HoverLog = Rc<RefCell<Vec<(&'static str, bool)>>>;

/// A log of hover changes with a handler closure that appends to it.
fn hover_log(name: &'static str) -> (HoverLog, impl FnMut(bool)) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let handler = {
        let log = Rc::clone(&log);
        move |hovered: bool| log.borrow_mut().push((name, hovered))
    };
    (log, handler)
}

/// Wraps a node under test in a plain parent.
///
/// The layout pass sizes the root to the whole viewport, whatever its style
/// says, so a node with a size of its own has to sit under the root.
fn scene(child: impl IntoElement) -> impl IntoElement {
    panel().child(child)
}

#[test]
fn a_click_on_a_panel_presses_it_once() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .background(Color::BLACK)
                .on_press(on_press),
        )
    });
    harness.frame();

    harness.click(Point { x: 10.0, y: 5.0 });
    assert_eq!(presses.get(), 1, "a click inside the panel presses it");

    harness.click(Point { x: 80.0, y: 50.0 });
    assert_eq!(
        presses.get(),
        1,
        "a click outside the panel presses nothing"
    );
}

#[test]
fn pressing_moving_off_and_releasing_does_not_press() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .background(Color::BLACK)
                .on_press(on_press),
        )
    });
    harness.frame();

    let inside = Point { x: 10.0, y: 5.0 };
    let outside = Point { x: 80.0, y: 50.0 };
    harness.event(InputEvent::pointer_down(inside, PointerButton::Primary));
    harness.move_to(outside);
    harness.event(InputEvent::pointer_up(outside, PointerButton::Primary));
    assert_eq!(presses.get(), 0, "the release happened off the panel");

    harness.event(InputEvent::pointer_down(inside, PointerButton::Primary));
    harness.move_to(outside);
    harness.move_to(inside);
    harness.event(InputEvent::pointer_up(inside, PointerButton::Primary));
    assert_eq!(
        presses.get(),
        1,
        "the release happened over the panel again"
    );
}

#[test]
fn a_child_over_its_parent_takes_the_press() {
    let (parent_presses, parent_on_press) = press_counter();
    let (child_presses, child_on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(60.0))
                .background(Color::BLACK)
                .on_press(parent_on_press)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .background(Color::WHITE)
                        .on_press(child_on_press),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 30.0, y: 30.0 });
    assert_eq!(
        child_presses.get(),
        1,
        "the child is painted above the parent"
    );
    assert_eq!(
        parent_presses.get(),
        0,
        "the press does not reach the parent"
    );
}

#[test]
fn a_node_is_not_hit_beyond_its_parents_clip() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel().width(px(40.0)).height(px(40.0)).clip(true).child(
                panel()
                    .width(px(80.0))
                    .height(px(80.0))
                    .background(Color::BLACK)
                    .on_press(on_press),
            ),
        )
    });
    harness.frame();

    harness.click(Point { x: 20.0, y: 10.0 });
    assert_eq!(presses.get(), 1, "the visible part of the child is hit");

    harness.click(Point { x: 60.0, y: 10.0 });
    assert_eq!(
        presses.get(),
        1,
        "the part of the child the parent clips away is not hit"
    );
}

#[test]
fn a_disabled_node_receives_no_presses() {
    let (disabled_presses, disabled_on_press) = press_counter();
    let (enabled_presses, enabled_on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .background(Color::BLACK)
                        .disabled(true)
                        .on_press(disabled_on_press),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .background(Color::rgb(200, 60, 60))
                        .on_press(enabled_on_press),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 20.0, y: 20.0 });
    assert_eq!(disabled_presses.get(), 0, "the disabled node is not hit");

    harness.click(Point { x: 60.0, y: 20.0 });
    assert_eq!(enabled_presses.get(), 1, "the enabled sibling is hit");
}

#[test]
fn moving_between_siblings_swaps_hover_in_order() {
    let (left_log, left_on_hover) = hover_log("left");
    let (right_log, right_on_hover) = hover_log("right");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(20.0))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .background(Color::BLACK)
                        .on_hover(left_on_hover),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .background(Color::WHITE)
                        .on_hover(right_on_hover),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 20.0, y: 10.0 });
    assert_eq!(*left_log.borrow(), [("left", true)]);
    assert!(right_log.borrow().is_empty());

    harness.move_to(Point { x: 60.0, y: 10.0 });
    assert_eq!(*left_log.borrow(), [("left", true), ("left", false)]);
    assert_eq!(*right_log.borrow(), [("right", true)]);
}

#[test]
fn moves_during_a_held_press_stay_with_the_captured_node() {
    let (presses, on_press) = press_counter();
    let (log, on_hover) = hover_log("panel");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .background(Color::BLACK)
                .on_press(on_press)
                .on_hover(on_hover),
        )
    });
    harness.frame();

    let inside = Point { x: 10.0, y: 5.0 };
    let outside = Point { x: 80.0, y: 50.0 };
    harness.move_to(inside);
    assert_eq!(*log.borrow(), [("panel", true)]);

    harness.event(InputEvent::pointer_down(inside, PointerButton::Primary));
    harness.move_to(outside);
    assert_eq!(
        *log.borrow(),
        [("panel", true)],
        "the captured node keeps the pointer while the press is held"
    );

    harness.event(InputEvent::pointer_up(outside, PointerButton::Primary));
    assert_eq!(
        *log.borrow(),
        [("panel", true), ("panel", false)],
        "the pointer follows the cursor again after the release"
    );
    assert_eq!(
        presses.get(),
        0,
        "the release happened off the captured node"
    );
}

#[test]
fn a_press_outside_a_popup_runs_its_outside_handler() {
    let (outside_presses, on_press_outside) = press_counter();
    let (child_presses, child_on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(30.0))
                .height(px(20.0))
                .background(Color::BLACK)
                .on_press_outside(on_press_outside)
                .child(
                    panel()
                        .width(px(10.0))
                        .height(px(10.0))
                        .background(Color::WHITE)
                        .on_press(child_on_press),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 5.0, y: 5.0 });
    assert_eq!(child_presses.get(), 1);
    assert_eq!(
        outside_presses.get(),
        0,
        "a press on a descendant is not outside the popup"
    );

    harness.click(Point { x: 20.0, y: 15.0 });
    assert_eq!(
        outside_presses.get(),
        0,
        "a press on the popup itself is not outside it"
    );

    harness.click(Point { x: 60.0, y: 30.0 });
    assert_eq!(outside_presses.get(), 1, "a press elsewhere is outside");
}

#[test]
fn another_button_during_a_held_press_keeps_the_capture() {
    let (log, on_hover) = hover_log("panel");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .background(Color::BLACK)
                .on_press(|| {})
                .on_hover(on_hover),
        )
    });
    harness.frame();

    let inside = Point { x: 10.0, y: 5.0 };
    let outside = Point { x: 80.0, y: 50.0 };
    harness.move_to(inside);
    harness.event(InputEvent::pointer_down(inside, PointerButton::Primary));
    harness.event(InputEvent::pointer_down(outside, PointerButton::Secondary));

    assert_eq!(
        *log.borrow(),
        [("panel", true)],
        "a secondary press while the primary is held leaves the captured node hovered"
    );
}

#[test]
fn a_press_on_the_content_of_a_disabled_node_runs_none_of_its_handlers() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .on_press(on_press)
                .disabled(true)
                .child(panel().width(px(10.0)).height(px(10.0))),
        )
    });
    harness.frame();

    harness.click(Point { x: 5.0, y: 5.0 });

    assert_eq!(
        presses.get(),
        0,
        "a disabled node swallows a press on its content"
    );
}

fn hover_ancestor_scene(disabled: bool) -> (Harness, impl Fn(bool), HoverLog, HoverLog, Count) {
    let (disabled, set_disabled) = reactive::signal_local(disabled);
    let (parent_log, parent_hover) = hover_log("parent");
    let (child_log, child_hover) = hover_log("child");
    let (presses, press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(parent_hover)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .on_hover(child_hover)
                        .on_press(press),
                ),
        )
    });
    harness.frame();
    (
        harness,
        move |disabled| set_disabled.set(disabled),
        parent_log,
        child_log,
        presses,
    )
}

#[test]
fn disabling_a_stationary_hover_ancestor_does_not_leave_a_stale_exit() {
    let (mut harness, disable, parent, child, _) = hover_ancestor_scene(false);
    let inside = Point { x: 5.0, y: 5.0 };
    let outside = Point { x: 90.0, y: 50.0 };

    harness.move_to(inside);
    disable(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.move_to(outside);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    harness.move_to(inside);
    disable(false);
    harness.frame();
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn an_initially_disabled_ancestor_enters_under_the_stationary_child() {
    let (mut harness, disable, parent, child, _) = hover_ancestor_scene(true);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.move_to(inside);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    disable(false);
    harness.frame();
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn changing_a_captured_childs_ancestor_waits_for_release_to_reconcile_hover() {
    let (mut harness, disable, parent, child, presses) = hover_ancestor_scene(false);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.move_to(inside);
    harness.button_down(inside);
    disable(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(presses.get(), 0);

    harness.button_up(inside);
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    disable(false);
    harness.frame();
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn enabling_a_captured_childs_ancestor_enters_only_on_release() {
    let (mut harness, disable, parent, child, presses) = hover_ancestor_scene(true);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    disable(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.button_up(inside);
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn removing_the_captured_child_does_not_leave_its_disabled_parent_hovered() {
    check_removed_childs_ancestor(false);
}

#[test]
fn disabling_the_parent_after_queuing_captured_child_removal_still_leaves() {
    check_removed_childs_ancestor(true);
}

fn check_removed_childs_ancestor(remove_first: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (shown, show_child) = reactive::signal_local(true);
    let (parent, on_hover) = hover_log("parent");
    let (presses, _) = press_counter();
    let presses_in_view = presses.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .background(Color::WHITE)
                .hover(|panel| panel.background(Color::BLACK))
                .on_hover(on_hover)
                .disabled(move || disabled.get())
                .child(show(
                    move || shown.get(),
                    move || {
                        let presses = presses_in_view.clone();
                        panel()
                            .width(px(24.0))
                            .height(px(24.0))
                            .on_press(move || presses.set(presses.get() + 1))
                    },
                )),
        )
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    let outside = Point { x: 90.0, y: 50.0 };
    let not_hovered = harness.pixel(50, 15);
    harness.button_down(inside);
    if remove_first {
        show_child.set(false);
        disable.set(true);
    } else {
        disable.set(true);
        harness.frame();
        assert_eq!(*parent.borrow(), [("parent", true)]);
        assert_ne!(harness.pixel(50, 15), not_hovered);
        show_child.set(false);
    }
    harness.frame();
    harness.button_up(inside);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(harness.pixel(50, 15), not_hovered);
    assert_eq!(presses.get(), 0);

    harness.move_to(outside);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn a_replacement_primary_press_does_not_keep_the_disabled_ancestor_hovered() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_hover) = hover_log("parent");
    let (child, second_hover) = hover_log("second");
    let (first_presses, first_press) = press_counter();
    let (parent_presses, parent_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .width(px(60.0))
                .height(px(40.0))
                .on_hover(on_hover)
                .on_press(parent_press)
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .on_press(first_press),
                )
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .on_hover(second_hover),
                ),
        )
    });
    harness.frame();
    let first = Point { x: 5.0, y: 5.0 };
    let second = Point { x: 30.0, y: 5.0 };
    harness.button_down(first);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);

    harness.button_down(second);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("second", true)]);
    harness.button_up(second);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(first_presses.get(), 0);
    assert_eq!(parent_presses.get(), 0);
}

#[test]
fn a_disabled_ancestor_does_not_keep_the_pin_of_its_inactive_hover_layout() {
    let (disabled, set_disabled) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(20.0))
                        .height(px(28.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .hover(|patch| patch.width(px(60.0)))
                        .child(panel().grow(1.0).height(px(24.0)).on_hover(on_child)),
                )
                .child(
                    panel()
                        .width(px(35.0))
                        .height(px(26.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    set_disabled.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
    set_disabled.set(false);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn enabling_a_retained_destination_away_from_the_pointer_does_not_hover_it() {
    let move_right = RwSignal::new(false);
    let right_in_view = move_right.clone();
    let destination_disabled = RwSignal::new(true);
    let disabled_in_view = destination_disabled.clone();
    let (destination, on_hover) = hover_log("destination");
    let mut harness = Harness::new(140.0, 60.0, 1.0, move || {
        let shared = KeepAlive::new(|_| panel().width(px(24.0)).height(px(24.0)).on_hover(|_| {}));
        let other = shared.clone();
        let left = right_in_view.clone();
        let right = right_in_view;
        let disabled = disabled_in_view.clone();
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .child(show(move || !left.get(), move || shared.slot("panel"))),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_hover(on_hover)
                        .disabled(move || disabled.get())
                        .child(show(
                            move || right.get(),
                            move || {
                                disabled_in_view.set(false);
                                other.slot("panel")
                            },
                        )),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });

    move_right.set(true);
    harness.frame();
    assert!(!destination_disabled.get());
    assert!(destination.borrow().is_empty());
    harness.move_to(Point { x: 65.0, y: 5.0 });
    assert_eq!(*destination.borrow(), [("destination", true)]);
    harness.move_to(Point { x: 130.0, y: 45.0 });
    assert_eq!(
        *destination.borrow(),
        [("destination", true), ("destination", false)]
    );
}

#[test]
fn removing_the_hover_leaf_during_an_ancestor_capture_preserves_the_live_path() {
    let (disabled, disable) = reactive::signal_local(false);
    let (shown, show_leaf) = reactive::signal_local(true);
    let (parent, on_hover) = hover_log("parent");
    let (presses, press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(on_hover)
                .child(
                    panel()
                        .width(px(35.0))
                        .height(px(28.0))
                        .on_press(press)
                        .child(show(
                            move || shown.get(),
                            || panel().width(px(18.0)).height(px(18.0)).on_hover(|_| {}),
                        )),
                ),
        )
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert_eq!(*parent.borrow(), [("parent", true)]);

    show_leaf.set(false);
    harness.frame();
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(presses.get(), 0);

    harness.button_up(inside);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(presses.get(), 1);
}

#[test]
fn a_retained_inline_pin_does_not_survive_disabling_its_off_pointer_anchor() {
    check_disabled_retained_pin(false);
}

#[test]
fn a_retained_stylesheet_pin_does_not_survive_disabling_its_off_pointer_anchor() {
    check_disabled_retained_pin(true);
}

fn check_disabled_retained_pin(stylesheet: bool) {
    let move_right = RwSignal::new(false);
    let move_in_view = move_right.clone();
    let disabled = RwSignal::new(false);
    let disabled_in_view = disabled.clone();
    let child = Rc::new(RefCell::new(Vec::new()));
    let child_in_view = child.clone();
    let (destination, on_hover) = hover_log("destination");
    let mut harness = Harness::new(140.0, 60.0, 1.0, move || {
        let disable_with_move = disabled_in_view.clone();
        let shared = KeepAlive::new(move |_| {
            let disabled = disabled_in_view.clone();
            let events = child_in_view.clone();
            let anchor = panel()
                .width(px(24.0))
                .height(px(24.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .width(px(16.0))
                        .height(px(16.0))
                        .on_hover(move |inside| events.borrow_mut().push(inside)),
                );
            if stylesheet {
                anchor.style_name("retained-anchor")
            } else {
                anchor.hover(|patch| patch.width(px(32.0)))
            }
        });
        let other = shared.clone();
        let left = move_in_view.clone();
        let right = move_in_view;
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .child(show(move || !left.get(), move || shared.slot("panel"))),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_hover(on_hover)
                        .child(show(
                            move || right.get(),
                            move || {
                                disable_with_move.set(true);
                                other.slot("panel")
                            },
                        )),
                ),
        )
    });
    if stylesheet {
        let sheet = smudge_core::stylesheet::Stylesheet::parse(
            "retained-pin.css",
            "retained-anchor:hover { width: 32px; }",
        );
        assert!(sheet.diagnostics().is_empty());
        harness.app().add_stylesheet(sheet);
    }
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(*child.borrow(), [true]);

    move_right.set(true);
    harness.frame();
    assert!(disabled.get());
    assert_eq!(*child.borrow(), [true, false]);
    assert!(destination.borrow().is_empty());
    harness.move_to(Point { x: 65.0, y: 5.0 });
    assert_eq!(*child.borrow(), [true, false, true]);
    assert_eq!(*destination.borrow(), [("destination", true)]);
}

#[test]
fn enabling_a_former_capture_ancestor_off_pointer_does_not_run_hover() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (parent, on_hover) = hover_log("parent");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(32.0))
                .height(px(28.0))
                .disabled(move || disabled.get())
                .on_hover(on_hover)
                .child(show(
                    move || shown.get(),
                    || panel().width(px(15.0)).height(px(15.0)).on_press(|| {}),
                )),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    let outside = Point { x: 100.0, y: 40.0 };
    harness.move_to(outside);
    assert!(parent.borrow().is_empty());

    show_child.set(false);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    harness.button_up(outside);
    assert!(parent.borrow().is_empty());
}

#[test]
fn removing_capture_releases_a_disabled_ancestors_pin_without_another_event() {
    check_removing_capture_over_sibling(70.0);
}

#[test]
fn removing_capture_retargets_the_sibling_exposed_only_after_final_layout() {
    check_removing_capture_over_sibling(40.0);
}

fn check_removing_capture_over_sibling(x: f32) {
    let (disabled, disable) = reactive::signal_local(false);
    let (shown, show_child) = reactive::signal_local(true);
    let (parent, on_hover) = hover_log("parent");
    let (sibling, sibling_hover) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(20.0))
                        .height(px(32.0))
                        .hover(|patch| patch.width(px(60.0)))
                        .disabled(move || disabled.get())
                        .on_hover(on_hover)
                        .child(show(
                            move || shown.get(),
                            || panel().width(px(15.0)).height(px(15.0)).on_press(|| {}),
                        )),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(32.0))
                        .on_hover(sibling_hover),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    harness.move_to(Point { x, y: 5.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert!(sibling.borrow().is_empty());

    show_child.set(false);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn disabling_a_pinned_inline_hover_retargets_even_without_layout_work() {
    check_pinned_hover_with_unchanged_disabled_geometry(false, false, false, HoverMask::None);
}

#[test]
fn disabling_a_pinned_stylesheet_hover_retargets_even_without_layout_work() {
    check_pinned_hover_with_unchanged_disabled_geometry(true, false, false, HoverMask::None);
}

#[test]
fn a_masked_inline_base_change_does_not_hide_a_lost_hover_pin() {
    check_pinned_hover_with_unchanged_disabled_geometry(false, true, false, HoverMask::None);
}

#[test]
fn a_masked_stylesheet_base_change_does_not_hide_a_lost_hover_pin() {
    check_pinned_hover_with_unchanged_disabled_geometry(true, true, false, HoverMask::None);
}

#[test]
fn disabling_inline_hover_acquired_during_layout_retargets_the_sibling() {
    check_pinned_hover_with_unchanged_disabled_geometry(false, false, true, HoverMask::None);
}

#[test]
fn disabling_stylesheet_hover_acquired_during_layout_retargets_the_sibling() {
    check_pinned_hover_with_unchanged_disabled_geometry(true, true, true, HoverMask::None);
}

#[test]
fn a_masked_child_hover_patch_does_not_keep_the_disabled_parents_pin() {
    check_pinned_hover_with_unchanged_disabled_geometry(false, false, false, HoverMask::Inline);
}

#[test]
fn a_stylesheet_masked_inline_child_does_not_keep_the_disabled_parents_pin() {
    check_pinned_hover_with_unchanged_disabled_geometry(false, false, false, HoverMask::Stylesheet);
}

#[test]
fn equivalent_computed_lengths_do_not_make_a_child_hover_pin() {
    check_pinned_hover_with_unchanged_disabled_geometry(
        false,
        false,
        false,
        HoverMask::EquivalentLengths,
    );
}

#[derive(Clone, Copy)]
enum HoverMask {
    None,
    Inline,
    Stylesheet,
    EquivalentLengths,
    EquivalentToken,
}

fn check_pinned_hover_with_unchanged_disabled_geometry(
    stylesheet: bool,
    changes_base: bool,
    acquire_during_layout: bool,
    masked_child: HoverMask,
) {
    let (disabled, disable) = reactive::signal_local(false);
    let (spacer, move_under_pointer) =
        reactive::signal_local(if acquire_during_layout { 60.0 } else { 0.0 });
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(220.0, 60.0, 1.0, move || {
        let width_state = disabled.clone();
        let child = panel().grow(1.0).height(px(24.0)).on_hover(on_child);
        let child = match masked_child {
            HoverMask::None => child,
            HoverMask::Inline => child
                .hover(|patch| patch.height(px(12.0)))
                .invalid(true)
                .invalid_style(|patch| patch.height(px(24.0))),
            HoverMask::Stylesheet => child
                .hover(|patch| patch.height(px(12.0)))
                .invalid(true)
                .style_name("masked-child"),
            HoverMask::EquivalentLengths => child
                .font_size(px(12.0))
                .height(smudge_core::style::em(2.0))
                .hover(|patch| patch.height(px(24.0))),
            HoverMask::EquivalentToken => child
                .padding(smudge_core::theme::SpaceToken::SMALL)
                .hover(|patch| patch.padding(px(4.0))),
        };
        let parent = panel()
            .row()
            .width(move || {
                px(if changes_base && width_state.get() {
                    20.0
                } else {
                    60.0
                })
            })
            .height(px(28.0))
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.width(px(20.0)))
            .child(child);
        let parent = if stylesheet {
            parent.style_name("pinned-anchor")
        } else {
            parent.hover(|patch| patch.width(px(20.0)))
        };
        scene(
            panel()
                .row()
                .child(panel().width(move || px(spacer.get())).height(px(28.0)))
                .child(parent)
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(26.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    if stylesheet {
        let sheet = smudge_core::stylesheet::Stylesheet::parse(
            "pinned-hover.css",
            "pinned-anchor:hover { width: 20px; }",
        );
        assert!(sheet.diagnostics().is_empty());
        harness.app().add_stylesheet(sheet);
    }
    if matches!(masked_child, HoverMask::Stylesheet) {
        let sheet = smudge_core::stylesheet::Stylesheet::parse(
            "masked-inline-hover.css",
            "masked-child:invalid { height: 24px; }",
        );
        assert!(sheet.diagnostics().is_empty());
        harness.app().add_stylesheet(sheet);
    }
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    if acquire_during_layout {
        assert!(child.borrow().is_empty());
        move_under_pointer.set(0.0);
    }
    assert!(harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    disable.set(true);
    let layout_ran = harness.frame().layout_ran;
    if !matches!(masked_child, HoverMask::EquivalentToken) {
        assert!(!layout_ran);
    }
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn enabling_a_rounded_clipping_ancestor_retargets_before_entering_it() {
    check_rounded_clip_change(true);
}

#[test]
fn disabling_an_ancestor_retargets_after_its_rounded_clip_changes() {
    check_rounded_clip_change(false);
}

fn check_rounded_clip_change(initially_disabled: bool) {
    let (disabled, change_disabled) = reactive::signal_local(initially_disabled);
    let (ancestor, on_ancestor) = hover_log("ancestor");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let square = if initially_disabled { 0.0 } else { 20.0 };
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .corner_radius(20.0 - square)
                .responds_at(|point| point.x > 10.0)
                .disabled(move || disabled.get())
                .disabled_style(move |patch| patch.corner_radius(square))
                .on_hover(on_ancestor)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    if initially_disabled {
        assert!(ancestor.borrow().is_empty());
    } else {
        assert_eq!(*ancestor.borrow(), [("ancestor", true)]);
    }

    change_disabled.set(!initially_disabled);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    if initially_disabled {
        assert!(ancestor.borrow().is_empty());
    } else {
        assert_eq!(
            *ancestor.borrow(),
            [("ancestor", true), ("ancestor", false)]
        );
    }

    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn releasing_a_capture_reconciles_a_paint_only_clip_after_hover_clears() {
    let (disabled, disable) = reactive::signal_local(false);
    let (ancestor, on_ancestor) = hover_log("ancestor");
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .corner_radius(20.0)
                .hover(|patch| patch.corner_radius(0.0))
                .disabled(move || disabled.get())
                .on_hover(on_ancestor)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let middle = Point { x: 20.0, y: 20.0 };
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(middle);
    harness.frame();
    harness.button_down(corner);
    disable.set(true);
    harness.frame();
    assert_eq!(*ancestor.borrow(), [("ancestor", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.button_up(corner);
    assert_eq!(presses.get(), 1, "the painted clip included the release");
    harness.frame();
    assert_eq!(
        *ancestor.borrow(),
        [("ancestor", true), ("ancestor", false)]
    );
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn reenabling_reopens_a_rounded_clip_after_the_hover_path_left() {
    let (disabled, disable) = reactive::signal_local(false);
    let (ancestor, on_ancestor) = hover_log("ancestor");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .on_hover(on_ancestor)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(
        *ancestor.borrow(),
        [("ancestor", true), ("ancestor", false)]
    );

    disable.set(false);
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    assert_eq!(
        *ancestor.borrow(),
        [("ancestor", true), ("ancestor", false), ("ancestor", true)]
    );
}

#[test]
fn a_disabled_style_retests_its_animating_rounded_clip_at_settlement() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    disable.set(true);
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true)],
        "the clip has not moved yet"
    );
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    disable.set(false);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn a_disabled_change_accounts_for_a_rounded_clip_already_animating() {
    check_already_animating_clip_after_disable(false);
}

fn check_already_animating_clip_after_disable(frame_first: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (radius, round) = reactive::signal_local(0.0f32);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .corner_radius(move || radius.get().into())
                .disabled(move || disabled.get())
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    round.set(20.0);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    if frame_first {
        harness.frame();
        assert_eq!(*child.borrow(), [("child", true)]);
    }
    harness.advance(std::time::Duration::from_secs(3));
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn an_intervening_frame_does_not_lose_the_animated_clip_settlement() {
    check_already_animating_clip_after_disable(true);
}

#[test]
fn releasing_back_inside_an_animating_clip_tracks_its_settlement() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    harness.move_to(Point { x: 75.0, y: 5.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.button_up(corner);
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn a_cancelled_up_cannot_move_the_pending_hover_reconciliation() {
    check_cancelled_up_does_not_move_hover(false);
}

#[test]
fn a_cancelled_up_cannot_move_the_completed_hover_reconciliation() {
    check_cancelled_up_does_not_move_hover(true);
}

fn check_cancelled_up_does_not_move_hover(frame_first: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (ancestor, on_ancestor) = hover_log("ancestor");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(25.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_ancestor)
                        .child(
                            panel()
                                .width(px(30.0))
                                .height(px(20.0))
                                .on_hover(on_child)
                                .on_press(|| {}),
                        ),
                )
                .child(
                    panel()
                        .width(px(50.0))
                        .height(px(25.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    let child_spot = Point { x: 5.0, y: 5.0 };
    let sibling_spot = Point { x: 75.0, y: 5.0 };
    harness.frame();
    harness.button_down(child_spot);
    disable.set(true);
    harness.frame();
    harness.app().release_press();
    if frame_first {
        harness.frame();
    }
    harness.button_up(sibling_spot);
    harness.frame();
    assert_eq!(
        *ancestor.borrow(),
        [("ancestor", true), ("ancestor", false)]
    );
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    harness.move_to(sibling_spot);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn a_leave_callback_cannot_reenter_against_the_preprojected_clip() {
    check_clip_after_another_layout_round(false);
}

#[test]
fn a_leave_callback_cannot_reenter_against_an_already_settled_clip() {
    check_clip_after_another_layout_round(true);
}

fn check_clip_after_another_layout_round(animated: bool) {
    let (disabled, change_disabled) = reactive::signal_local(!animated);
    let (radius, change_radius) = reactive::signal_local(if animated { 0.0f32 } else { 20.0f32 });
    let (child_width, resize_child) = reactive::signal_local(40.0f32);
    let (child, mut on_child) = hover_log("child");
    let (ancestor, on_ancestor) = hover_log("ancestor");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(move || radius.get().into())
            .disabled(move || disabled.get())
            .responds_at(|point| point.x > 10.0)
            .on_hover(on_ancestor)
            .child(
                panel()
                    .width(move || px(child_width.get()))
                    .height(px(40.0))
                    .on_hover(move |over| {
                        on_child(over);
                        if !over {
                            resize_child.set(35.0);
                        }
                    }),
            );
        scene(if animated {
            parent.transition(smudge_core::animation::Spring::SMOOTH)
        } else {
            parent.disabled_style(|patch| patch.corner_radius(0.0))
        })
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    if animated {
        change_radius.set(20.0);
        harness.frame();
        change_disabled.set(true);
        harness.advance(std::time::Duration::from_secs(3));
    } else {
        change_disabled.set(false);
        harness.frame();
    }
    assert!(harness.app().stats().layout_ran);
    if animated {
        assert_eq!(
            *ancestor.borrow(),
            [("ancestor", true), ("ancestor", false)]
        );
    } else {
        assert!(ancestor.borrow().is_empty());
    }
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn leaving_during_capture_does_not_forget_the_disabled_ancestors_moving_clip() {
    check_reentering_capture_with_a_disabled_animating_clip(true);
}

#[test]
fn leaving_during_a_hover_only_hold_does_not_forget_the_ancestors_moving_clip() {
    check_reentering_capture_with_a_disabled_animating_clip(false);
}

fn check_reentering_capture_with_a_disabled_animating_clip(press: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let child = panel().width(px(40.0)).height(px(40.0)).on_hover(on_child);
        let child = if press {
            child.on_press(on_press)
        } else {
            child
        };
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .child(child),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    harness.event(InputEvent::pointer_left());
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    harness.button_up(corner);
    harness.frame();
    assert_eq!(presses.get(), u32::from(press));
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );

    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [
            ("child", true),
            ("child", false),
            ("child", true),
            ("child", false)
        ]
    );
}

#[test]
fn a_leave_callback_cannot_restore_hover_by_scrolling_under_the_old_clip() {
    let (disabled, enable) = reactive::signal_local(true);
    let (offset, scroll) = reactive::signal_local(0.0f32);
    let (child, mut on_child) = hover_log("child");
    let (parent, on_parent) = hover_log("parent");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Scroll)
                .corner_radius(20.0)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(0.0))
                .scroll_offset(move || Point {
                    x: offset.get(),
                    y: 0.0,
                })
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(40.0))
                        .shrink(0.0)
                        .on_hover(move |inside| {
                            on_child(inside);
                            if !inside {
                                scroll.set(1.0);
                            }
                        }),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    enable.set(false);
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn cancelling_a_capture_does_not_project_an_ordinary_fixed_hover_radius() {
    check_release_preserves_ordinary_hover_radius(false, true);
}

#[test]
fn cancelling_a_capture_does_not_arm_an_ordinary_hover_radius_spring() {
    check_release_preserves_ordinary_hover_radius(true, true);
}

#[test]
fn a_normal_up_does_not_arm_an_ordinary_hover_radius_spring() {
    check_release_preserves_ordinary_hover_radius(true, false);
}

fn check_release_preserves_ordinary_hover_radius(animated: bool, cancel: bool) {
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .hover(|patch| patch.corner_radius(20.0))
            .responds_at(|point| point.x > 10.0)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_hover(on_child)
                    .on_press(|| {}),
            );
        scene(if animated {
            parent.transition(smudge_core::animation::Spring::SMOOTH)
        } else {
            parent
        })
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    if animated {
        harness.frame();
    }
    if cancel {
        harness.app().release_press();
    } else {
        harness.button_up(corner);
    }
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    if animated {
        harness.advance(std::time::Duration::from_secs(3));
        harness.frame();
        assert_eq!(*child.borrow(), [("child", true)]);
    }
}

#[test]
fn a_settling_clip_does_not_retest_unrelated_hover_rounding_after_a_move() {
    let (disabled, disable) = reactive::signal_local(false);
    let (second, on_second) = hover_log("second");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .transition(smudge_core::animation::Spring::SMOOTH)
                        .disabled(move || disabled.get())
                        .disabled_style(|patch| patch.corner_radius(20.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(|_| {})),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_second)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.move_to(Point { x: 41.0, y: 1.0 });
    harness.frame();
    assert_eq!(*second.borrow(), [("second", true)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn a_new_pointer_move_does_not_project_unrelated_hover_before_cancellation_settles() {
    let (disabled, disable) = reactive::signal_local(false);
    let (next, on_next) = hover_log("next");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || disabled.get())
                        .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {})),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_next)),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.app().release_press();

    harness.move_to(Point { x: 41.0, y: 1.0 });
    assert_eq!(*next.borrow(), [("next", true)]);
    harness.frame();
    assert_eq!(*next.borrow(), [("next", true)]);
}

#[test]
fn a_new_move_under_a_disabled_common_parent_preserves_ordinary_child_hover() {
    let (disabled, disable) = reactive::signal_local(false);
    let (next, on_next) = hover_log("next");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {})),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_next)),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.app().release_press();

    harness.move_to(Point { x: 41.0, y: 1.0 });
    assert_eq!(*next.borrow(), [("next", true)]);
    harness.frame();
    assert_eq!(*next.borrow(), [("next", true)]);
}

#[test]
fn opening_an_old_rounded_clip_keeps_hover_after_an_enter_resizes_the_child() {
    let (disabled, enable) = reactive::signal_local(true);
    let (width, shrink) = reactive::signal_local(40.0f32);
    let (child, mut on_child) = hover_log("child");
    let (parent, on_parent) = hover_log("parent");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .corner_radius(20.0)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.overflow(Overflow::Clip))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(move || px(width.get()))
                        .height(px(40.0))
                        .on_hover(move |over| {
                            on_child(over);
                            if over {
                                shrink.set(35.0);
                            }
                        }),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert!(child.borrow().is_empty());
    assert!(parent.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_disabled_clip_behind_the_hovered_card_does_not_retest_the_card() {
    let (disabled, disable) = reactive::signal_local(false);
    let (top, on_top) = hover_log("top");
    let mut harness = Harness::new(110.0, 70.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .disabled(move || disabled.get())
                        .disabled_style(|patch| patch.corner_radius(20.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(|_| {})),
                )
                .child(
                    panel()
                        .absolute()
                        .inset(smudge_core::style::Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_top)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*top.borrow(), [("top", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*top.borrow(), [("top", true)]);
}

#[test]
fn a_small_external_rounding_change_does_not_retest_its_later_hover_radius() {
    check_external_rounded_clip_followed_by_self_hover(false);
}

#[test]
fn a_hover_spring_does_not_take_over_a_preexisting_eligibility_retest() {
    check_external_rounded_clip_followed_by_self_hover(true);
}

fn check_external_rounded_clip_followed_by_self_hover(animated: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let (width, resize) = reactive::signal_local(40.0f32);
    let (parent, mut on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(1.0)
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.corner_radius(0.0))
            .hover(|patch| patch.corner_radius(20.0))
            .responds_at(|point| point.x > 10.0)
            .on_hover(move |over| {
                on_parent(over);
                if over {
                    resize.set(35.0);
                }
            })
            .child(
                panel()
                    .width(move || px(width.get()))
                    .height(px(40.0))
                    .on_hover(on_child),
            );
        scene(if animated {
            parent.transition(smudge_core::animation::Spring::SMOOTH)
        } else {
            parent
        })
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    enable.set(false);
    harness.frame();
    if animated {
        harness.advance(std::time::Duration::from_secs(3));
        harness.frame();
    }
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn an_unrelated_disabled_clip_does_not_delay_ordinary_release_hover() {
    let (disabled, disable) = reactive::signal_local(false);
    let (first, on_first) = hover_log("first");
    let (second, on_second) = hover_log("second");
    let heard_by_release = second.clone();
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_press(|| {})
                        .on_hover(on_first)
                        .on_pointer_up(move |_| {
                            assert_eq!(*heard_by_release.borrow(), [("second", true)]);
                        }),
                )
                .child(panel().width(px(40.0)).height(px(20.0)).on_hover(on_second))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .overflow(Overflow::Clip)
                        .disabled(move || disabled.get())
                        .disabled_style(|patch| patch.corner_radius(8.0)),
                ),
        )
    });
    let inside = Point { x: 10.0, y: 5.0 };
    let next = Point { x: 60.0, y: 5.0 };
    harness.frame();
    harness.button_down(inside);
    disable.set(true);
    harness.frame();
    harness.move_to(next);
    harness.button_up(next);
    harness.move_to(inside);
    harness.frame();
    assert_eq!(
        *first.borrow(),
        [("first", true), ("first", false), ("first", true)]
    );
    assert_eq!(*second.borrow(), [("second", true), ("second", false)]);
}

#[test]
fn a_childless_disabled_clip_does_not_delay_an_underlying_release() {
    let (disabled, disable) = reactive::signal_local(false);
    let (first, on_first) = hover_log("first");
    let (second, on_second) = hover_log("second");
    let heard_by_release = second.clone();
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_press(|| {})
                        .on_hover(on_first)
                        .on_pointer_up(move |_| {
                            assert_eq!(*heard_by_release.borrow(), [("second", true)]);
                        }),
                )
                .child(panel().width(px(40.0)).height(px(20.0)).on_hover(on_second))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .absolute()
                        .inset(smudge_core::style::Edges {
                            top: px(0.0),
                            right: px(0.0),
                            bottom: px(0.0),
                            left: px(40.0),
                        })
                        .overflow(Overflow::Clip)
                        .disabled(move || disabled.get())
                        .disabled_style(|patch| patch.corner_radius(8.0)),
                ),
        )
    });
    let inside = Point { x: 10.0, y: 5.0 };
    let next = Point { x: 60.0, y: 5.0 };
    harness.frame();
    harness.button_down(inside);
    disable.set(true);
    harness.frame();
    harness.move_to(next);
    harness.button_up(next);
    harness.move_to(inside);
    harness.frame();
    assert_eq!(
        *first.borrow(),
        [("first", true), ("first", false), ("first", true)]
    );
    assert_eq!(*second.borrow(), [("second", true), ("second", false)]);
}

#[test]
fn a_disabled_border_change_uses_the_new_inner_rounding_for_hover() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(60.0))
                .overflow(Overflow::Clip)
                .corner_radius(20.0)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.border(5.0))
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    let corner = Point { x: 10.0, y: 10.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn disabled_clipping_checks_final_geometry_outside_the_previous_ancestor_rect() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .width(px(20.0))
                .height(px(40.0))
                .corner_radius(20.0)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.width(px(40.0)).overflow(Overflow::Clip))
                .child(
                    panel()
                        .absolute()
                        .inset(smudge_core::style::Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child),
                ),
        )
    });
    let corner = Point { x: 39.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn disabling_an_ancestor_retests_rounding_changed_by_implicit_focus_loss() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .focusable()
                .corner_radius(20.0)
                .focused(|patch| patch.corner_radius(0.0))
                .disabled(move || disabled.get())
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.press_key(smudge_core::input::Key::Tab);
    assert!(harness.app().focused().is_some());
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert!(harness.app().focused().is_none());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn a_bound_radius_before_the_disabled_binding_uses_the_final_hover_clip() {
    check_bound_radius_and_disabled_change(false);
}

#[test]
fn a_bound_radius_after_the_disabled_binding_uses_the_final_hover_clip() {
    check_bound_radius_and_disabled_change(true);
}

fn check_bound_radius_and_disabled_change(disabled_first: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let radius_state = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .responds_at(|point| point.x > 10.0)
            .on_hover(on_parent)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child));
        let round = move || {
            smudge_core::theme::RadiusValue::Literal(if radius_state.get() { 0.0 } else { 20.0 })
        };
        let disabled = move || disabled.get();
        scene(if disabled_first {
            parent.disabled(disabled).corner_radius(round)
        } else {
            parent.corner_radius(round).disabled(disabled)
        })
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn reopening_a_bound_clip_restores_stationary_hover_when_radius_was_bound_first() {
    check_reenabled_bound_clip(false);
}

#[test]
fn reopening_a_bound_clip_restores_stationary_hover_when_disabled_was_bound_first() {
    check_reenabled_bound_clip(true);
}

fn check_reenabled_bound_clip(disabled_first: bool) {
    let (disabled, change_disabled) = reactive::signal_local(false);
    let radius_state = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .responds_at(|point| point.x > 10.0)
            .on_hover(on_parent)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child));
        let round = move || {
            smudge_core::theme::RadiusValue::Literal(if radius_state.get() { 20.0 } else { 0.0 })
        };
        let disabled = move || disabled.get();
        scene(if disabled_first {
            parent.disabled(disabled).corner_radius(round)
        } else {
            parent.corner_radius(round).disabled(disabled)
        })
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    change_disabled.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    change_disabled.set(false);
    harness.frame();
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn a_new_move_does_not_inherit_an_already_painted_clip_change_on_the_same_ancestor() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .corner_radius(1.0)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(0.0))
                .hover(|patch| patch.corner_radius(20.0))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(|| {}),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    harness.button_up(corner);
    harness.move_to(corner);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn hiding_a_disabled_clip_does_not_require_its_unpainted_radius_token() {
    let (disabled, hide) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| {
                    patch
                        .hidden(true)
                        .corner_radius(smudge_core::theme::RadiusToken("absent-hidden-test-token"))
                })
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    hide.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn a_settling_shared_clip_does_not_retest_hover_inside_both_shapes() {
    let (disabled, disable) = reactive::signal_local(false);
    let (second, on_second) = hover_log("second");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .width(px(80.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(|_| {}))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_second)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.move_to(Point { x: 41.0, y: 1.0 });
    harness.frame();
    assert_eq!(*second.borrow(), [("second", true)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn releasing_the_parent_capture_tracks_an_off_chain_clip_with_radius_bound_first() {
    check_releasing_parent_capture_over_reopening_clip(false);
}

#[test]
fn releasing_the_parent_capture_tracks_an_off_chain_clip_with_disabled_bound_first() {
    check_releasing_parent_capture_over_reopening_clip(true);
}

fn check_releasing_parent_capture_over_reopening_clip(disabled_first: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let radius_state = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .transition(smudge_core::animation::Spring::SMOOTH)
            .responds_at(|point| point.x > 10.0)
            .on_hover(on_parent)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child));
        let round = move || {
            smudge_core::theme::RadiusValue::Literal(if radius_state.get() { 20.0 } else { 0.0 })
        };
        let disabled = move || disabled.get();
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .on_press(on_press)
                .child(if disabled_first {
                    parent.disabled(disabled).corner_radius(round)
                } else {
                    parent.corner_radius(round).disabled(disabled)
                }),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(child.borrow().is_empty());

    harness.button_up(corner);
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert!(child.borrow().is_empty());
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_new_move_after_release_keeps_an_unsettled_bound_clip_check() {
    let (disabled, disable) = reactive::signal_local(false);
    let radius_state = disabled.clone();
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .corner_radius(move || {
                    smudge_core::theme::RadiusValue::Literal(if radius_state.get() {
                        20.0
                    } else {
                        0.0
                    })
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    disable.set(true);
    harness.frame();

    harness.button_up(corner);
    harness.move_to(corner);
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn returning_after_an_outside_release_keeps_the_unsettled_clip_check() {
    let (disabled, disable) = reactive::signal_local(false);
    let radius_state = disabled.clone();
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .corner_radius(move || {
                    smudge_core::theme::RadiusValue::Literal(if radius_state.get() {
                        20.0
                    } else {
                        0.0
                    })
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    disable.set(true);
    harness.frame();

    harness.button_up(Point { x: 75.0, y: 5.0 });
    harness.frame();
    harness.move_to(corner);
    harness.frame();
    assert_eq!(presses.get(), 0);
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [
            ("child", true),
            ("child", false),
            ("child", true),
            ("child", false)
        ]
    );
}

#[test]
fn reprojecting_to_the_painted_clip_replaces_the_old_pending_radius() {
    let (disabled, change_disabled) = reactive::signal_local(false);
    let observed = disabled.clone();
    let reopen = change_disabled.clone();
    let (width, shrink) = reactive::signal_local(40.0f32);
    let (parent, on_parent) = hover_log("parent");
    let (child, mut on_child) = hover_log("child");
    let entries = Cell::new(0);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || observed.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(move || px(width.get()))
                        .height(px(40.0))
                        .on_hover(move |inside| {
                            on_child(inside);
                            if inside {
                                if entries.replace(entries.get() + 1) > 0 {
                                    shrink.set(35.0);
                                }
                            } else {
                                reopen.set(false);
                            }
                        }),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    change_disabled.set(true);
    harness.frame();
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn an_already_painted_clip_that_still_excludes_its_child_does_not_delay_release() {
    let (disabled, disable) = reactive::signal_local(false);
    let (first, on_first) = hover_log("first");
    let (second, on_second) = hover_log("second");
    let heard_by_release = second.clone();
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_press(|| {})
                        .on_hover(on_first)
                        .on_pointer_up(move |_| {
                            assert_eq!(*heard_by_release.borrow(), [("second", true)]);
                        }),
                )
                .child(panel().width(px(40.0)).height(px(20.0)).on_hover(on_second))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .absolute()
                        .inset(smudge_core::style::Edges {
                            top: px(0.0),
                            right: px(0.0),
                            bottom: px(0.0),
                            left: px(40.0),
                        })
                        .overflow(Overflow::Clip)
                        .corner_radius(8.0)
                        .disabled(move || disabled.get())
                        .disabled_style(|p| p.corner_radius(10.0))
                        .child(panel().width(px(40.0)).height(px(20.0)).on_hover(|_| {})),
                ),
        )
    });
    let inside = Point { x: 10.0, y: 5.0 };
    let next = Point { x: 41.0, y: 1.0 };
    harness.frame();
    harness.button_down(inside);
    disable.set(true);
    harness.frame();
    harness.move_to(next);
    harness.button_up(next);
    harness.move_to(inside);
    harness.frame();
    assert_eq!(
        *first.borrow(),
        [("first", true), ("first", false), ("first", true)]
    );
    assert_eq!(*second.borrow(), [("second", true), ("second", false)]);
}

#[test]
fn a_clip_hidden_by_layout_does_not_require_an_intermediate_unpainted_radius() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hidden, hide) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .hidden(move || hidden.get())
                .disabled_style(|p| {
                    p.width(px(35.0))
                        .corner_radius(smudge_core::theme::RadiusToken("absent-layout-clip-token"))
                })
                .on_layout(move |rect| {
                    if rect.width() == 35.0 {
                        hide.set(true);
                    }
                })
                .child(panel().width(px(30.0)).height(px(30.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn reversing_an_eligibility_clip_keeps_the_last_projected_switch_point() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(20.0))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);

    disable.set(false);
    harness.advance(std::time::Duration::from_millis(200));
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
}

#[test]
fn a_new_move_after_release_keeps_the_already_moving_disabled_clip_check() {
    let (disabled, disable) = reactive::signal_local(false);
    let (rounding, round) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(smudge_core::animation::Spring::SMOOTH)
                .disabled(move || disabled.get())
                .corner_radius(move || {
                    smudge_core::theme::RadiusValue::Literal(if rounding.get() {
                        20.0
                    } else {
                        0.0
                    })
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    round.set(true);
    harness.frame();

    disable.set(true);
    harness.frame();
    harness.button_up(corner);
    harness.move_to(Point { x: 2.0, y: 1.0 });
    harness.frame();
    assert_eq!(presses.get(), 1);
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn a_layout_callback_refreshes_the_pending_clip_when_a_bound_radius_changes() {
    let (disabled, enable) = reactive::signal_local(true);
    let (radius, round) = reactive::signal_local(0.0f32);
    let (width, shrink) = reactive::signal_local(30.0f32);
    let update_radius = round.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(35.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.width(px(40.0)))
                .corner_radius(move || smudge_core::theme::RadiusValue::Literal(radius.get()))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .on_layout(move |rect| {
                    if rect.width() == 35.0 {
                        round.set(0.0);
                        shrink.set(25.0);
                    }
                })
                .child(
                    panel()
                        .width(move || px(width.get()))
                        .height(px(40.0))
                        .on_hover(on_child),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    enable.set(false);
    update_radius.set(20.0);
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    assert_eq!(*parent.borrow(), [("parent", true)]);
}

#[test]
fn an_equivalent_theme_spacing_token_does_not_pin_inline_hover() {
    check_pinned_hover_with_unchanged_disabled_geometry(
        false,
        false,
        false,
        HoverMask::EquivalentToken,
    );
}

#[test]
fn an_equivalent_theme_spacing_token_does_not_pin_stylesheet_hover() {
    check_pinned_hover_with_unchanged_disabled_geometry(
        true,
        false,
        false,
        HoverMask::EquivalentToken,
    );
}

#[test]
fn closing_an_overlay_during_unpin_does_not_retarget_against_old_geometry() {
    check_overlay_closure_during_unpin(false);
}

#[test]
fn an_overlay_finishing_its_exit_does_not_retarget_against_old_geometry() {
    check_overlay_closure_during_unpin(true);
}

fn check_overlay_closure_during_unpin(finishes_exit: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let shown = RwSignal::new(true);
    let set_shown = shown.clone();
    let shown_in_view = shown.clone();
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 110.0, 1.0, move || {
        scene(
            panel()
                .column()
                .child(
                    panel()
                        .row()
                        .child(
                            panel()
                                .row()
                                .width(px(60.0))
                                .height(px(30.0))
                                .hover(|patch| patch.width(px(20.0)))
                                .disabled(move || disabled.get())
                                .on_hover(move |inside| {
                                    if !inside {
                                        set_shown.set(false);
                                    }
                                })
                                .child(panel().grow(1.0).height(px(24.0)).on_hover(on_child)),
                        )
                        .child(
                            panel()
                                .width(px(70.0))
                                .height(px(26.0))
                                .on_hover(on_sibling),
                        ),
                )
                .child(panel().width(px(24.0)).height(px(24.0)).overlay(
                    shown_in_view,
                    smudge_core::element::Placement::Below,
                    move || {
                        let popup = panel()
                            .width(px(24.0))
                            .height(px(24.0))
                            .background(Color::BLACK);
                        if finishes_exit {
                            popup.exit(smudge_core::animation::Spring::SMOOTH)
                        } else {
                            popup
                        }
                    },
                )),
        )
    });
    harness.app().set_reduced_motion(true);
    harness.frame();
    assert!(shown.get());
    harness.move_to(Point { x: 40.0, y: 5.0 });
    assert!(harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    if finishes_exit {
        shown.set(false);
        harness.frame();
        assert_eq!(*child.borrow(), [("child", true)]);
        assert!(sibling.borrow().is_empty());
    }
    disable.set(true);
    harness.frame();
    assert!(!shown.get());
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_hover_leave_can_reenable_its_own_stationary_ancestor_in_the_same_frame() {
    let disabled = RwSignal::new(false);
    let state = disabled.clone();
    let (parent, mut on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let reenable = state.clone();
        scene(
            panel()
                .width(px(60.0))
                .height(px(28.0))
                .disabled(move || state.get())
                .on_hover(move |inside| {
                    on_parent(inside);
                    if !inside {
                        reenable.set(false);
                    }
                })
                .child(panel().width(px(20.0)).height(px(18.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(*parent.borrow(), [("parent", true)]);
    disabled.set(true);
    harness.frame();
    assert!(!disabled.get());
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_hover_leave_can_enable_a_second_stationary_ancestor_before_the_retest() {
    let outer_disabled = RwSignal::new(false);
    let inner_disabled = RwSignal::new(true);
    let (outer_state, inner_state) = (outer_disabled.clone(), inner_disabled.clone());
    let (outer, mut on_outer) = hover_log("outer");
    let (inner, on_inner) = hover_log("inner");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let enable_inner = inner_state.clone();
        scene(
            panel()
                .width(px(60.0))
                .height(px(28.0))
                .disabled(move || outer_state.get())
                .on_hover(move |inside| {
                    on_outer(inside);
                    if !inside {
                        enable_inner.set(false);
                    }
                })
                .child(
                    panel()
                        .width(px(35.0))
                        .height(px(22.0))
                        .disabled(move || inner_state.get())
                        .on_hover(on_inner)
                        .child(panel().width(px(20.0)).height(px(18.0)).on_hover(on_child)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert!(inner.borrow().is_empty());
    outer_disabled.set(true);
    harness.frame();
    assert!(!inner_disabled.get());
    assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    assert_eq!(*inner.borrow(), [("inner", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn reenabling_a_parent_that_becomes_hidden_never_enters_it() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(28.0))
                .hidden(true)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.hidden(false))
                .on_hover(on_parent)
                .child(panel().width(px(20.0)).height(px(18.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn reenabling_a_parent_cannot_create_a_pin_outside_its_final_bounds() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(20.0))
                        .height(px(28.0))
                        .hover(|patch| patch.width(px(10.0)))
                        .disabled(move || disabled.get())
                        .disabled_style(|patch| patch.width(px(60.0)))
                        .on_hover(on_parent)
                        .child(panel().grow(1.0).height(px(20.0)).on_hover(on_child)),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(25.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn releasing_capture_does_not_briefly_hover_the_sibling_under_old_geometry() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let (presses, press) = press_counter();
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(30.0))
                        .hover(|patch| patch.width(px(20.0)))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(
                            panel()
                                .grow(1.0)
                                .height(px(24.0))
                                .on_hover(on_child)
                                .on_press(press),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(26.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    let released = Point { x: 40.0, y: 5.0 };
    harness.move_to(released);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    harness.button_up(released);
    harness.frame();
    assert_eq!(presses.get(), 0);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());
}

#[test]
fn a_release_over_the_sibling_does_not_keep_the_childs_stationary_pin() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let (presses, press) = press_counter();
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(30.0))
                        .hover(|patch| patch.width(px(20.0)))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(
                            panel()
                                .grow(1.0)
                                .height(px(24.0))
                                .hover(|patch| patch.height(px(18.0)))
                                .on_hover(on_child)
                                .on_press(press),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(26.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    let released = Point { x: 70.0, y: 5.0 };
    harness.move_to(released);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    harness.button_up(released);
    harness.frame();
    assert_eq!(presses.get(), 0);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn reenable_followed_by_an_ordinary_width_update_never_admits_off_pointer_hover() {
    let (disabled, enable) = reactive::signal_local(true);
    let (wide, shrink) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .disabled(move || disabled.get())
                        .width(move || px(if wide.get() { 60.0 } else { 20.0 }))
                        .height(px(28.0))
                        .hover(|patch| patch.width(px(10.0)))
                        .on_hover(on_parent)
                        .child(panel().grow(1.0).height(px(20.0)).on_hover(on_child)),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(25.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());

    enable.set(false);
    shrink.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn a_newly_effective_stylesheet_hover_pin_keeps_the_stationary_child_entered() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(120.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(30.0))
                .style_name("hover-shell")
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(panel().style_name("hover-tile").on_hover(on_child)),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "conditional-pin.css",
        "hover-tile { width: 60px; height: 24px; background: black; } hover-shell:disabled hover-tile:hover { width: 20px; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(harness.pixel(40, 5), Some([0, 0, 0, 255]));

    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_ne!(harness.pixel(40, 5), Some([0, 0, 0, 255]));
}

#[test]
fn enabling_before_a_scroll_does_not_hover_the_old_child_path() {
    let (disabled, enable) = reactive::signal_local(true);
    let (offset, scroll) = reactive::signal_local(Point::default());
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .width(px(40.0))
                .height(px(28.0))
                .overflow(Overflow::Scroll)
                .scroll_offset(move || offset.get())
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(28.0))
                        .shrink(0.0)
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(panel().width(px(30.0)).height(px(24.0)).on_hover(on_child)),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(28.0))
                        .shrink(0.0)
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());

    enable.set(false);
    reactive::flush();
    scroll.set(Point { x: 40.0, y: 0.0 });
    assert!(!harness.frame().layout_ran);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn enabling_does_not_keep_a_child_pin_masked_by_a_later_base_update() {
    let (disabled, enable) = reactive::signal_local(true);
    let (wide, shrink) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .height(px(28.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(
                            panel()
                                .width(move || px(if wide.get() { 60.0 } else { 20.0 }))
                                .height(px(24.0))
                                .hover(|patch| patch.width(px(20.0)))
                                .on_hover(on_child),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(28.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    assert!(harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());

    enable.set(false);
    reactive::flush();
    shrink.set(false);
    assert!(!harness.frame().layout_ran);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn enabling_then_closing_an_overlay_hovers_the_uncovered_control() {
    let disabled = RwSignal::new(true);
    let open = RwSignal::new(true);
    let (popup_disabled, popup_open) = (disabled.clone(), open.clone());
    let (host, on_host) = hover_log("host");
    let (popup, popup_hover) = hover_log("popup");
    let (child, child_hover) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let popup_hover = Rc::new(RefCell::new(popup_hover));
        let child_hover = Rc::new(RefCell::new(child_hover));
        scene(
            panel()
                .width(px(50.0))
                .height(px(28.0))
                .on_hover(on_host)
                .overlay(
                    popup_open,
                    smudge_core::element::Placement::Cover,
                    move || {
                        let (popup_hover, child_hover) = (popup_hover.clone(), child_hover.clone());
                        let disabled = popup_disabled.clone();
                        panel()
                            .disabled(move || disabled.get())
                            .on_hover(move |inside| (popup_hover.borrow_mut())(inside))
                            .child(
                                panel()
                                    .width(px(35.0))
                                    .height(px(24.0))
                                    .on_hover(move |inside| (child_hover.borrow_mut())(inside)),
                            )
                    },
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(popup.borrow().is_empty());
    assert!(host.borrow().is_empty());

    disabled.set(false);
    reactive::flush();
    open.set(false);
    assert!(!harness.frame().layout_ran);
    assert!(popup.borrow().is_empty());
    assert_eq!(*host.borrow(), [("host", true)]);
}

#[test]
fn removing_a_hovered_child_retests_the_surviving_slots_response_region() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (slot, on_slot) = hover_log("slot");
    let (child, child_hover) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let child_hover = Rc::new(RefCell::new(child_hover));
        scene(
            show(
                move || shown.get(),
                move || {
                    let child_hover = child_hover.clone();
                    panel()
                        .width(px(60.0))
                        .height(px(24.0))
                        .on_hover(move |inside| (child_hover.borrow_mut())(inside))
                },
            )
            .width(px(60.0))
            .height(px(24.0))
            .disabled(move || disabled.get())
            .responds_at(|point| point.x < 30.0)
            .on_hover(on_slot),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(slot.borrow().is_empty());

    enable.set(false);
    reactive::flush();
    show_child.set(false);
    harness.frame();
    assert!(slot.borrow().is_empty());
    harness.move_to(Point { x: 5.0, y: 5.0 });
    assert_eq!(*slot.borrow(), [("slot", true)]);
}

#[test]
fn a_newer_pointer_move_is_not_overridden_by_an_older_deferred_release() {
    check_hardware_target_during_deferred_release(false, false);
}

#[test]
fn a_new_primary_press_keeps_its_hover_through_an_older_release_layout() {
    check_hardware_target_during_deferred_release(true, false);
}

#[test]
fn a_captured_move_does_not_replace_the_deferred_new_press_origin() {
    check_hardware_target_during_deferred_release(true, true);
}

fn check_hardware_target_during_deferred_release(press_again: bool, captured_move: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (old, old_hover) = hover_log("old child");
    let (next, next_hover) = hover_log("next");
    let mut harness = Harness::new(150.0, 90.0, 1.0, move || {
        scene(
            panel()
                .column()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(30.0))
                        .hover(|patch| patch.width(px(20.0)))
                        .disabled(move || disabled.get())
                        .on_hover(|_| {})
                        .child(
                            panel()
                                .width(px(16.0))
                                .height(px(24.0))
                                .on_press(|| {})
                                .on_hover(old_hover),
                        ),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .hover(|patch| patch.width(px(20.0)))
                        .on_press(|| {})
                        .on_hover(next_hover),
                ),
        )
    });
    harness.frame();
    let start = Point { x: 5.0, y: 5.0 };
    harness.button_down(start);
    harness.frame();
    disable.set(true);
    harness.frame();
    assert_eq!(*old.borrow(), [("old child", true)]);
    assert!(next.borrow().is_empty());

    harness.button_up(start);
    if press_again {
        harness.button_down(Point { x: 5.0, y: 45.0 });
        if captured_move {
            harness.move_to(start);
        }
    } else {
        harness.move_to(Point { x: 40.0, y: 45.0 });
    }
    harness.frame();
    assert_eq!(*old.borrow(), [("old child", true), ("old child", false)]);
    assert_eq!(*next.borrow(), [("next", true)]);
}

#[test]
fn a_popup_released_for_exit_does_not_briefly_enter_its_newly_enabled_root() {
    check_hover_after_captured_popup_closes(false, false);
}

#[test]
fn losing_focus_with_popup_capture_does_not_enter_the_closing_overlay() {
    check_hover_after_captured_popup_closes(true, false);
}

#[test]
fn a_late_release_before_the_focus_loss_frame_does_not_hover_the_closing_overlay() {
    check_hover_after_captured_popup_closes(true, true);
}

fn check_hover_after_captured_popup_closes(loses_focus: bool, late_up: bool) {
    let disabled = RwSignal::new(true);
    let open = RwSignal::new(true);
    let (popup_disabled, popup_open) = (disabled.clone(), open.clone());
    let (host, on_host) = hover_log("host");
    let (popup, popup_hover) = hover_log("popup");
    let (child, child_hover) = hover_log("child");
    let cancels = Rc::new(Cell::new(0));
    let cancelled = cancels.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let popup_hover = Rc::new(RefCell::new(popup_hover));
        let child_hover = Rc::new(RefCell::new(child_hover));
        scene(
            panel()
                .width(px(50.0))
                .height(px(28.0))
                .on_hover(on_host)
                .overlay(
                    popup_open,
                    smudge_core::element::Placement::Cover,
                    move || {
                        let (popup_hover, child_hover) = (popup_hover.clone(), child_hover.clone());
                        let disabled = popup_disabled.clone();
                        let cancelled = cancelled.clone();
                        panel()
                            .disabled(move || disabled.get())
                            .exit(smudge_core::animation::Spring::SMOOTH)
                            .on_hover(move |inside| (popup_hover.borrow_mut())(inside))
                            .child(
                                panel()
                                    .width(px(35.0))
                                    .height(px(24.0))
                                    .on_hover(move |inside| (child_hover.borrow_mut())(inside))
                                    .on_press(|| {})
                                    .on_pointer_cancel(move || cancelled.set(cancelled.get() + 1)),
                            )
                    },
                ),
        )
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(popup.borrow().is_empty());
    assert!(host.borrow().is_empty());

    disabled.set(false);
    harness.frame();
    assert!(popup.borrow().is_empty());
    if loses_focus {
        harness.event(InputEvent::WindowFocus(false));
    } else {
        open.set(false);
    }
    if late_up {
        harness.button_up(inside);
    }
    harness.frame();
    assert!(!open.get());
    assert_eq!(cancels.get(), 1);
    assert!(popup.borrow().is_empty());
    assert_eq!(*host.borrow(), [("host", true)]);
    if !late_up {
        harness.button_up(inside);
    }
    assert_eq!(cancels.get(), 1);
}

#[test]
fn removing_the_hovered_child_cannot_pin_a_newly_unresponsive_parent() {
    check_removal_with_a_pointer_region(false);
}

#[test]
fn removing_the_hovered_child_preserves_a_still_responsive_parent_pin() {
    check_removal_with_a_pointer_region(true);
}

fn check_removal_with_a_pointer_region(stays_eligible: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let eligibility = disabled.clone();
    let (shown, show_child) = reactive::signal_local(true);
    let (slot, on_slot) = hover_log("slot");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        let on_child = Rc::new(RefCell::new(on_child));
        scene(
            panel()
                .row()
                .disabled(move || disabled.get())
                .child(
                    show(
                        move || shown.get(),
                        move || {
                            let on_child = on_child.clone();
                            panel()
                                .width(px(60.0))
                                .height(px(24.0))
                                .on_hover(move |inside| (on_child.borrow_mut())(inside))
                        },
                    )
                    .width(px(60.0))
                    .height(px(24.0))
                    .overflow(Overflow::Clip)
                    .hover(|p| p.width(px(20.0)))
                    .responds_at(move |_| stays_eligible || !eligibility.get())
                    .on_hover(on_slot),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    assert!(harness.frame().layout_ran);
    assert_eq!(*slot.borrow(), [("slot", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    reactive::flush();
    show_child.set(false);
    harness.frame();
    assert_eq!(
        slot.borrow().as_slice(),
        if stays_eligible {
            &[("slot", true)][..]
        } else {
            &[("slot", true), ("slot", false)][..]
        }
    );
}

#[test]
fn an_ancestor_pin_does_not_hover_the_newly_enabled_slot_of_a_removed_child() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (outer, on_outer) = hover_log("outer");
    let (slot, on_slot) = hover_log("slot");
    let (child, child_hover) = hover_log("child");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        let child_hover = Rc::new(RefCell::new(child_hover));
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(24.0))
                        .overflow(Overflow::Clip)
                        .on_hover(on_outer)
                        .hover(|patch| patch.width(px(20.0)))
                        .child(
                            show(
                                move || shown.get(),
                                move || {
                                    let child_hover = child_hover.clone();
                                    panel()
                                        .width(px(60.0))
                                        .height(px(24.0))
                                        .on_hover(move |inside| (child_hover.borrow_mut())(inside))
                                },
                            )
                            .width(px(60.0))
                            .height(px(24.0))
                            .disabled(move || disabled.get())
                            .responds_at(|point| point.x < 30.0)
                            .on_hover(on_slot),
                        ),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(slot.borrow().is_empty());

    enable.set(false);
    reactive::flush();
    show_child.set(false);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert!(slot.borrow().is_empty());
}

#[test]
fn an_animated_capture_release_never_enters_a_child_in_obsolete_geometry() {
    let (disabled, disable) = reactive::signal_local(false);
    let (shown, show_child) = reactive::signal_local(true);
    let (inside, on_inside) = hover_log("inside");
    let (outside, on_outside) = hover_log("outside");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(20.0))
                        .height(px(28.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.width(px(60.0)))
                        .disabled(move || disabled.get())
                        .child(
                            show(
                                move || shown.get(),
                                || {
                                    panel()
                                        .width(px(15.0))
                                        .height(px(24.0))
                                        .on_press(|| {})
                                        .exit(smudge_core::animation::Spring::SMOOTH)
                                },
                            )
                            .width(px(15.0))
                            .shrink(0.0),
                        )
                        .child(
                            panel()
                                .width(px(40.0))
                                .shrink(0.0)
                                .height(px(24.0))
                                .hover(|patch| patch.height(px(18.0)))
                                .on_hover(on_inside),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(28.0))
                        .on_hover(on_outside),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    disable.set(true);
    harness.frame();
    assert!(inside.borrow().is_empty());
    assert!(outside.borrow().is_empty());

    show_child.set(false);
    harness.frame();
    assert!(inside.borrow().is_empty());
    assert_eq!(*outside.borrow(), [("outside", true)]);
}

#[test]
fn an_animated_capture_release_retargets_the_pointer_outside_the_old_pin() {
    check_lost_capture_outside_old_pin(true);
}

#[test]
fn an_immediate_capture_removal_retargets_the_pointer_outside_the_old_pin() {
    check_lost_capture_outside_old_pin(false);
}

fn check_lost_capture_outside_old_pin(animated: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (inner, on_inner) = hover_log("inner");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(28.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(
                            panel()
                                .row()
                                .width(px(40.0))
                                .height(px(26.0))
                                .hover(|patch| patch.width(px(30.0)))
                                .on_hover(on_inner)
                                .child(show(
                                    move || shown.get(),
                                    move || {
                                        let child = panel()
                                            .width(px(15.0))
                                            .height(px(24.0))
                                            .on_press(|| {});
                                        if animated {
                                            child.exit(smudge_core::animation::Spring::SMOOTH)
                                        } else {
                                            child
                                        }
                                    },
                                )),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(28.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    harness.move_to(Point { x: 85.0, y: 5.0 });
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*inner.borrow(), [("inner", true)]);
    assert!(sibling.borrow().is_empty());

    show_child.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*inner.borrow(), [("inner", true), ("inner", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn a_remount_leaves_the_old_hovered_ancestor_before_disposal() {
    check_remount_ends_old_hover(false);
}

#[test]
fn remount_before_a_deferred_release_leaves_the_enabled_old_child() {
    check_remount_ends_old_hover(true);
}

fn check_remount_ends_old_hover(release_first: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(28.0))
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .on_press(|| {})
                        .on_hover(on_child),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.move_to(Point { x: 100.0, y: 35.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    if release_first {
        harness.app().release_press();
    }
    harness.app().remount(panel);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn late_release_after_pointer_left_does_not_reenter_before_the_frame() {
    check_release_after_pointer_left(true, false);
}

#[test]
fn late_release_after_pointer_left_does_not_reenter_after_the_frame() {
    check_release_after_pointer_left(true, true);
}

#[test]
fn live_release_after_pointer_left_does_not_reenter_before_the_frame() {
    check_release_after_pointer_left(false, false);
}

#[test]
fn live_release_after_pointer_left_does_not_reenter_after_the_frame() {
    check_release_after_pointer_left(false, true);
}

fn check_release_after_pointer_left(cancel: bool, frame_first: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let releases = Rc::new(Cell::new(0));
    let on_release = releases.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .on_hover(on_child)
                        .on_press(on_press)
                        .on_pointer_up(move |_| on_release.set(on_release.get() + 1)),
                ),
        )
    });
    harness.frame();
    let last_inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(last_inside);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    if cancel {
        harness.app().release_press();
    }
    harness.event(InputEvent::pointer_left());
    if frame_first {
        harness.frame();
    }
    harness.button_up(last_inside);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    assert_eq!(presses.get(), 0);
    assert_eq!(releases.get(), 1);

    harness.move_to(last_inside);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn a_hover_only_hold_ends_outside_without_inventing_reentry() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(panel().width(px(24.0)).height(px(24.0)).on_hover(on_child)),
        )
    });
    let last_inside = Point { x: 5.0, y: 5.0 };
    let outside = Point { x: 80.0, y: 5.0 };
    harness.frame();
    harness.button_down(last_inside);
    harness.move_to(outside);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.move_to(last_inside);
    harness.event(InputEvent::pointer_left());
    harness.frame();
    harness.button_up(last_inside);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);

    harness.move_to(last_inside);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn a_standalone_up_preserves_the_last_pointer_leave_until_reentry() {
    let (hovered, on_hover) = hover_log("target");
    let (releases, on_release) = point_log();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(25.0))
                .on_hover(on_hover)
                .on_pointer_up(on_release),
        )
    });
    let spot = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.button_up(spot);
    assert_eq!(*hovered.borrow(), [("target", true)]);
    assert_eq!(*releases.borrow(), [spot]);

    harness.event(InputEvent::pointer_left());
    harness.button_up(spot);
    harness.frame();
    assert_eq!(*hovered.borrow(), [("target", true), ("target", false)]);
    assert_eq!(*releases.borrow(), [spot]);

    harness.move_to(spot);
    harness.button_up(spot);
    assert_eq!(
        *hovered.borrow(),
        [("target", true), ("target", false), ("target", true)]
    );
    assert_eq!(*releases.borrow(), [spot, spot]);
}

#[test]
fn releasing_after_the_captured_drag_claimant_is_removed_retargets_hover() {
    let (disabled, enable) = reactive::signal_local(true);
    let (present, show_child) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (sibling, on_sibling) = hover_log("sibling");
    let (unexpected_ups, on_sibling_up) = point_log();
    let claims = Rc::new(Cell::new(0));
    let record_claim = claims.clone();
    let mut harness = Harness::new(150.0, 65.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .child(show(
                            move || present.get(),
                            move || {
                                let record_claim = record_claim.clone();
                                panel()
                                    .width(px(32.0))
                                    .height(px(25.0))
                                    .on_press(|| {})
                                    .on_drag_claim(move || {
                                        record_claim.set(record_claim.get() + 1);
                                        Handled::Yes
                                    })
                            },
                        )),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_hover(on_sibling)
                        .on_pointer_up(on_sibling_up),
                ),
        )
    });
    let child_spot = Point { x: 5.0, y: 5.0 };
    let sibling_spot = Point { x: 75.0, y: 5.0 };
    harness.frame();
    harness.button_down(child_spot);
    harness.move_to(sibling_spot);
    assert_eq!(claims.get(), 1);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());

    show_child.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(sibling.borrow().is_empty());
    harness.button_up(sibling_spot);
    harness.frame();
    assert!(
        parent.borrow().is_empty(),
        "the pointer never went back to the parent"
    );
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
    assert!(unexpected_ups.borrow().is_empty());
}

#[test]
fn a_late_cancelled_release_does_not_break_a_settled_stationary_pin() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(28.0))
                        .disabled(move || disabled.get())
                        .on_hover(on_parent)
                        .hover(|patch| patch.width(px(20.0)))
                        .child(
                            panel()
                                .grow(1.0)
                                .height(px(24.0))
                                .on_press(|| {})
                                .on_hover(on_child),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(28.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    let inside = Point { x: 40.0, y: 5.0 };
    harness.button_down(inside);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    harness.app().release_press();
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    harness.button_up(inside);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());
}

#[test]
fn release_after_leaf_removal_and_pointer_left_does_not_reenter_the_parent() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let mut harness = Harness::new(120.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(28.0))
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(show(
                    move || shown.get(),
                    || panel().width(px(24.0)).height(px(24.0)).on_press(|| {}),
                )),
        )
    });
    harness.frame();
    let last_inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(last_inside);
    enable.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());

    harness.event(InputEvent::pointer_left());
    show_child.set(false);
    harness.frame();
    assert!(parent.borrow().is_empty());
    harness.button_up(last_inside);
    harness.frame();
    assert!(parent.borrow().is_empty());

    harness.move_to(last_inside);
    assert_eq!(*parent.borrow(), [("parent", true)]);
}

#[test]
fn a_container_stays_hovered_over_a_disabled_control_inside_it() {
    let (log, on_card_hover) = hover_log("card");
    let (control_log, on_control_hover) = hover_log("control");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .on_hover(on_card_hover)
                .child(
                    panel()
                        .width(px(30.0))
                        .height(px(30.0))
                        .focusable()
                        .on_hover(on_control_hover)
                        .disabled(true)
                        .child(panel().width(px(10.0)).height(px(10.0))),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 50.0, y: 35.0 });
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.move_to(Point { x: 50.0, y: 35.0 });

    assert_eq!(
        *log.borrow(),
        [("card", true)],
        "the card stays hovered while the pointer crosses the disabled control"
    );
    assert!(
        control_log.borrow().is_empty(),
        "a disabled control hears no hover"
    );
}

#[test]
fn a_press_released_over_a_disabled_control_inside_the_node_still_presses_it() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(30.0))
                        .height(px(30.0))
                        .focusable()
                        .disabled(true)
                        .child(panel().width(px(10.0)).height(px(10.0))),
                ),
        )
    });
    harness.frame();

    harness.event(InputEvent::pointer_down(
        Point { x: 50.0, y: 35.0 },
        PointerButton::Primary,
    ));
    harness.event(InputEvent::pointer_up(
        Point { x: 5.0, y: 5.0 },
        PointerButton::Primary,
    ));

    assert_eq!(
        presses.get(),
        1,
        "the release landed inside the pressed card"
    );
}

#[test]
fn a_node_disabled_during_its_press_does_not_run_on_press() {
    let (disabled, set_disabled) = reactive::signal_local(false);
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .on_press(on_press)
                .disabled(move || disabled.get())
                .child(panel().width(px(20.0)).height(px(20.0)).on_hover(|_| {})),
        )
    });
    harness.frame();

    harness.event(InputEvent::pointer_down(
        Point { x: 50.0, y: 35.0 },
        PointerButton::Primary,
    ));
    set_disabled.set(true);
    harness.frame();
    harness.event(InputEvent::pointer_up(
        Point { x: 10.0, y: 10.0 },
        PointerButton::Primary,
    ));

    assert_eq!(
        presses.get(),
        0,
        "a node disabled mid-press runs no on_press"
    );
}

#[test]
fn a_hidden_or_disabled_node_hears_no_press_outside() {
    let (hidden_presses, on_hidden_outside) = press_counter();
    let (disabled_presses, on_disabled_outside) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(20.0))
                .child(
                    panel()
                        .width(px(20.0))
                        .height(px(20.0))
                        .on_press_outside(on_hidden_outside)
                        .hidden(true),
                )
                .child(
                    panel()
                        .width(px(20.0))
                        .height(px(20.0))
                        .on_press_outside(on_disabled_outside)
                        .disabled(true),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 80.0, y: 50.0 });

    assert_eq!(
        hidden_presses.get(),
        0,
        "a closed popup hears no outside press"
    );
    assert_eq!(
        disabled_presses.get(),
        0,
        "a disabled node's handlers never run"
    );
}

/// A log of pointer positions, shared between a test and its handler.
type PointLog = Rc<RefCell<Vec<Point>>>;

/// A log of positions with a handler closure that appends to it.
fn point_log() -> (PointLog, impl FnMut(Point)) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let handler = {
        let log = Rc::clone(&log);
        move |position: Point| log.borrow_mut().push(position)
    };
    (log, handler)
}

#[test]
fn a_drag_sends_every_move_and_the_release_to_the_pressed_node() {
    let (moves, on_move) = point_log();
    let (ups, on_up) = point_log();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_pointer_move(on_move)
                        .on_pointer_up(on_up),
                )
                .child(panel().width(px(40.0)).height(px(20.0)).on_press(|| {})),
        )
    });
    harness.frame();

    let inside = Point { x: 10.0, y: 5.0 };
    let beside = Point { x: 60.0, y: 5.0 };
    let outside = Point { x: 90.0, y: 50.0 };
    harness.button_down(inside);
    harness.move_to(beside);
    harness.event(InputEvent::pointer_left());
    harness.move_to(outside);
    harness.button_up(outside);
    assert_eq!(
        *moves.borrow(),
        [inside, beside, outside],
        "the pressed node hears every move of the drag, over a sibling and \
         after the pointer left and came back"
    );
    assert_eq!(
        *ups.borrow(),
        [outside],
        "the release reaches the pressed node away from it"
    );

    moves.borrow_mut().clear();
    harness.move_to(beside);
    harness.move_to(inside);
    assert_eq!(
        *moves.borrow(),
        [inside],
        "with no press held, only the node under the pointer hears a move"
    );
}

#[test]
fn a_press_held_across_a_scroll_hears_positions_from_where_the_node_went() {
    let (moves, on_move) = point_log();
    let (ups, on_up) = point_log();
    let (offset, set_offset) = reactive::signal_local(0.0_f32);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .height(px(40.0))
                .clip(true)
                .scroll_offset(move || Point {
                    x: offset.get(),
                    y: 0.0,
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_press(|| {})
                        .on_pointer_move(on_move)
                        .on_pointer_up(on_up),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 20.0, y: 5.0 });
    set_offset.set(10.0);
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 5.0 });
    harness.button_up(Point { x: 20.0, y: 5.0 });

    assert_eq!(
        *moves.borrow(),
        [Point { x: 20.0, y: 5.0 }, Point { x: 30.0, y: 5.0 }],
        "the node moved 10 to the left under the held pointer"
    );
    assert_eq!(*ups.borrow(), [Point { x: 30.0, y: 5.0 }]);
}

#[test]
fn pointer_handlers_measure_from_the_node_and_follow_its_scroll() {
    let (downs, on_down) = point_log();
    let (moves, on_move) = point_log();
    let (ups, on_up) = point_log();
    let (offset, set_offset) = reactive::signal_local(0.0_f32);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .padding(px(10.0))
                .height(px(40.0))
                .clip(true)
                .scroll_offset(move || Point {
                    x: offset.get(),
                    y: 0.0,
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .margin(px(5.0))
                        .on_pointer_down(on_down)
                        .on_pointer_move(on_move)
                        .on_pointer_up(on_up),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 18.0, y: 17.0 });
    harness.move_to(Point { x: 30.0, y: 20.0 });
    harness.button_up(Point { x: 30.0, y: 20.0 });
    set_offset.set(10.0);
    harness.frame();
    harness.button_down(Point { x: 18.0, y: 17.0 });

    assert_eq!(
        *downs.borrow(),
        [Point { x: 3.0, y: 2.0 }, Point { x: 13.0, y: 2.0 }],
        "a press is relative to the node, which the scroll moved 10 to the left"
    );
    assert_eq!(
        *moves.borrow(),
        [
            Point { x: 3.0, y: 2.0 },
            Point { x: 15.0, y: 5.0 },
            Point { x: 13.0, y: 2.0 }
        ],
        "every move a press brings is relative to the node too"
    );
    assert_eq!(*ups.borrow(), [Point { x: 15.0, y: 5.0 }]);
}

#[test]
fn a_second_press_without_a_release_ends_the_first_drag() {
    let (ups, on_up) = point_log();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .on_pointer_up(on_up),
                )
                .child(panel().width(px(40.0)).height(px(20.0)).on_press(|| {})),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.button_down(Point { x: 60.0, y: 5.0 });

    assert_eq!(
        *ups.borrow(),
        [Point { x: 60.0, y: 5.0 }],
        "the first node hears its press end where the second press landed"
    );
}

#[test]
fn a_disabled_node_hears_no_moves_or_release() {
    let (moves, on_move) = point_log();
    let (ups, on_up) = point_log();
    let (disabled, set_disabled) = reactive::signal_local(false);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .disabled(move || disabled.get())
                .on_pointer_move(on_move)
                .on_pointer_up(on_up),
        )
    });
    harness.frame();

    let inside = Point { x: 10.0, y: 5.0 };
    harness.button_down(inside);
    set_disabled.set(true);
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 5.0 });
    harness.button_up(inside);
    assert_eq!(*moves.borrow(), [inside], "only the move before disabling");
    assert!(ups.borrow().is_empty(), "a disabled node hears no release");
}

#[test]
fn removing_the_pressed_node_lets_hover_follow_the_pointer_again() {
    let (shown, set_shown) = reactive::signal_local(true);
    let (log, on_hover) = hover_log("sibling");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(show(
                    move || shown.get(),
                    || panel().width(px(40.0)).height(px(20.0)).on_press(|| {}),
                ))
                .child(panel().width(px(40.0)).height(px(20.0)).on_hover(on_hover)),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 5.0 });
    set_shown.set(false);
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 5.0 });
    assert_eq!(
        *log.borrow(),
        [("sibling", true)],
        "the sibling took the place of the removed node and is hovered"
    );
}

#[test]
fn a_wheel_handler_that_declines_lets_the_event_reach_its_ancestor() {
    let outer = Rc::new(Cell::new(0u32));
    let inner = Rc::new(Cell::new(0u32));
    let take = Rc::new(Cell::new(false));
    let (outer_count, inner_count, inner_takes) =
        (Rc::clone(&outer), Rc::clone(&inner), Rc::clone(&take));
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let outer_count = Rc::clone(&outer_count);
        let inner_count = Rc::clone(&inner_count);
        let inner_takes = Rc::clone(&inner_takes);
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .on_wheel(move |_| {
                    outer_count.set(outer_count.get() + 1);
                    Handled::Yes
                })
                .child(panel().width(px(40.0)).height(px(20.0)).on_wheel(move |_| {
                    inner_count.set(inner_count.get() + 1);
                    if inner_takes.get() {
                        Handled::Yes
                    } else {
                        Handled::No
                    }
                })),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 5.0 });

    let delta = Point { x: 0.0, y: 10.0 };
    harness.event(InputEvent::Wheel { delta });
    assert_eq!(
        (inner.get(), outer.get()),
        (1, 1),
        "a declined wheel bubbles to the next handler"
    );

    take.set(true);
    harness.event(InputEvent::Wheel { delta });
    assert_eq!(
        (inner.get(), outer.get()),
        (2, 1),
        "a taken wheel stops at the handler that took it"
    );
}

#[test]
fn a_press_outside_a_node_s_region_reaches_its_parent() {
    let (child_presses, on_child) = press_counter();
    let (parent_presses, on_parent) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .on_press(on_parent)
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(20.0))
                        .on_press(on_child)
                        .responds_at(|point| point.x < 30.0),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 10.0, y: 5.0 });
    assert_eq!(child_presses.get(), 1, "a press inside the region takes it");
    assert_eq!(
        parent_presses.get(),
        0,
        "the parent did not hear that press"
    );

    harness.click(Point { x: 50.0, y: 5.0 });
    assert_eq!(
        child_presses.get(),
        1,
        "a press outside the region passed by"
    );
    assert_eq!(parent_presses.get(), 1, "the parent took that press");
}

#[test]
fn hover_outside_a_node_s_region_stays_with_its_parent() {
    let (log, on_parent) = hover_log("parent");
    let child_log = Rc::clone(&log);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let child_log = Rc::clone(&child_log);
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(20.0))
                        .on_hover(move |hovered| child_log.borrow_mut().push(("child", hovered)))
                        .responds_at(|point| point.x < 30.0),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 50.0, y: 5.0 });
    assert_eq!(
        log.borrow().as_slice(),
        [("parent", true)],
        "outside the region only the parent is hovered"
    );
    harness.move_to(Point { x: 10.0, y: 5.0 });
    assert_eq!(
        log.borrow().as_slice(),
        [("parent", true), ("child", true)],
        "inside the region the child joins the hovered chain"
    );
    harness.move_to(Point { x: 50.0, y: 5.0 });
    assert_eq!(
        log.borrow().as_slice(),
        [("parent", true), ("child", true), ("child", false)],
        "leaving the region leaves the child"
    );
}

#[test]
fn a_node_shows_its_cursor_only_inside_its_region() {
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .cursor(Cursor::Text)
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(20.0))
                        .on_press(|| {})
                        .cursor(Cursor::Pointer)
                        .responds_at(|point| point.x < 30.0),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 10.0, y: 5.0 });
    assert_eq!(harness.app().cursor(), Cursor::Pointer, "inside the region");
    harness.move_to(Point { x: 50.0, y: 5.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "outside the region the parent's cursor shows"
    );
}

/// A log of the drag-over positions a node heard, by the node's name.
type DragLog = Rc<RefCell<Vec<(&'static str, Point)>>>;

/// A handler that logs the drag-over positions of the node named `name`.
fn drag_over_log(log: &DragLog, name: &'static str) -> impl FnMut(Point) + 'static {
    let log = Rc::clone(log);
    move |at| log.borrow_mut().push((name, at))
}

/// A log of the nodes whose drag-over left, by the node's name.
type LeaveLog = Rc<RefCell<Vec<&'static str>>>;

/// A handler that logs the leave of the node named `name`.
fn drag_leave_log(log: &LeaveLog, name: &'static str) -> impl FnMut() + 'static {
    let log = Rc::clone(log);
    move || log.borrow_mut().push(name)
}

#[test]
fn drag_over_leaves_run_when_the_hover_moves_off_and_when_the_press_ends() {
    let over: DragLog = Rc::new(RefCell::new(Vec::new()));
    let leaves: LeaveLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let first_over = drag_over_log(&over, "first");
    let second_over = drag_over_log(&over, "second");
    let first_leave = drag_leave_log(&leaves, "first");
    let second_leave = drag_leave_log(&leaves, "second");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(first_over)
                        .on_drag_leave(first_leave),
                )
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(second_over)
                        .on_drag_leave(second_leave),
                )
                .child(panel().width(px(80.0)).height(px(20.0))),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.move_to(Point { x: 12.0, y: 25.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first"],
        "the node the hover moves off hears the leave"
    );
    harness.move_to(Point { x: 14.0, y: 45.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "second"],
        "the pointer leaving every node that listens leaves the last one"
    );
    harness.move_to(Point { x: 15.0, y: 46.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "second"],
        "the leave runs once while the pointer stays off every node that listens"
    );
    harness.button_up(Point { x: 15.0, y: 46.0 });
    assert_eq!(presses.get(), 1, "the parent still took the press");
    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.button_up(Point { x: 11.0, y: 5.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "second", "first"],
        "the release of the press that carried the hover runs its leave"
    );
    assert_eq!(
        over.borrow().as_slice(),
        [
            ("first", Point { x: 10.0, y: 5.0 }),
            ("second", Point { x: 12.0, y: 5.0 }),
            ("first", Point { x: 10.0, y: 5.0 }),
        ],
        "the press and the move reach the node under the pointer, and the press over again"
    );
    assert_eq!(presses.get(), 2);
}

#[test]
fn a_press_taken_away_or_a_pointer_left_runs_the_leave_of_the_drag_it_ends() {
    let over: DragLog = Rc::new(RefCell::new(Vec::new()));
    let leaves: LeaveLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let first_over = drag_over_log(&over, "first");
    let first_leave = drag_leave_log(&leaves, "first");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(first_over)
                        .on_drag_leave(first_leave),
                )
                .child(panel().width(px(80.0)).height(px(20.0))),
        )
    });
    harness.frame();
    let spot = Point { x: 10.0, y: 5.0 };

    harness.button_down(spot);
    assert_eq!(
        over.borrow().as_slice(),
        [("first", spot)],
        "the press reaches the node under the pointer"
    );
    harness.button_down(spot);
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first"],
        "the press that replaces the drag runs the leave of the hover it held"
    );
    harness.button_up(spot);
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "first"],
        "the release of the replacing press runs the leave of its own hover"
    );
    harness.button_down(spot);
    harness.app().release_press();
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "first", "first"],
        "a press the window takes away runs the leave of the hover it held"
    );
    harness.button_down(spot);
    harness.event(InputEvent::pointer_left());
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "first", "first", "first"],
        "the pointer leaving the window runs the leave while the drag waits outside"
    );
    let returned = Point { x: 10.0, y: 25.0 };
    harness.move_to(returned);
    harness.button_up(returned);
    assert_eq!(
        leaves.borrow().as_slice(),
        ["first", "first", "first", "first"],
        "the release after the pointer came back adds no leave, because the leave already ran"
    );
    assert_eq!(
        presses.get(),
        2,
        "the two releases over the node count, and the taken press's release reaches no handler"
    );
    assert_eq!(
        over.borrow().as_slice(),
        [("first", spot); 4],
        "each press delivers the over once, and none of the ends deliver it again"
    );
}

#[test]
fn a_fallback_drag_over_still_runs_its_leave_when_the_press_ends() {
    let over: DragLog = Rc::new(RefCell::new(Vec::new()));
    let leaves: LeaveLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let edge_over = drag_over_log(&over, "edge");
    let edge_leave = drag_leave_log(&leaves, "edge");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(edge_over)
                        .on_drag_leave(edge_leave),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 40.0, y: 40.0 });
    harness.move_to(Point { x: 40.0, y: -20.0 });
    assert_eq!(
        over.borrow().as_slice(),
        [("edge", Point { x: 40.0, y: 0.0 })],
        "the fallback area clamps the pointer off the window onto the edge node"
    );
    assert!(leaves.borrow().is_empty());
    harness.button_up(Point { x: 40.0, y: -20.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["edge"],
        "the release runs the leave of the over the fallback area delivered"
    );
    assert_eq!(
        presses.get(),
        0,
        "the release outside the node runs no press"
    );
}

#[test]
fn a_fallback_over_that_slides_to_another_node_leaves_the_node_it_moved_off() {
    let over: DragLog = Rc::new(RefCell::new(Vec::new()));
    let leaves: LeaveLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let top_over = drag_over_log(&over, "top");
    let bottom_over = drag_over_log(&over, "bottom");
    let top_leave = drag_leave_log(&leaves, "top");
    let bottom_leave = drag_leave_log(&leaves, "bottom");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(top_over)
                        .on_drag_leave(top_leave),
                )
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(bottom_over)
                        .on_drag_leave(bottom_leave),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 40.0, y: 50.0 });
    harness.move_to(Point { x: -20.0, y: 10.0 });
    assert_eq!(
        over.borrow().as_slice(),
        [("top", Point { x: 0.0, y: 10.0 })],
        "the fallback area clamps the pointer outside the window onto the top node"
    );
    harness.move_to(Point { x: -20.0, y: 30.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["top"],
        "the fallback over that slides down the edge leaves the node it moved off"
    );
    assert_eq!(
        over.borrow().as_slice(),
        [
            ("top", Point { x: 0.0, y: 10.0 }),
            ("bottom", Point { x: 0.0, y: 10.0 }),
        ],
        "the clamped position slides down the edge onto the bottom node"
    );
    harness.button_up(Point { x: -20.0, y: 30.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["top", "bottom"],
        "the release runs the leave of the last node the fallback reached"
    );
    assert_eq!(
        presses.get(),
        0,
        "the release outside the node runs no press"
    );
}

#[test]
fn a_fallback_delivery_that_repeats_a_real_one_still_runs_the_leave() {
    let over: DragLog = Rc::new(RefCell::new(Vec::new()));
    let leaves: LeaveLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let top_over = drag_over_log(&over, "top");
    let top_leave = drag_leave_log(&leaves, "top");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(top_over)
                        .on_drag_leave(top_leave),
                )
                .child(panel().width(px(80.0)).height(px(20.0))),
        )
    });
    harness.frame();
    let spot = Point { x: 0.0, y: 10.0 };

    harness.button_down(Point { x: 40.0, y: 50.0 });
    harness.move_to(spot);
    assert_eq!(
        over.borrow().as_slice(),
        [("top", spot)],
        "the pointer on the window's edge reaches the top node for real"
    );
    harness.move_to(Point { x: -20.0, y: 10.0 });
    assert_eq!(
        leaves.borrow().as_slice(),
        ["top"],
        "the pointer leaving every node that listens runs the leave even though the fallback clamps onto the same spot"
    );
    assert_eq!(
        over.borrow().as_slice(),
        [("top", spot); 2],
        "the fallback delivery runs the over again after the leave"
    );
    harness.move_to(spot);
    assert_eq!(
        over.borrow().as_slice(),
        [("top", spot); 2],
        "the pointer really returning to the same spot adds no over"
    );
    assert_eq!(
        leaves.borrow().as_slice(),
        ["top"],
        "the pointer really returning to the same spot runs no leave"
    );
    harness.button_up(spot);
    assert_eq!(
        leaves.borrow().as_slice(),
        ["top", "top"],
        "the release runs the leave of the over the fallback delivered"
    );
    assert_eq!(
        presses.get(),
        1,
        "the release over the panel that took the press presses it"
    );
}

#[test]
fn content_moving_under_a_pointer_outside_the_window_delivers_no_drag_over() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let first = drag_over_log(&log, "first");
    let second = drag_over_log(&log, "second");
    let gap = reactive::RwSignal::new(0.0f32);
    let bound = gap.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let bound = bound.clone();
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(100.0))
                .on_press(|| {})
                .child(panel().width(px(80.0)).height(move || px(bound.get())))
                .child(panel().width(px(80.0)).height(px(20.0)).on_drag_over(first))
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(second),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 25.0 });
    assert_eq!(
        log.borrow().as_slice(),
        [("second", Point { x: 10.0, y: 5.0 })],
        "the press reaches the row under the pointer"
    );
    harness.event(InputEvent::pointer_left());
    gap.set(20.0);
    harness.frame();

    assert_eq!(
        log.borrow().as_slice(),
        [("second", Point { x: 10.0, y: 5.0 })],
        "content moving under a pointer outside the window delivers nothing"
    );
    harness.move_to(Point { x: 10.0, y: 25.0 });
    assert_eq!(
        log.borrow().as_slice(),
        [
            ("second", Point { x: 10.0, y: 5.0 }),
            ("first", Point { x: 10.0, y: 5.0 }),
        ],
        "the pointer returning to the moved content delivers again"
    );
    harness.button_up(Point { x: 10.0, y: 25.0 });
}

#[test]
fn drag_over_reaches_the_node_under_the_pointer_while_another_holds_the_press() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let (presses, on_press) = press_counter();
    let first = drag_over_log(&log, "first");
    let second = drag_over_log(&log, "second");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(panel().width(px(80.0)).height(px(20.0)).on_drag_over(first))
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(second),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 10.0, y: 5.0 });
    assert!(log.borrow().is_empty(), "no drag without a press");
    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.move_to(Point { x: 12.0, y: 25.0 });
    harness.button_up(Point { x: 12.0, y: 25.0 });
    harness.move_to(Point { x: 14.0, y: 5.0 });

    assert_eq!(
        log.borrow().as_slice(),
        [
            ("first", Point { x: 10.0, y: 5.0 }),
            ("second", Point { x: 12.0, y: 5.0 }),
        ],
        "the press and the move reach the node under the pointer, and nothing after the release"
    );
    assert_eq!(presses.get(), 1, "the parent still took the press");
}

#[test]
fn drag_over_positions_are_relative_to_the_content_box() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let (_, on_press) = press_counter();
    let padded = drag_over_log(&log, "padded");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(60.0))
                        .padding(px(10.0))
                        .border(2.0)
                        .on_drag_over(padded),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 20.0, y: 15.0 });
    harness.button_up(Point { x: 20.0, y: 15.0 });

    assert_eq!(
        log.borrow().as_slice(),
        [("padded", Point { x: 8.0, y: 3.0 })],
        "the position is measured from inside the border and the padding"
    );
}

#[test]
fn a_drag_past_a_clipped_area_reaches_the_content_at_its_edge() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let top = drag_over_log(&log, "top");
    let bottom = drag_over_log(&log, "bottom");
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(100.0))
                .on_press(|| {})
                .child(panel().width(px(80.0)).height(px(30.0)))
                .child(
                    panel()
                        .column()
                        .width(px(80.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .child(panel().width(px(80.0)).height(px(20.0)).on_drag_over(top))
                        .child(
                            panel()
                                .width(px(80.0))
                                .height(px(20.0))
                                .on_drag_over(bottom),
                        ),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 35.0 });
    // Above the clipped area, and below it, where no listener lies.
    harness.move_to(Point { x: 10.0, y: 5.0 });
    harness.move_to(Point { x: 10.0, y: 90.0 });
    harness.button_up(Point { x: 10.0, y: 90.0 });

    let log = log.borrow();
    assert_eq!(log[0], ("top", Point { x: 10.0, y: 5.0 }), "the press");
    assert_eq!(
        log[1],
        ("top", Point { x: 10.0, y: 0.0 }),
        "above: the top edge"
    );
    assert_eq!(log[2].0, "bottom", "below: the bottom edge");
    assert!(
        (log[2].1.y - 19.5).abs() < 0.01,
        "below lands a hair inside the bottom edge, not {:?}",
        log[2].1
    );
}

#[test]
fn a_drag_observer_hears_moves_outside_it_and_the_end() {
    let steps: Rc<RefCell<Vec<Drag>>> = Rc::new(RefCell::new(Vec::new()));
    let outside: Rc<RefCell<Vec<Drag>>> = Rc::new(RefCell::new(Vec::new()));
    let observer = Rc::clone(&steps);
    let other = Rc::clone(&outside);
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let observer = Rc::clone(&observer);
        let other = Rc::clone(&other);
        scene(
            panel()
                .column()
                .child(
                    panel()
                        .column()
                        .width(px(60.0))
                        .height(px(40.0))
                        .on_drag(move |step| {
                            observer.borrow_mut().push(step);
                            Handled::No
                        })
                        .child(panel().width(px(60.0)).height(px(20.0)).on_press(|| {})),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(40.0))
                        .on_drag(move |step| {
                            other.borrow_mut().push(step);
                            Handled::No
                        }),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 10.0 });
    harness.move_to(Point { x: 10.0, y: 70.0 });
    harness.button_up(Point { x: 10.0, y: 70.0 });

    assert_eq!(
        steps.borrow().as_slice(),
        [Drag::Moved(Point { x: 10.0, y: 70.0 }), Drag::Ended],
        "the drag began inside the observer, which hears it past its edge"
    );
    assert!(
        outside.borrow().is_empty(),
        "the drag began outside the other node"
    );
}

#[test]
fn drag_over_follows_content_that_moves_under_a_still_pointer() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let first = drag_over_log(&log, "first");
    let second = drag_over_log(&log, "second");
    let gap = reactive::RwSignal::new(0.0f32);
    let bound = gap.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let bound = bound.clone();
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(100.0))
                .on_press(|| {})
                .child(panel().width(px(80.0)).height(move || px(bound.get())))
                .child(panel().width(px(80.0)).height(px(20.0)).on_drag_over(first))
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(second),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 25.0 });
    assert_eq!(log.borrow().last().map(|entry| entry.0), Some("second"));
    // The rows move down under the still pointer, so the first row is under
    // it now.
    gap.set(20.0);
    harness.frame();

    assert_eq!(
        log.borrow().last(),
        Some(&("first", Point { x: 10.0, y: 5.0 })),
        "the moved content heard the drag without a pointer move"
    );
    harness.button_up(Point { x: 10.0, y: 25.0 });
}

/// A log of the drag events the nodes of a test heard, in order.
type EventLog = Rc<RefCell<Vec<String>>>;

/// A drag observer that logs its steps under `name` and answers `answer`.
fn drag_logger(
    log: &EventLog,
    name: &'static str,
    answer: Handled,
) -> impl FnMut(Drag) -> Handled + 'static {
    let log = Rc::clone(log);
    move |step| {
        let entry = match step {
            Drag::Moved(_) => format!("{name} moved"),
            Drag::Taken => format!("{name} taken"),
            _ => format!("{name} ended"),
        };
        log.borrow_mut().push(entry);
        answer
    }
}

#[test]
fn drag_handlers_run_before_the_pressed_node_hears_the_pointer() {
    let log: EventLog = Rc::new(RefCell::new(Vec::new()));
    let (over, observer, down, moved) = (
        Rc::clone(&log),
        drag_logger(&log, "observer", Handled::No),
        Rc::clone(&log),
        Rc::clone(&log),
    );
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        let over = Rc::clone(&over);
        let down = Rc::clone(&down);
        let moved = Rc::clone(&moved);
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_drag(observer)
                .on_pointer_down(move |_| down.borrow_mut().push(String::from("down")))
                .on_pointer_move(move |_| moved.borrow_mut().push(String::from("move")))
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .on_drag_over(move |_| over.borrow_mut().push(String::from("over"))),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.move_to(Point { x: 12.0, y: 6.0 });
    harness.button_up(Point { x: 12.0, y: 6.0 });

    assert_eq!(
        log.borrow().as_slice(),
        // The harness moves the pointer to the press before pressing, which
        // the node hears as a plain move with no drag yet.
        [
            "move",
            "over",
            "down",
            "over",
            "observer moved",
            "move",
            "observer ended"
        ],
    );
}

#[test]
fn an_inner_observer_that_takes_a_move_keeps_it_from_the_outer_one() {
    let log: EventLog = Rc::new(RefCell::new(Vec::new()));
    let outer = drag_logger(&log, "outer", Handled::No);
    let inner = drag_logger(&log, "inner", Handled::Yes);
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(|| {})
                .on_drag(outer)
                .child(panel().width(px(80.0)).height(px(20.0)).on_drag(inner)),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.move_to(Point { x: 10.0, y: 50.0 });
    harness.button_up(Point { x: 10.0, y: 50.0 });

    assert_eq!(
        log.borrow().as_slice(),
        ["inner moved", "outer taken", "inner ended", "outer ended"],
        "the inner observer took the move, the outer one heard that, and both heard the end"
    );
}

#[test]
fn a_drag_ends_for_its_observers_however_the_press_goes() {
    // The press is taken away, a second press replaces it, the node that
    // took it goes away, or an observer hides: each observer still hears the
    // end once.
    for case in ["release_press", "replaced", "removed", "hidden"] {
        let log: EventLog = Rc::new(RefCell::new(Vec::new()));
        let observer = drag_logger(&log, "observer", Handled::No);
        let shown = reactive::RwSignal::new(true);
        let hidden = reactive::RwSignal::new(false);
        let (child_shown, view_hidden) = (shown.clone(), hidden.clone());
        let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
            let child_shown = child_shown.clone();
            let view_hidden = view_hidden.clone();
            scene(
                panel()
                    .column()
                    .width(px(80.0))
                    .height(px(60.0))
                    .hidden(move || view_hidden.get())
                    .on_drag(observer)
                    .child(show(
                        move || child_shown.get(),
                        || panel().width(px(80.0)).height(px(20.0)).on_press(|| {}),
                    )),
            )
        });
        harness.frame();
        harness.button_down(Point { x: 10.0, y: 5.0 });
        match case {
            "release_press" => harness.app().release_press(),
            "replaced" => harness.button_down(Point { x: 10.0, y: 6.0 }),
            "removed" => {
                shown.set(false);
                harness.frame();
                harness.button_up(Point { x: 10.0, y: 5.0 });
            }
            _ => {
                hidden.set(true);
                harness.frame();
                harness.button_up(Point { x: 10.0, y: 5.0 });
            }
        }
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|entry| *entry == "observer ended")
                .count(),
            1,
            "{case}: the observer heard the end once, in {:?}",
            log.borrow()
        );
    }
}

#[test]
fn a_disabled_drag_over_listener_passes_the_drag_to_its_parent() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let parent = drag_over_log(&log, "parent");
    let child = drag_over_log(&log, "child");
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(|| {})
                .on_drag_over(parent)
                .child(
                    panel()
                        .width(px(80.0))
                        .height(px(20.0))
                        .disabled(true)
                        .on_drag_over(child),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 5.0 });
    harness.button_up(Point { x: 10.0, y: 5.0 });

    assert_eq!(log.borrow().first().map(|entry| entry.0), Some("parent"));
}

#[test]
fn a_drag_from_a_clipped_block_past_a_scroll_container_reaches_its_edge_row() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let block = drag_over_log(&log, "block");
    let edge = drag_over_log(&log, "edge");
    let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(200.0))
                .on_press(|| {})
                .child(
                    panel()
                        .column()
                        .width(px(80.0))
                        .height(px(100.0))
                        .overflow(Overflow::Scroll)
                        .child(
                            panel()
                                .width(px(80.0))
                                .height(px(40.0))
                                .overflow(Overflow::Clip)
                                .on_drag_over(block),
                        )
                        .child(panel().width(px(80.0)).height(px(40.0)))
                        .child(panel().width(px(80.0)).height(px(40.0)).on_drag_over(edge)),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 10.0 });
    harness.move_to(Point { x: 10.0, y: 180.0 });
    harness.button_up(Point { x: 10.0, y: 180.0 });

    assert_eq!(
        log.borrow().last().map(|entry| entry.0),
        Some("edge"),
        "the drag past the scroll container reached the row at its edge, not the block's"
    );
}

#[test]
fn a_drag_past_a_bordered_scroll_container_reaches_its_edge_row() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let first = drag_over_log(&log, "first");
    let last = drag_over_log(&log, "last");
    let mut harness = Harness::new(100.0, 200.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(200.0))
                .on_press(|| {})
                .child(
                    panel()
                        .column()
                        .width(px(80.0))
                        .height(px(84.0))
                        .border(2.0)
                        .overflow(Overflow::Scroll)
                        .child(panel().width(px(76.0)).height(px(40.0)).on_drag_over(first))
                        .child(panel().width(px(76.0)).height(px(40.0)).on_drag_over(last)),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 10.0, y: 10.0 });
    harness.move_to(Point { x: 10.0, y: 150.0 });
    harness.button_up(Point { x: 10.0, y: 150.0 });

    assert_eq!(
        log.borrow().last().map(|entry| entry.0),
        Some("last"),
        "the drag below the bordered container reached its last row inside the border"
    );
}

#[test]
fn a_press_on_a_node_that_only_scrolls_reaches_its_parent() {
    let (presses, on_press) = press_counter();
    let wheels = Rc::new(Cell::new(0u32));
    let wheeled = Rc::clone(&wheels);
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        let wheeled = Rc::clone(&wheeled);
        scene(
            panel()
                .column()
                .width(px(80.0))
                .height(px(60.0))
                .on_press(on_press)
                .child(panel().width(px(80.0)).height(px(40.0)).on_wheel(move |_| {
                    wheeled.set(wheeled.get() + 1);
                    Handled::Yes
                })),
        )
    });
    harness.frame();

    harness.click(Point { x: 10.0, y: 10.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 10.0 },
    });

    assert_eq!(presses.get(), 1, "the press passed the wheel-only node");
    assert_eq!(wheels.get(), 1, "and the node still takes the wheel");
}

#[test]
fn shift_turns_a_vertical_wheel_sideways_and_leaves_a_diagonal_one_alone() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&heard);
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let log = Rc::clone(&log);
        scene(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .on_wheel(move |delta| {
                    log.borrow_mut().push(delta);
                    Handled::Yes
                }),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 10.0 });
    let shift = |harness: &mut Harness, held: bool| {
        harness.event(InputEvent::ModifiersChanged(
            smudge_core::input::Modifiers {
                shift: held,
                ..smudge_core::input::Modifiers::default()
            },
        ));
    };
    let wheel = |harness: &mut Harness, x: f32, y: f32| {
        harness.event(InputEvent::Wheel {
            delta: Point { x, y },
        });
    };

    wheel(&mut harness, 0.0, 30.0);
    shift(&mut harness, true);
    wheel(&mut harness, 0.0, 30.0);
    wheel(&mut harness, 5.0, 20.0);
    shift(&mut harness, false);
    wheel(&mut harness, 0.0, 30.0);

    assert_eq!(
        *heard.borrow(),
        [
            Point { x: 0.0, y: 30.0 },
            Point { x: 30.0, y: 0.0 },
            Point { x: 5.0, y: 20.0 },
            Point { x: 0.0, y: 30.0 },
        ]
    );
}

#[test]
fn a_drag_out_of_a_sideways_strip_past_the_page_falls_back_to_the_page() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let (_, on_press) = press_counter();
    let strip = drag_over_log(&log, "strip");
    let page = drag_over_log(&log, "page");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        scene(
            panel()
                .column()
                .width(px(200.0))
                .height(px(150.0))
                .overflow(Overflow::Scroll)
                .on_press(on_press)
                .child(
                    panel()
                        .row()
                        .width(px(200.0))
                        .height(px(50.0))
                        .shrink(0.0)
                        .overflow(Overflow::Scroll)
                        .child(
                            panel()
                                .width(px(600.0))
                                .height(px(50.0))
                                .shrink(0.0)
                                .on_drag_over(strip),
                        ),
                )
                .child(
                    panel()
                        .width(px(200.0))
                        .height(px(350.0))
                        .shrink(0.0)
                        .on_drag_over(page),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 20.0, y: 20.0 });
    harness.move_to(Point { x: 100.0, y: 190.0 });
    harness.button_up(Point { x: 100.0, y: 190.0 });

    let heard = log.borrow();
    let last = heard.last().expect("the drag reached a node");
    assert_eq!(
        last.0, "page",
        "the strip cannot scroll down, so the page it sits in takes the drag: {heard:?}"
    );
}

#[test]
fn a_drag_out_of_a_list_past_its_side_and_bottom_stays_with_the_list() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let (_, on_press) = press_counter();
    let row = drag_over_log(&log, "row");
    let page = drag_over_log(&log, "page");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        scene(
            panel()
                .row()
                .width(px(200.0))
                .height(px(150.0))
                .overflow(Overflow::Scroll)
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(100.0))
                        .height(px(400.0))
                        .shrink(0.0)
                        .on_drag_over(page),
                )
                .child(
                    panel()
                        .column()
                        .width(px(100.0))
                        .height(px(150.0))
                        .shrink(0.0)
                        .overflow(Overflow::Scroll)
                        .child(
                            panel()
                                .width(px(100.0))
                                .height(px(600.0))
                                .shrink(0.0)
                                .on_drag_over(row),
                        ),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 150.0, y: 20.0 });
    harness.move_to(Point { x: 120.0, y: 190.0 });
    harness.move_to(Point { x: 20.0, y: 195.0 });
    harness.button_up(Point { x: 20.0, y: 195.0 });

    let heard = log.borrow();
    let last = heard.last().expect("the drag reached a node");
    assert_eq!(
        last.0, "row",
        "the list can still scroll down, so its bottom row takes the drag: {heard:?}"
    );
}

#[test]
fn a_drag_beside_a_list_inside_a_page_stays_with_the_list() {
    let log: DragLog = Rc::new(RefCell::new(Vec::new()));
    let (_, on_press) = press_counter();
    let row = drag_over_log(&log, "row");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        scene(
            panel()
                .row()
                .width(px(200.0))
                .height(px(150.0))
                .overflow(Overflow::Scroll)
                .on_press(on_press)
                .child(panel().width(px(100.0)).height(px(400.0)).shrink(0.0))
                .child(
                    panel()
                        .column()
                        .width(px(100.0))
                        .height(px(150.0))
                        .shrink(0.0)
                        .overflow(Overflow::Scroll)
                        .child(
                            panel()
                                .width(px(100.0))
                                .height(px(600.0))
                                .shrink(0.0)
                                .on_drag_over(row),
                        ),
                ),
        )
    });
    harness.frame();

    harness.button_down(Point { x: 150.0, y: 20.0 });
    harness.move_to(Point { x: 40.0, y: 80.0 });
    harness.button_up(Point { x: 40.0, y: 80.0 });

    assert_eq!(
        log.borrow().last(),
        Some(&("row", Point { x: 0.0, y: 80.0 })),
        "the pointer beside the list reaches the list at its edge"
    );
}

#[test]
fn hover_only_keeps_held_hover_and_observes_a_drag_without_click_capture() {
    let (hovered, hover) = hover_log("child");
    let log = Rc::new(RefCell::new(Vec::new()));
    let drag = log.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(50.0))
                .height(px(25.0))
                .on_drag(move |step| {
                    drag.borrow_mut().push(step);
                    Handled::No
                })
                .child(panel().width(px(40.0)).height(px(20.0)).on_hover(hover)),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 10.0 });
    let outside = Point { x: 60.0, y: 24.0 };
    harness.move_to(outside);
    assert_eq!(*hovered.borrow(), [("child", true)]);
    harness.button_up(outside);
    assert_eq!(*hovered.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*log.borrow(), [Drag::Moved(outside), Drag::Ended]);
}

#[test]
fn a_disabled_press_target_stops_a_press_through_its_hover_only_child() {
    let (presses, on_press) = press_counter();
    let (hovered, hover) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(50.0))
                .height(px(25.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .disabled(true)
                        .on_press(|| {})
                        .child(panel().width(px(30.0)).height(px(20.0)).on_hover(hover)),
                ),
        )
    });
    harness.frame();
    harness.click(Point { x: 10.0, y: 10.0 });
    assert_eq!(*hovered.borrow(), [("child", true)]);
    assert_eq!(presses.get(), 0);
    harness.click(Point { x: 45.0, y: 10.0 });
    assert_eq!(presses.get(), 1);
}

#[test]
fn a_pressed_style_without_a_handler_still_takes_the_press() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(50.0))
                .height(px(25.0))
                .on_press(on_press)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .pressed(|p| p.background(Color::BLACK)),
                ),
        )
    });
    harness.frame();
    let inside = Point { x: 10.0, y: 10.0 };
    let before = harness.pixel(10, 10);
    harness.button_down(inside);
    harness.frame();
    assert_ne!(harness.pixel(10, 10), before);
    harness.button_up(inside);
    harness.frame();
    assert_eq!(harness.pixel(10, 10), before);
    assert_eq!(presses.get(), 0);
}

#[test]
fn a_layout_callback_can_open_an_initially_unchanged_eligibility_clip() {
    let (disabled, enable) = reactive::signal_local(true);
    let (radius, round) = reactive::signal_local(20.0f32);
    let (width, shrink) = reactive::signal_local(30.0f32);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(35.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.width(px(40.0)))
                .corner_radius(move || smudge_core::theme::RadiusValue::Literal(radius.get()))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .on_layout(move |rect| {
                    if rect.width() == 35.0 {
                        round.set(0.0);
                        shrink.set(25.0);
                    }
                })
                .child(
                    panel()
                        .width(move || px(width.get()))
                        .height(px(40.0))
                        .on_hover(on_child),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert!(child.borrow().is_empty());
    assert!(parent.borrow().is_empty());
    enable.set(false);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);
}

#[test]
fn expanding_a_reenabled_clip_reaches_a_corner_outside_its_previous_bounds() {
    let (disabled, disable) = reactive::signal_local(false);
    let also_disabled = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.width(px(20.0)))
                .corner_radius(move || {
                    smudge_core::theme::RadiusValue::Literal(if also_disabled.get() {
                        20.0
                    } else {
                        0.0
                    })
                })
                .responds_at(|point| point.x < 30.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .absolute()
                        .inset(smudge_core::style::Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 39.0, y: 1.0 });
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    disable.set(false);
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    assert_eq!(
        *parent.borrow(),
        [("parent", true), ("parent", false), ("parent", true)]
    );
}

#[test]
fn ordinary_release_hover_is_not_ejected_by_an_observed_clip() {
    let (disabled, enable) = reactive::signal_local(true);
    let (card, on_card) = hover_log("card");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {}))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .disabled(move || disabled.get())
                        .responds_at(|point| point.x > 10.0)
                        .hover(|patch| patch.corner_radius(20.0))
                        .on_hover(on_card)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
                ),
        )
    });
    let corner = Point { x: 41.0, y: 1.0 };
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 5.0 });
    enable.set(false);
    harness.frame();
    assert!(child.borrow().is_empty());
    harness.button_up(corner);
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*card.borrow(), [("card", true)]);
}

#[test]
fn a_layout_refresh_records_a_watched_clip_spring_overshoot() {
    check_layout_refresh_records_a_watched_clip(false);
}

#[test]
fn a_layout_refresh_records_a_watched_clip_spring_reversal() {
    check_layout_refresh_records_a_watched_clip(true);
}

fn check_layout_refresh_records_a_watched_clip(reverse: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (width, shrink) = reactive::signal_local(40.0f32);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(if reverse {
                    Spring::SMOOTH
                } else {
                    Spring::BOUNCY
                })
                .disabled(move || disabled.get())
                .disabled_style(move |patch| patch.corner_radius(if reverse { 20.0 } else { 10.0 }))
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(move || px(width.get()))
                        .height(px(40.0))
                        .on_hover(on_child),
                ),
        )
    });
    let coordinate = if reverse { 1.0 } else { 3.5 };
    harness.frame();
    harness.move_to(Point {
        x: coordinate,
        y: coordinate,
    });
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    if reverse {
        disable.set(false);
        harness.advance(Duration::from_millis(50));
        assert_eq!(*child.borrow(), [("child", true)]);
    }
    shrink.set(35.0);
    harness.advance(Duration::from_millis(if reverse { 50 } else { 190 }));
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
    if reverse {
        assert_eq!(
            *parent.borrow(),
            [
                ("parent", true),
                ("parent", false),
                ("parent", true),
                ("parent", false),
                ("parent", true),
            ]
        );
    }
}

#[test]
fn enabling_a_plain_ancestor_keeps_a_leaf_in_its_ordinary_hover_clip() {
    check_ancestor_membership_keeps_a_leaf_in_its_ordinary_hover_clip(true);
}

#[test]
fn disabling_a_plain_ancestor_keeps_a_leaf_in_its_ordinary_hover_clip() {
    check_ancestor_membership_keeps_a_leaf_in_its_ordinary_hover_clip(false);
}

fn check_ancestor_membership_keeps_a_leaf_in_its_ordinary_hover_clip(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (outer, on_outer) = hover_log("outer");
    let (middle, on_middle) = hover_log("middle");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(on_outer)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .on_hover(on_middle)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert!(outer.borrow().is_empty());
    } else {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    }

    toggle.set(!initially_disabled);
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    } else {
        assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    }
}
#[test]
fn another_clip_cannot_consume_the_settlement_of_a_discarded_hit() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (first, disable_first) = reactive::signal_local(false);
    let (second, disable_second) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .transition(Spring::SMOOTH)
                        .disabled(move || first.get())
                        .disabled_style(|patch| patch.corner_radius(20.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .disabled(move || second.get())
                        .disabled_style(|patch| patch.corner_radius(20.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(|_| {})),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    disable_first.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    disable_second.set(true);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn disabling_an_ancestor_does_not_restart_its_bound_hover_feedback() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .disabled(move || disabled.get())
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_same_frame_disabled_change_does_not_turn_bound_hover_into_feedback() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .disabled(move || disabled.get())
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_clip_change_that_still_admits_the_pointer_keeps_ordinary_child_hover() {
    check_irrelevant_outer_rounding_keeps_the_leaf(false);
}

fn check_irrelevant_outer_rounding_keeps_the_leaf(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (outer, on_outer) = hover_log("outer");
    let (middle, on_middle) = hover_log("middle");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.corner_radius(1.0))
                .on_hover(on_outer)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .on_hover(on_middle)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert!(outer.borrow().is_empty());
    } else {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    }

    toggle.set(!initially_disabled);
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    } else {
        assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    }
}

#[test]
fn the_outer_clip_settlement_records_the_inner_clips_painted_overshoot() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, enable) = reactive::signal_local(true);
    let inner_disabled = disabled.clone();
    let (inner, on_inner) = hover_log("inner");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(0.0)
            .transition(Spring {
                stiffness: 10000.0,
                damping: 200.0,
                mass: 1.0,
            })
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.corner_radius(20.0))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .corner_radius(10.0)
                    .transition(Spring::BOUNCY)
                    .disabled(move || inner_disabled.get())
                    .disabled_style(|patch| patch.corner_radius(0.0))
                    .on_hover(on_inner)
                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 3.5, y: 3.5 });
    assert!(inner.borrow().is_empty());
    assert!(leaf.borrow().is_empty());

    enable.set(false);
    harness.frame();
    harness.advance(Duration::from_millis(190));
    assert_eq!(*inner.borrow(), [("inner", true)]);
    assert!(leaf.borrow().is_empty());

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*inner.borrow(), [("inner", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn a_plain_disabled_change_does_not_adopt_an_active_hover_spring() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .transition(smudge_core::animation::Spring::SMOOTH)
            .disabled(move || disabled.get())
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    harness.advance(std::time::Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn a_bound_clip_from_the_disabled_leaves_settles_on_capture_release() {
    let (disabled, disable) = reactive::signal_local(false);
    let (ancestor, mut on_ancestor) = hover_log("ancestor");
    let (over, set_over) = reactive::signal_local(false);
    let (child, on_child) = hover_log("child");
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .corner_radius(move || if over.get() { 0.0.into() } else { 20.0.into() })
                .disabled(move || disabled.get())
                .on_hover(move |inside| {
                    on_ancestor(inside);
                    set_over.set(inside);
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    let middle = Point { x: 20.0, y: 20.0 };
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.move_to(middle);
    harness.frame();
    harness.button_down(corner);
    disable.set(true);
    harness.frame();
    assert_eq!(*ancestor.borrow(), [("ancestor", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);

    harness.button_up(corner);
    assert_eq!(presses.get(), 1, "the painted clip included the release");
    harness.frame();
    assert_eq!(
        *ancestor.borrow(),
        [("ancestor", true), ("ancestor", false)]
    );
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    harness.move_to(corner);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn a_paint_only_disabled_selector_keeps_the_current_leaf_hovered() {
    let initially_disabled = false;
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (outer, on_outer) = hover_log("outer");
    let (middle, on_middle) = hover_log("middle");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .style_name("shell")
                .disabled(move || disabled.get())
                .on_hover(on_outer)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .on_hover(on_middle)
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .style_name("tile")
                                .on_hover(on_leaf),
                        ),
                ),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "disabled-paint.css",
        "shell:disabled tile { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert!(outer.borrow().is_empty());
    } else {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    }

    toggle.set(!initially_disabled);
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    } else {
        assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    }
}

#[test]
fn a_disabled_ancestor_can_still_make_a_css_only_child_hoverable() {
    let (disabled, disable) = reactive::signal_local(false);
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile"))
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "disabled-responder.css",
        "tile { background: black; } shell:disabled tile:hover { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 0, 0, 255]));

    disable.set(true);
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 128, 0, 255]));
    disable.set(false);
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 0, 0, 255]));
}

#[test]
fn a_disabled_leave_keeps_its_earlier_external_clip_check() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, set_hovered) = reactive::signal_local(false);
    let radius_disabled = disabled.clone();
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(move || {
                if radius_disabled.get() {
                    if hovered.get() {
                        12.0.into()
                    } else {
                        20.0.into()
                    }
                } else {
                    0.0.into()
                }
            })
            .disabled(move || disabled.get())
            .on_hover(move |inside| set_hovered.set(inside))
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf))
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn a_closing_outer_clip_reaches_a_child_opened_by_an_earlier_projection() {
    let (outer_disabled, disable_outer) = reactive::signal_local(false);
    let (inner_disabled, disable_inner) = reactive::signal_local(false);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .disabled(move || outer_disabled.get())
            .disabled_style(|patch| patch.corner_radius(20.0))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .corner_radius(20.0)
                    .disabled(move || inner_disabled.get())
                    .disabled_style(|patch| patch.corner_radius(0.0).width(px(35.0)))
                    .responds_at(|point| point.x > 10.0)
                    .on_layout(move |rect| {
                        if rect.width() == 35.0 {
                            disable_outer.set(true);
                        }
                    })
                    .child(panel().width(px(30.0)).height(px(40.0)).on_hover(on_leaf)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert!(leaf.borrow().is_empty());

    disable_inner.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn a_paint_only_disabled_rule_on_the_ancestor_keeps_its_leaf_hovered() {
    let initially_disabled = false;
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (outer, on_outer) = hover_log("outer");
    let (middle, on_middle) = hover_log("middle");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .style_name("shell")
                .disabled(move || disabled.get())
                .on_hover(on_outer)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .on_hover(on_middle)
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .style_name("tile")
                                .on_hover(on_leaf),
                        ),
                ),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "disabled-paint.css",
        "shell:hover { background: red; } shell:disabled { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert!(outer.borrow().is_empty());
    } else {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    }

    toggle.set(!initially_disabled);
    harness.frame();
    assert!(!harness.app().stats().layout_ran);
    assert_eq!(*middle.borrow(), [("middle", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert_eq!(*outer.borrow(), [("outer", true)]);
    } else {
        assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    }
}

#[test]
fn an_overflowing_descendant_can_make_its_css_only_ancestor_hoverable() {
    let (disabled, disable) = reactive::signal_local(false);
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(20.0))
                    .height(px(40.0))
                    .overflow(Overflow::Visible)
                    .style_name("tile")
                    .child(
                        panel()
                            .absolute()
                            .inset(smudge_core::style::Edges::all(px(0.0)))
                            .width(px(40.0))
                            .height(px(40.0)),
                    ),
            )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "disabled-responder.css",
        "tile { background: black; } shell:disabled tile:hover { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 30.0, y: 15.0 });
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 0, 0, 255]));

    disable.set(true);
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 128, 0, 255]));
    disable.set(false);
    harness.frame();
    assert_eq!(harness.pixel(15, 15), Some([0, 0, 0, 255]));
}

#[test]
fn an_equal_external_memo_does_not_turn_bound_hover_into_external_geometry() {
    let (mode, set_mode) = reactive::signal_local(0u8);
    let compact_mode = mode.clone();
    let compact = reactive::Memo::new(move || compact_mode.get() == 2);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .disabled(move || mode.get() == 1)
            .corner_radius(move || {
                if compact.get() {
                    8.0.into()
                } else if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*child.borrow(), [("child", true)]);

    set_mode.set(1);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn enabling_a_stylesheet_ancestor_can_make_it_the_first_hover_target() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .on_hover(on_parent)
            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile"))
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "parent-response.css",
        "shell:hover { background: red; } shell:disabled tile { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    assert!(parent.borrow().is_empty());
    enable.set(false);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
}

#[test]
fn disabling_an_overlay_host_releases_a_now_masked_css_hover_pin() {
    let (disabled, disable) = reactive::signal_local(false);
    let first = Rc::new(RefCell::new(Vec::new()));
    let second = Rc::new(RefCell::new(Vec::new()));
    let first_log = first.clone();
    let second_log = second.clone();
    let mut harness = Harness::new(200.0, 110.0, 1.0, move || {
        scene(
            panel()
                .width(px(20.0))
                .height(px(20.0))
                .style_name("host")
                .disabled(move || disabled.get())
                .overlay(
                    RwSignal::new(true),
                    smudge_core::element::Placement::Below,
                    move || {
                        let first_log = first_log.clone();
                        let second_log = second_log.clone();
                        panel()
                            .row()
                            .width(px(140.0))
                            .height(px(30.0))
                            .child(panel().style_name("first").on_hover(move |inside| {
                                first_log.borrow_mut().push(("first", inside))
                            }))
                            .child(panel().width(px(60.0)).height(px(30.0)).on_hover(
                                move |inside| second_log.borrow_mut().push(("second", inside)),
                            ))
                    },
                ),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "host-pin.css",
        "first { width: 80px; height: 30px; } first:hover { width: 20px; } host:disabled first { width: 20px; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 30.0 });
    assert!(harness.frame().layout_ran);
    assert_eq!(*first.borrow(), [("first", true)]);
    assert!(second.borrow().is_empty());

    disable.set(true);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*first.borrow(), [("first", true), ("first", false)]);
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn a_shared_signal_keeps_its_external_change_when_hover_writes_last() {
    check_shared_signal_disabled_change(false);
}

#[test]
fn a_shared_signal_keeps_its_external_change_when_hover_writes_first() {
    check_shared_signal_disabled_change(true);
}

fn check_shared_signal_disabled_change(hover_first: bool) {
    let state = RwSignal::new((false, false));
    let view = state.clone();
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let radius = view.clone();
        let disabled = view.clone();
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get().0)
            .corner_radius(move || {
                if radius.get().0 {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_leaf(inside);
                view.set((view.get().0, inside));
            }))
    });
    harness.frame();
    let point = Point { x: 0.5, y: 0.5 };
    if hover_first {
        harness.move_to(point);
        state.set((true, state.get().1));
    } else {
        state.set((true, false));
        harness.move_to(point);
    }
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn an_enabled_nonresponder_can_block_the_previous_hover() {
    check_disabled_blocker_changes_raw_hit(true);
}

#[test]
fn disabling_a_nonresponder_can_expose_the_lower_hover_target() {
    check_disabled_blocker_changes_raw_hit(false);
}

fn check_disabled_blocker_changes_raw_hit(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (lower, on_lower) = hover_log("lower");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_lower))
                .child(
                    panel()
                        .absolute()
                        .inset(smudge_core::style::Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .style_name("shell")
                        .disabled(move || disabled.get())
                        .child(panel().width(px(5.0)).height(px(5.0)).style_name("tile")),
                ),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "nonresponding-blocker.css",
        "shell:disabled tile { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 25.0, y: 25.0 });
    harness.frame();
    if initially_disabled {
        assert_eq!(*lower.borrow(), [("lower", true)]);
    } else {
        assert!(lower.borrow().is_empty());
    }
    toggle.set(!initially_disabled);
    harness.frame();
    if initially_disabled {
        assert_eq!(*lower.borrow(), [("lower", true), ("lower", false)]);
    } else {
        assert_eq!(*lower.borrow(), [("lower", true)]);
    }
}

#[test]
fn a_pointer_beyond_a_responder_through_visible_overflow_is_not_a_layout_pin() {
    let (disabled, disable) = reactive::signal_local(false);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .style_name("shell")
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .hover(|patch| patch.corner_radius(20.0))
                        .responds_at(|point| point.x > 10.0)
                        .child(
                            panel()
                                .width(px(20.0))
                                .height(px(40.0))
                                .overflow(Overflow::Visible)
                                .on_hover(on_leaf)
                                .child(
                                    panel()
                                        .absolute()
                                        .inset(smudge_core::style::Edges::all(px(0.0)))
                                        .width(px(40.0))
                                        .height(px(40.0)),
                                ),
                        ),
                ),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "direct-shell.css",
        "shell:hover { background: red; } shell:disabled { background: green; }",
    );
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 39.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn a_batch_of_off_pointer_enables_does_not_rehit_per_node() {
    let probes = Rc::new(Cell::new(0));
    let seen = probes.clone();
    let (disabled, enable) = reactive::signal_local(true);
    let mut harness = Harness::new(1000.0, 64.0, 1.0, move || {
        let mut row = panel().row().child(
            panel()
                .width(px(20.0))
                .height(px(20.0))
                .on_hover(|_| {})
                .responds_at(move |_| {
                    seen.set(seen.get() + 1);
                    true
                }),
        );
        for _ in 0..40 {
            let disabled = disabled.clone();
            row = row.child(
                panel()
                    .width(px(20.0))
                    .height(px(20.0))
                    .overflow(Overflow::Clip)
                    .disabled(move || disabled.get())
                    .on_hover(|_| {}),
            );
        }
        row
    });
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 10.0 });
    harness.frame();
    probes.set(0);
    enable.set(false);
    harness.frame();
    assert!(
        probes.get() <= 3,
        "40 off-path enables probed the existing target {} times",
        probes.get()
    );
}

#[test]
fn a_later_sibling_can_displace_a_still_containing_hover_hit() {
    let (disabled, disable) = reactive::signal_local(false);
    let (spacer, bring_under_pointer) = reactive::signal_local(60.0f32);
    let (child, on_child) = hover_log("child");
    let (sibling, on_sibling) = hover_log("sibling");
    let mut harness = Harness::new(200.0, 80.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(panel().width(move || px(spacer.get())).height(px(28.0)))
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(28.0))
                        .overflow(Overflow::Visible)
                        .disabled(move || disabled.get())
                        .hover(|patch| patch.width(px(20.0)))
                        .disabled_style(|patch| patch.width(px(20.0)))
                        .child(
                            panel()
                                .absolute()
                                .inset(smudge_core::style::Edges::all(px(0.0)))
                                .width(px(60.0))
                                .height(px(24.0))
                                .on_hover(on_child),
                        ),
                )
                .child(
                    panel()
                        .width(px(70.0))
                        .height(px(26.0))
                        .on_hover(on_sibling),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 40.0, y: 5.0 });
    assert!(child.borrow().is_empty());

    bring_under_pointer.set(0.0);
    assert!(harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(sibling.borrow().is_empty());

    disable.set(true);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*sibling.borrow(), [("sibling", true)]);
}

#[test]
fn a_second_external_radius_change_cannot_disarm_an_active_eligibility_clip() {
    use smudge_core::animation::Spring;
    use smudge_core::theme::{CornerRadii, CornerValues};
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (other_radius, round_other) = reactive::signal_local(0.0f32);
    let radius_disabled = disabled.clone();
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .transition(Spring::SMOOTH)
            .disabled(move || disabled.get())
            .corner_radii(move || {
                CornerValues::Physical(CornerRadii {
                    top_left: if radius_disabled.get() {
                        20.0.into()
                    } else {
                        0.0.into()
                    },
                    bottom_right: other_radius.get().into(),
                    ..CornerRadii::default()
                })
            })
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf))
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    round_other.set(4.0);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn disabled_ancestor_hover_restores_a_descendant_css_responder_when_reenabled() {
    let (disabled, disable) = reactive::signal_local(false);
    let (middle, on_middle) = hover_log("middle");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel()
            .row()
            .width(px(80.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(|_| {})
            .disabled(move || disabled.get())
            .child(panel().width(px(20.0)).height(px(40.0)))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .responds_at(|_| false)
                    .on_hover(on_middle)
                    .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "hover-responder.css",
        "shell:hover tile:hover { background: green; } shell:disabled { background: red; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    harness.move_to(Point { x: 30.0, y: 5.0 });
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*middle.borrow(), [("middle", true), ("middle", false)]);

    disable.set(false);
    harness.frame();
    assert_eq!(
        *middle.borrow(),
        [("middle", true), ("middle", false), ("middle", true)]
    );
    assert_eq!(harness.pixel(30, 5), Some([0, 128, 0, 255]));
}

#[test]
fn a_hover_binding_cannot_inherit_an_external_clip_value_it_replaced() {
    let (disabled, disable) = reactive::signal_local(false);
    let (compact, make_compact) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get())
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else if compact.get() {
                    1.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_hover(move |inside| {
                        on_child(inside);
                        record.set(inside);
                    }),
            )
    });
    harness.frame();
    make_compact.set(true);
    reactive::flush();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn an_ancestor_enable_can_close_its_descendants_independently_bound_clip() {
    check_ancestor_disabled_updates_a_descendant_clip(true);
}

#[test]
fn an_ancestor_disable_can_open_its_descendants_independently_bound_clip() {
    check_ancestor_disabled_updates_a_descendant_clip(false);
}

fn check_ancestor_disabled_updates_a_descendant_clip(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let clip_disabled = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .responds_at(|point| point.x > 10.0)
            .on_hover(on_parent)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .corner_radius(move || {
                        if clip_disabled.get() {
                            0.0.into()
                        } else {
                            20.0.into()
                        }
                    })
                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    if initially_disabled {
        assert_eq!(*child.borrow(), [("child", true)]);
    } else {
        assert!(child.borrow().is_empty());
    }

    toggle.set(!initially_disabled);
    harness.frame();
    if initially_disabled {
        assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    } else {
        assert_eq!(*child.borrow(), [("child", true)]);
    }
    assert!(parent.borrow().is_empty());
}

#[test]
fn enabling_a_descendant_can_close_its_ancestors_independently_bound_clip() {
    check_descendant_disabled_updates_an_ancestor_clip(true);
}

#[test]
fn disabling_a_descendant_can_open_its_ancestors_independently_bound_clip() {
    check_descendant_disabled_updates_an_ancestor_clip(false);
}

fn check_descendant_disabled_updates_an_ancestor_clip(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let clip_disabled = disabled.clone();
    let (middle, on_middle) = hover_log("middle");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(move || {
                if clip_disabled.get() {
                    0.0.into()
                } else {
                    20.0.into()
                }
            })
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .disabled(move || disabled.get())
                    .responds_at(|point| point.x > 10.0)
                    .on_hover(on_middle)
                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(middle.borrow().is_empty());
    if initially_disabled {
        assert_eq!(*child.borrow(), [("child", true)]);
    } else {
        assert!(child.borrow().is_empty());
    }

    toggle.set(!initially_disabled);
    harness.frame();
    if initially_disabled {
        assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    } else {
        assert_eq!(*child.borrow(), [("child", true)]);
    }
    assert!(middle.borrow().is_empty());
}

#[test]
fn ordinary_feedback_at_one_corner_does_not_disarm_another_corners_eligibility_spring() {
    use smudge_core::animation::Spring;
    use smudge_core::theme::{CornerRadii, CornerValues};
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let radius_disabled = disabled.clone();
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(Spring::SMOOTH)
                .disabled(move || disabled.get())
                .corner_radii(move || {
                    CornerValues::Physical(CornerRadii {
                        top_left: if radius_disabled.get() {
                            20.0.into()
                        } else {
                            0.0.into()
                        },
                        bottom_right: if hovered.get() {
                            4.0.into()
                        } else {
                            0.0.into()
                        },
                        ..CornerRadii::default()
                    })
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(move |inside| {
                            on_leaf(inside);
                            record.set(inside);
                        }),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 60.0, y: 10.0 });
    disable.set(true);
    harness.frame();
    assert!(leaf.borrow().is_empty());

    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn an_ordinary_corner_does_not_cancel_a_different_unpaired_external_corner() {
    use smudge_core::theme::{CornerRadii, CornerValues};
    let (disabled, disable) = reactive::signal_local(false);
    let (rounded, round) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get())
            .corner_radii(move || {
                CornerValues::Physical(CornerRadii {
                    top_left: if rounded.get() {
                        20.0.into()
                    } else {
                        0.0.into()
                    },
                    bottom_right: if hovered.get() {
                        4.0.into()
                    } else {
                        0.0.into()
                    },
                    ..CornerRadii::default()
                })
            })
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_hover(move |inside| {
                        on_leaf(inside);
                        record.set(inside);
                    }),
            )
    });
    harness.frame();
    round.set(true);
    reactive::flush();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn a_disabled_ancestor_can_keep_a_descendants_already_moving_external_clip() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (rounding, round) = reactive::signal_local(false);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .transition(Spring::SMOOTH)
                    .corner_radius(move || {
                        if rounding.get() {
                            20.0.into()
                        } else {
                            0.0.into()
                        }
                    })
                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    round.set(true);
    harness.frame();
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn a_css_only_response_change_cannot_be_accepted_as_a_raw_hit_change() {
    let (disabled, disable) = reactive::signal_local(false);
    let (leaf, on_leaf) = hover_log("leaf");
    let (middle, on_middle) = hover_log("middle");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .on_hover(|_| {})
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .hover(|patch| patch.corner_radius(20.0))
                    .responds_at(|point| point.x > 10.0)
                    .on_hover(on_middle)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .on_hover(on_leaf)
                            .child(
                                panel()
                                    .width(px(40.0))
                                    .height(px(40.0))
                                    .style_name("decoration")
                                    .responds_at(|_| false),
                            ),
                    ),
            )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "decoration-state.css",
        "shell:disabled decoration:hover { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*middle.borrow(), [("middle", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*middle.borrow(), [("middle", true)]);
}
#[test]
fn disabling_an_ancestor_rechecks_the_enabled_childs_current_response_region() {
    let (disabled, disable) = reactive::signal_local(false);
    let region = disabled.clone();
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .responds_at(move |point| !region.get() || point.x < 2.0)
                    .on_hover(on_child),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    disable.set(false);
    assert!(!harness.frame().layout_ran);
    assert_eq!(
        *child.borrow(),
        [("child", true), ("child", false), ("child", true)]
    );
}

#[test]
fn settling_two_closing_ancestor_clips_drops_the_previous_child_hover() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let inside = disabled.clone();
    let (outer, on_outer) = hover_log("outer");
    let (inner, on_inner) = hover_log("inner");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.corner_radius(20.0))
            .transition(Spring::SMOOTH)
            .on_hover(on_outer)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .disabled(move || inside.get())
                    .disabled_style(|patch| patch.corner_radius(20.0))
                    .transition(Spring::SMOOTH)
                    .on_hover(on_inner)
                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    assert_eq!(*inner.borrow(), [("inner", true), ("inner", false)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn disabling_adopts_an_external_clip_that_has_already_closed_past_the_pointer() {
    check_adopted_animated_clip_after_crossing(false, false);
}

#[test]
fn enabling_adopts_an_external_clip_that_has_already_opened_past_the_pointer() {
    check_adopted_animated_clip_after_crossing(true, false);
}

#[test]
fn disabling_adopts_a_fully_settled_external_clip() {
    check_adopted_animated_clip_after_crossing(false, true);
}

#[test]
fn enabling_adopts_a_fully_settled_external_clip() {
    check_adopted_animated_clip_after_crossing(true, true);
}

fn check_adopted_animated_clip_after_crossing(opens: bool, settled: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(opens);
    let (radii, round) = reactive::signal_local(if opens { 20.0 } else { 0.0 });
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .transition(Spring::SMOOTH)
                .corner_radius(move || radii.get().into())
                .disabled(move || disabled.get())
                .responds_at(|point| point.x > 10.0)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    round.set(if opens { 0.0 } else { 20.0 });
    harness.frame();
    let delay = if settled {
        3_000
    } else if opens {
        300
    } else {
        150
    };
    harness.advance(Duration::from_millis(delay));
    harness.frame();
    if opens {
        assert!(leaf.borrow().is_empty());
    } else {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
    }

    disable.set(!opens);
    harness.frame();
    if opens {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
    } else {
        assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    }
}

#[test]
fn a_pointer_move_does_not_acknowledge_future_external_clip_motion() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (radii, round) = reactive::signal_local(0.0f32);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .transition(Spring::SMOOTH)
            .corner_radius(move || radii.get().into())
            .disabled(move || disabled.get())
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf))
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    round.set(20.0);
    harness.frame();
    harness.move_to(Point { x: 2.0, y: 1.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn enabling_a_stylesheet_ancestor_preserves_a_pin_when_the_raw_hit_was_removed() {
    check_reenabled_ancestor_keeps_pin_after_leaf_withdrawal(true);
}

#[test]
fn enabling_a_stylesheet_ancestor_cannot_reenter_a_hidden_pinned_leaf() {
    check_reenabled_ancestor_keeps_pin_after_leaf_withdrawal(false);
}

fn check_reenabled_ancestor_keeps_pin_after_leaf_withdrawal(remove: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let (shown, show_child) = reactive::signal_local(true);
    let (grandparent, on_grandparent) = hover_log("grandparent");
    let (outer, on_outer) = hover_log("outer");
    let (leaf, leaf_hover) = hover_log("leaf");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        let leaf_hover = Rc::new(RefCell::new(leaf_hover));
        let leaf_view = move || {
            let leaf_hover = leaf_hover.clone();
            panel()
                .width(px(60.0))
                .height(px(24.0))
                .on_hover(move |inside| (leaf_hover.borrow_mut())(inside))
        };
        let outer = panel()
            .row()
            .width(px(60.0))
            .height(px(24.0))
            .overflow(Overflow::Clip)
            .on_hover(on_outer)
            .hover(|patch| patch.width(px(20.0)));
        let outer = if remove {
            outer.child(
                show(move || shown.get(), leaf_view)
                    .width(px(60.0))
                    .height(px(24.0)),
            )
        } else {
            outer.child(leaf_view().hidden(move || !shown.get()))
        };
        scene(
            panel()
                .row()
                .style_name("shell")
                .disabled(move || disabled.get())
                .on_hover(on_grandparent)
                .child(outer)
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "pinned-responder.css",
        "shell:disabled { background: red; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert!(grandparent.borrow().is_empty());

    show_child.set(false);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    let withdrawn = leaf.borrow().clone();
    if !remove {
        assert_eq!(withdrawn, [("leaf", true), ("leaf", false)]);
    }

    enable.set(false);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*grandparent.borrow(), [("grandparent", true)]);
    assert_eq!(*leaf.borrow(), withdrawn);
}

#[test]
fn a_closing_disabled_clip_reaches_the_old_path_behind_ordinary_hover_rounding() {
    check_disabled_clip_behind_hover_rounding(false);
}

#[test]
fn a_settling_disabled_clip_reaches_the_old_path_behind_ordinary_hover_rounding() {
    check_disabled_clip_behind_hover_rounding(true);
}

fn check_disabled_clip_behind_hover_rounding(animated: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let inner = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.corner_radius(20.0))
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf));
        let inner = if animated {
            inner.transition(Spring::SMOOTH)
        } else {
            inner
        };
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .hover(|patch| patch.corner_radius(20.0))
            .on_hover(|_| {})
            .child(inner)
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    disable.set(true);
    harness.frame();
    if animated {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
        harness.advance(Duration::from_secs(3));
        harness.frame();
    }
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn an_unrelated_disabled_border_does_not_adopt_a_bound_hover_radius() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .disabled(move || disabled.get())
            .disabled_style(|patch| {
                patch.border_edges(smudge_core::style::Edges {
                    right: 1.0,
                    ..smudge_core::style::Edges::all(0.0)
                })
            })
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}
#[test]
fn making_a_disabled_ancestor_clip_does_not_adopt_a_bound_hover_radius() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (child, mut on_child) = hover_log("child");
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .overflow(Overflow::Visible)
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.overflow(Overflow::Clip))
            .corner_radius(move || {
                if hovered.get() {
                    12.0.into()
                } else {
                    0.0.into()
                }
            })
            .child(panel().grow(1.0).on_hover(move |inside| {
                on_child(inside);
                record.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*child.borrow(), [("child", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn losing_a_css_responder_does_not_replace_the_frames_accepted_raw_hit() {
    let (disabled, disable) = reactive::signal_local(true);
    let (leaf, on_leaf) = hover_log("leaf");
    let (middle, on_middle) = hover_log("middle");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .on_hover(|_| {})
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .hover(|patch| patch.corner_radius(20.0))
                    .responds_at(|point| point.x > 10.0)
                    .on_hover(on_middle)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .on_hover(on_leaf)
                            .child(
                                panel()
                                    .width(px(40.0))
                                    .height(px(40.0))
                                    .style_name("decoration"),
                            ),
                    ),
            )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "decoration-state.css",
        "shell:disabled decoration:hover { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*middle.borrow(), [("middle", true)]);

    disable.set(false);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*middle.borrow(), [("middle", true)]);
}
#[test]
fn a_new_css_responder_does_not_replace_an_unrelated_raw_hit() {
    let (disabled, disable) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("lower-shell")
                    .disabled(move || disabled.get())
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("fallback"),
                    ),
            )
            .child(
                panel()
                    .absolute()
                    .inset(smudge_core::style::Edges::all(px(0.0)))
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .disabled(true)
                    .corner_radius(move || {
                        if hovered.get() {
                            20.0.into()
                        } else {
                            0.0.into()
                        }
                    })
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .on_hover(move |inside| {
                                on_leaf(inside);
                                record.set(inside);
                            }),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "css-responder-raw-hit.css",
        "lower-shell:disabled fallback:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    disable.set(true);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn reenabled_css_hover_follows_each_new_descendant_response_on_the_cached_path() {
    let (disabled, disable) = reactive::signal_local(false);
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(|_| {})
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "nested-hover-responders.css",
        "shell:hover wrapper:hover { background: red; } shell:hover bridge:hover tile:hover { background: green; } shell:disabled { background: black; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    for x in [5.0, 6.0, 7.0] {
        harness.move_to(Point { x, y: 5.0 });
        harness.frame();
    }
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(7, 5), Some([0, 128, 0, 255]));
    disable.set(true);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
    disable.set(false);
    harness.frame();
    assert_eq!(
        *bridge.borrow(),
        [("bridge", true), ("bridge", false), ("bridge", true)]
    );
    assert_eq!(harness.pixel(7, 5), Some([0, 128, 0, 255]));
}

#[test]
fn resizing_an_eligibility_clip_does_not_project_another_ordinary_corner() {
    use smudge_core::theme::{CornerRadii, CornerValues};
    let (disabled, disable) = reactive::signal_local(false);
    let (rounded, round) = reactive::signal_local(false);
    let (hovered, record) = reactive::signal_local(false);
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|patch| patch.width(px(39.0)))
                .corner_radii(move || {
                    CornerValues::Physical(CornerRadii {
                        top_left: if hovered.get() {
                            4.0.into()
                        } else {
                            0.0.into()
                        },
                        bottom_right: if rounded.get() {
                            20.0.into()
                        } else {
                            0.0.into()
                        },
                        ..CornerRadii::default()
                    })
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(move |inside| {
                            on_leaf(inside);
                            record.set(inside);
                        }),
                ),
        )
    });
    harness.frame();
    round.set(true);
    reactive::flush();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    disable.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn starting_to_clip_does_not_resurrect_a_radius_overwritten_before_paint() {
    let (disabled, disable) = reactive::signal_local(false);
    let (compact, make_compact) = reactive::signal_local(false);
    let (entered, record) = reactive::signal_local(false);
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Visible)
            .disabled(move || disabled.get())
            .disabled_style(|patch| patch.overflow(Overflow::Clip))
            .corner_radius(move || {
                if entered.get() || !compact.get() {
                    0.0.into()
                } else {
                    12.0.into()
                }
            })
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_hover(move |inside| {
                        on_leaf(inside);
                        if inside {
                            record.set(true);
                        }
                    }),
            )
    });
    harness.frame();
    make_compact.set(true);
    reactive::flush();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    reactive::flush();
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn starting_to_clip_watches_an_external_radius_queued_first() {
    check_starting_clip_keeps_queued_radius_watch(false);
}

#[test]
fn starting_to_clip_watches_an_external_radius_queued_after_overflow() {
    check_starting_clip_keeps_queued_radius_watch(true);
}

fn check_starting_clip_keeps_queued_radius_watch(overflow_first: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, enable) = reactive::signal_local(true);
    let (radius, round) = reactive::signal_local(0.0f32);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|style| style.overflow(Overflow::Visible))
                .transition(Spring::SMOOTH)
                .corner_radius(move || radius.get().into())
                .responds_at(|point| point.x > 10.0)
                .on_hover(on_parent)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_child)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert!(parent.borrow().is_empty());
    if overflow_first {
        enable.set(false);
        reactive::flush();
        round.set(20.0);
    } else {
        round.set(20.0);
        reactive::flush();
        enable.set(false);
    }
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn disabling_a_hover_target_follows_deeper_css_responses_after_repicking() {
    check_css_responses_after_disability_repick(false);
}

#[test]
fn releasing_a_disabled_hover_target_follows_deeper_css_responses_after_repicking() {
    check_css_responses_after_disability_repick(true);
}

fn check_css_responses_after_disability_repick(held: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(on_shell)
            .on_press(|| {})
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "nested-disabled-hover-responders.css",
        "shell:disabled wrapper:hover { background: red; } shell:disabled bridge:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let point = Point { x: 5.0, y: 5.0 };
    harness.move_to(point);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(bridge.borrow().is_empty());
    if held {
        harness.button_down(point);
    }
    disable.set(true);
    harness.frame();
    if held {
        assert_eq!(*shell.borrow(), [("shell", true)]);
        assert!(bridge.borrow().is_empty());
        harness.button_up(point);
        harness.frame();
    }
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(5, 5), Some([0, 128, 0, 255]));
}

#[test]
fn a_follow_up_after_repicking_does_not_undo_the_accepted_css_target() {
    let (disabled, disable) = reactive::signal_local(false);
    let (inside, set_inside) = reactive::signal_local(true);
    let (bridge, mut on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(|_| {})
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .responds_at(|_| false)
                    .on_hover(move |hovered| {
                        on_bridge(hovered);
                        if hovered {
                            set_inside.set(false);
                        }
                    })
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .responds_at(move |_| inside.get())
                            .child(panel().width(px(40.0)).height(px(40.0))),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "repick-must-only-look-deeper.css",
        "shell:disabled wrapper:hover { background: red; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let point = Point { x: 5.0, y: 5.0 };
    harness.move_to(point);
    harness.frame();
    assert!(bridge.borrow().is_empty());

    disable.set(true);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(5, 5), Some([255, 0, 0, 255]));

    harness.move_to(point);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
}

#[test]
fn a_cached_hover_selection_stays_accepted_during_its_own_follow_up() {
    let (disabled, enable) = reactive::signal_local(true);
    let (inside, set_inside) = reactive::signal_local(true);
    let (parent, mut on_parent) = hover_log("parent");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .responds_at(move |_| inside.get())
            .on_hover(move |hovered| {
                on_parent(hovered);
                set_inside.set(!hovered);
            })
            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile"))
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "cached-response-callback.css",
        "shell:hover { background: red; } shell:disabled tile { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    let point = Point { x: 15.0, y: 15.0 };
    harness.move_to(point);
    harness.frame();
    assert!(parent.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(harness.pixel(15, 15), Some([255, 0, 0, 255]));

    harness.move_to(point);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn settling_an_eligibility_clip_follows_a_deeper_stylesheet_responder() {
    use smudge_core::animation::Spring;
    use std::time::Duration;

    let (disabled, disable) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .overflow(Overflow::Clip)
            .corner_radius(20.0)
            .disabled_style(|p| p.corner_radius(0.0))
            .transition(Spring::SMOOTH)
            .on_hover(on_shell)
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "settled-disabled-hover-responders.css",
        "shell:disabled wrapper:hover { background: red; } shell:disabled bridge:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(bridge.borrow().is_empty());

    disable.set(true);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert!(bridge.borrow().is_empty());

    harness.advance(Duration::from_secs(3));
    harness.frame();
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(1, 1), Some([0, 128, 0, 255]));
}

#[test]
fn a_disabled_region_repick_can_extend_a_stylesheet_hover_path() {
    check_an_intrinsic_region_repick_can_extend_a_stylesheet_hover_path(false);
}

#[test]
fn a_released_region_repick_can_extend_a_stylesheet_hover_path() {
    check_an_intrinsic_region_repick_can_extend_a_stylesheet_hover_path(true);
}

fn check_an_intrinsic_region_repick_can_extend_a_stylesheet_hover_path(held: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let response_state = disabled.clone();
    let (shell, on_shell) = hover_log("shell");
    let (wrapper, on_wrapper) = hover_log("wrapper");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(on_shell)
            .on_press(|| {})
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("wrapper")
                    .responds_at(move |_| response_state.get())
                    .on_hover(on_wrapper)
                    .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "region-deeper-hover-responders.css",
        "shell:disabled wrapper:hover { background: red; } shell:disabled wrapper:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let point = Point { x: 5.0, y: 5.0 };
    harness.move_to(point);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(wrapper.borrow().is_empty());

    if held {
        harness.button_down(point);
    }
    disable.set(true);
    harness.frame();
    if held {
        assert_eq!(*shell.borrow(), [("shell", true)]);
        assert!(wrapper.borrow().is_empty());
        harness.button_up(point);
        harness.frame();
    }
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert_eq!(*wrapper.borrow(), [("wrapper", true)]);
    assert_eq!(harness.pixel(5, 5), Some([0, 128, 0, 255]));
}

#[test]
fn a_synchronous_eligibility_clip_follows_a_new_stylesheet_responder() {
    let (disabled, disable) = reactive::signal_local(false);
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(20.0)
            .disabled_style(|p| p.corner_radius(0.0))
            .on_hover(|_| {})
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .on_hover(on_bridge)
                    .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "synchronous-disabled-hover-responders.css",
        "bridge:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(bridge.borrow().is_empty());

    disable.set(true);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(1, 1), Some([0, 128, 0, 255]));
}

#[test]
fn a_release_supersedes_older_stylesheet_response_work() {
    let (disabled, disable) = reactive::signal_local(false);
    let (inside, set_inside) = reactive::signal_local(true);
    let (bridge, mut on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(120.0, 65.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {}))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .style_name("shell")
                        .on_hover(|_| {})
                        .disabled(move || disabled.get())
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .responds_at(|_| false)
                                .on_hover(move |hovered| {
                                    on_bridge(hovered);
                                    if hovered {
                                        set_inside.set(false);
                                    }
                                })
                                .child(
                                    panel()
                                        .width(px(40.0))
                                        .height(px(40.0))
                                        .style_name("wrapper")
                                        .responds_at(move |_| inside.get())
                                        .child(panel().width(px(40.0)).height(px(40.0))),
                                ),
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "release-supersedes-old-response.css",
        "shell:disabled wrapper:hover { background: red; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let captured = Point { x: 5.0, y: 5.0 };
    let next = Point { x: 45.0, y: 5.0 };
    harness.button_down(captured);
    harness.move_to(next);
    disable.set(true);
    harness.frame();
    assert!(bridge.borrow().is_empty());

    harness.button_up(next);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(45, 5), Some([255, 0, 0, 255]));

    harness.move_to(next);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
}

#[test]
fn a_real_move_supersedes_an_older_deferred_release_probe() {
    let (disabled, disable) = reactive::signal_local(false);
    let (inside, set_inside) = reactive::signal_local(true);
    let (next, mut on_next) = hover_log("next");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || disabled.get())
                        .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {})),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .responds_at(move |_| inside.get())
                        .on_hover(move |hovered| {
                            on_next(hovered);
                            set_inside.set(!hovered);
                        }),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.app().release_press();

    let point = Point { x: 41.0, y: 1.0 };
    harness.move_to(point);
    assert_eq!(*next.borrow(), [("next", true)]);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*next.borrow(), [("next", true)]);

    harness.move_to(point);
    harness.frame();
    assert_eq!(*next.borrow(), [("next", true), ("next", false)]);
}

#[test]
fn a_direction_settlement_keeps_the_eligibility_stylesheet_follow_up() {
    use smudge_core::animation::Spring;
    use std::time::Duration;

    let (disabled, disable) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .overflow(Overflow::Clip)
            .corner_radius(20.0)
            .disabled_style(|p| p.corner_radius(0.0))
            .transition(Spring::SMOOTH)
            .on_hover(on_shell)
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "settled-disabled-hover-responders.css",
        "shell:disabled wrapper:hover { background: red; } shell:disabled bridge:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(bridge.borrow().is_empty());

    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    disable.set(true);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert!(bridge.borrow().is_empty());

    harness.advance(Duration::from_secs(3));
    harness.frame();
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(1, 1), Some([0, 128, 0, 255]));
}

#[test]
fn disabling_a_hover_target_truncates_its_chain_at_a_surviving_layout_pin() {
    let (disabled, disable) = reactive::signal_local(false);
    let (inside, allow) = reactive::signal_local(true);
    let (outer, on_outer) = hover_log("outer");
    let (bridge, on_bridge) = hover_log("bridge");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(24.0))
                        .overflow(Overflow::Clip)
                        .on_hover(on_outer)
                        .hover(|patch| patch.width(px(20.0)))
                        .child(
                            panel()
                                .width(px(60.0))
                                .height(px(24.0))
                                .responds_at(|_| false)
                                .on_hover(on_bridge)
                                .child(
                                    panel()
                                        .width(px(60.0))
                                        .height(px(24.0))
                                        .disabled(move || disabled.get())
                                        .responds_at(move |_| inside.get())
                                        .on_hover(on_leaf),
                                ),
                        ),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    disable.set(true);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);

    allow.set(false);
    disable.set(false);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn removing_a_raw_decoration_does_not_truncate_a_surviving_semantic_pin() {
    let (shown, show_child) = reactive::signal_local(true);
    let (outer, on_outer) = hover_log("outer");
    let (slot, on_slot) = hover_log("slot");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(24.0))
                        .overflow(Overflow::Clip)
                        .on_hover(on_outer)
                        .hover(|patch| patch.width(px(20.0)))
                        .child(
                            show(
                                move || shown.get(),
                                || panel().width(px(60.0)).height(px(24.0)),
                            )
                            .width(px(60.0))
                            .height(px(24.0))
                            .on_hover(on_slot),
                        ),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*slot.borrow(), [("slot", true)]);

    show_child.set(false);
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*slot.borrow(), [("slot", true)]);

    harness.move_to(Point { x: 50.0, y: 40.0 });
    harness.frame();
    assert_eq!(*slot.borrow(), [("slot", true), ("slot", false)]);
}

#[test]
fn a_new_move_supersedes_a_stylesheet_probe_from_an_older_release() {
    let (disabled, disable) = reactive::signal_local(false);
    let (inside, set_inside) = reactive::signal_local(true);
    let (next, mut on_next) = hover_log("next");
    let mut harness = Harness::new(150.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .style_name("shell")
                        .disabled(move || disabled.get())
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .style_name("tile")
                                .on_press(|| {}),
                        ),
                )
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .responds_at(move |_| inside.get())
                        .on_hover(move |hovered| {
                            on_next(hovered);
                            set_inside.set(!hovered);
                        }),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "old-release-stylesheet-retarget.css",
        "shell:hover tile { background: red; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness.button_down(Point { x: 1.0, y: 1.0 });
    disable.set(true);
    harness.frame();
    harness.button_up(Point { x: 45.0, y: 1.0 });

    let point = Point { x: 46.0, y: 1.0 };
    harness.move_to(point);
    assert_eq!(*next.borrow(), [("next", true)]);
    assert!(!harness.frame().layout_ran);
    assert_eq!(*next.borrow(), [("next", true)]);

    harness.move_to(point);
    harness.frame();
    assert_eq!(*next.borrow(), [("next", true), ("next", false)]);
}

#[test]
fn a_closing_background_clip_does_not_displace_the_accepted_foreground_hit() {
    check_background_eligibility_keeps_the_foreground_hit(false, false);
}

#[test]
fn a_settled_background_clip_does_not_displace_the_accepted_foreground_hit() {
    check_background_eligibility_keeps_the_foreground_hit(true, false);
}

#[test]
fn a_new_background_blocker_does_not_displace_the_accepted_foreground_hit() {
    check_background_eligibility_keeps_the_foreground_hit(false, true);
}

fn check_background_eligibility_keeps_the_foreground_hit(animated: bool, enables: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;

    let (disabled, toggle) = reactive::signal_local(enables);
    let (hovered, record) = reactive::signal_local(false);
    let (front, mut on_front) = hover_log("front");
    let (back, on_back) = hover_log("back");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let lower = panel()
            .width(px(40.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .on_hover(on_back);
        let lower = if enables {
            lower
        } else {
            lower
                .overflow(Overflow::Clip)
                .disabled_style(|patch| patch.corner_radius(20.0))
                .child(panel().width(px(40.0)).height(px(40.0)))
        };
        let lower = if animated {
            lower.transition(Spring::SMOOTH)
        } else {
            lower
        };
        panel().width(px(40.0)).height(px(40.0)).child(lower).child(
            panel()
                .absolute()
                .inset(smudge_core::style::Edges::all(px(0.0)))
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(true)
                .corner_radius(move || {
                    if hovered.get() {
                        20.0.into()
                    } else {
                        0.0.into()
                    }
                })
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(move |inside| {
                            on_front(inside);
                            record.set(inside);
                        }),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*front.borrow(), [("front", true)]);
    assert!(back.borrow().is_empty());
    toggle.set(!enables);
    assert!(!harness.frame().layout_ran);
    if animated {
        harness.advance(Duration::from_secs(3));
        harness.frame();
    }
    assert_eq!(*front.borrow(), [("front", true)]);
    assert!(back.borrow().is_empty());
}

#[test]
fn reenabling_an_ancestor_waits_for_a_following_scroll_views_final_geometry() {
    check_enabling_waits_for_end_follow_layout(false);
}

#[test]
fn reenabling_during_end_follow_does_not_pin_a_child_that_scrolls_away() {
    check_enabling_waits_for_end_follow_layout(true);
}

fn check_enabling_waits_for_end_follow_layout(pin: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let growth = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (second, on_second) = hover_log("second");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let first = panel()
            .width(px(40.0))
            .height(px(40.0))
            .shrink(0.0)
            .disabled(move || disabled.get())
            .on_hover(on_parent)
            .child(panel().width(px(20.0)).height(px(20.0)).on_hover(on_child));
        let first = if pin {
            first.hover(|p| p.width(px(30.0)))
        } else {
            first
        };
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .follow(RwSignal::new(true))
            .child(first)
            .child(
                panel()
                    .width(px(40.0))
                    .height(move || px(if growth.get() { 0.0 } else { 40.0 }))
                    .shrink(0.0)
                    .on_hover(on_second),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(second.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn a_surviving_layout_pin_cannot_keep_a_leaf_that_no_longer_responds() {
    check_a_layout_pin_truncates_a_lost_responder(false, PinnedHoverBridge::Rejecting, false);
}

#[test]
fn a_surviving_layout_pin_cannot_keep_a_leaf_that_lost_its_css_response() {
    check_a_layout_pin_truncates_a_lost_responder(true, PinnedHoverBridge::Rejecting, false);
}

#[test]
fn a_css_only_leaf_loses_its_hover_response_outside_the_surviving_pin() {
    check_a_layout_pin_truncates_a_lost_responder(true, PinnedHoverBridge::Unrestricted, false);
}

#[test]
fn reenabling_a_bridge_does_not_rejoin_a_pinned_ineligible_css_leaf() {
    check_a_layout_pin_truncates_a_lost_responder(true, PinnedHoverBridge::Reenabled, false);
}

#[test]
fn a_layout_pin_cannot_promote_an_ancestor_that_no_longer_responds() {
    check_a_layout_pin_truncates_a_lost_responder(false, PinnedHoverBridge::Rejecting, true);
}

#[derive(Clone, Copy)]
enum PinnedHoverBridge {
    Rejecting,
    Unrestricted,
    Reenabled,
}

fn check_a_layout_pin_truncates_a_lost_responder(
    css: bool,
    mode: PinnedHoverBridge,
    loses_outer: bool,
) {
    let (disabled, toggle) = reactive::signal_local(css);
    let response_state = disabled.clone();
    let outer_state = disabled.clone();
    let bridge_disabled = disabled.clone();
    let (outer, on_outer) = hover_log("outer");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        let leaf = panel().width(px(60.0)).height(px(24.0)).style_name("leaf");
        let leaf = if css {
            leaf
        } else {
            leaf.responds_at(move |_| !response_state.get())
                .on_hover(|_| {})
        };
        let bridge = panel()
            .width(px(60.0))
            .height(px(24.0))
            .on_hover(on_bridge)
            .child(leaf);
        let bridge = match mode {
            PinnedHoverBridge::Rejecting => bridge.responds_at(|_| false),
            PinnedHoverBridge::Unrestricted => bridge,
            PinnedHoverBridge::Reenabled => bridge.disabled(move || bridge_disabled.get()),
        };
        scene(
            panel()
                .row()
                .style_name("shell")
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(24.0))
                        .overflow(Overflow::Clip)
                        .on_hover(on_outer)
                        .responds_at(move |_| !loses_outer || !outer_state.get())
                        .hover(|patch| patch.width(px(20.0)))
                        .child(bridge),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    if css {
        let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
            "pinned-css-response.css",
            "shell:disabled leaf:hover { background: green; }",
        );
        assert!(stylesheet.diagnostics().is_empty());
        harness.app().add_stylesheet(stylesheet);
    }
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert_eq!(*outer.borrow(), [("outer", true)]);
    let expects_bridge = !matches!(mode, PinnedHoverBridge::Reenabled);
    assert_eq!(
        bridge.borrow().as_slice(),
        if expects_bridge {
            &[("bridge", true)][..]
        } else {
            &[]
        }
    );

    toggle.set(!css);
    harness.frame();
    assert_eq!(
        outer.borrow().as_slice(),
        if loses_outer {
            &[("outer", true), ("outer", false)][..]
        } else {
            &[("outer", true)][..]
        }
    );
    assert_eq!(
        bridge.borrow().as_slice(),
        if expects_bridge {
            &[("bridge", true), ("bridge", false)][..]
        } else {
            &[]
        }
    );
}

#[test]
fn releasing_into_a_related_clip_keeps_a_spring_started_while_captured_outside() {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let radius = disabled.clone();
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .transition(Spring::SMOOTH)
                        .corner_radius(move || {
                            if radius.get() {
                                20.0.into()
                            } else {
                                0.0.into()
                            }
                        })
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .on_hover(on_leaf)
                                .on_press(|| {}),
                        ),
                ),
        )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    harness.move_to(Point { x: 75.0, y: 5.0 });
    disable.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.button_up(corner);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}
#[test]
fn following_scroll_cannot_pin_a_child_excluded_by_a_new_rounded_clip() {
    let (expanded, expand) = reactive::signal_local(false);
    let growth = expanded.clone();
    let (child, on_child) = hover_log("child");
    let (first, on_first) = hover_log("first");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .follow(RwSignal::new(true))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .shrink(0.0)
                    .on_hover(on_first),
            )
            .child(
                panel()
                    .width(px(40.0))
                    .height(move || px(if growth.get() { 40.0 } else { 0.0 }))
                    .shrink(0.0)
                    .overflow(Overflow::Clip)
                    .disabled(move || expanded.get())
                    .disabled_style(|patch| patch.corner_radius(20.0))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .on_hover(on_child)
                            .hover(|patch| patch.width(px(30.0))),
                    ),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*first.borrow(), [("first", true)]);
    assert!(child.borrow().is_empty());

    expand.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*first.borrow(), [("first", true), ("first", false)]);
    assert!(child.borrow().is_empty());
}

#[test]
fn reenabling_waits_until_indexed_focus_reveal_finishes() {
    check_enabling_waits_for_indexed_reveal(false);
}

#[test]
fn reenabling_cannot_pin_a_row_scrolled_away_by_indexed_focus() {
    check_enabling_waits_for_indexed_reveal(true);
}

fn check_enabling_waits_for_indexed_reveal(pin: bool) {
    use smudge_core::element::Element;
    use smudge_core::geometry::Rect;
    use smudge_core::input::Key;
    use smudge_core::paint::PaintOp;
    use smudge_core::widget::{PaintCx, Widget};

    struct RowStop;
    impl Widget for RowStop {
        fn focus_stops(&self) -> usize {
            1
        }

        fn stop_rect(&self, index: usize) -> Option<Rect> {
            (index == 0).then_some(Rect::new(0.0, 0.0, 40.0, 40.0))
        }

        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (second, on_second) = hover_log("second");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let first = panel()
            .width(px(40.0))
            .height(px(40.0))
            .shrink(0.0)
            .disabled(move || disabled.get())
            .on_hover(on_parent)
            .child(panel().width(px(20.0)).height(px(20.0)).on_hover(on_child));
        let first = if pin {
            first.hover(|p| p.width(px(30.0)))
        } else {
            first
        };
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(|_| {})
            .child(first)
            .child(
                Element::new(RowStop)
                    .width(px(40.0))
                    .height(px(40.0))
                    .shrink(0.0)
                    .on_hover(on_second),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(second.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true)]);

    enable.set(false);
    harness.press_key(Key::Tab);
    assert_eq!(
        harness.app().focused_stop().map(|(_, index)| index),
        Some(0)
    );
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn disabling_a_followed_ancestor_preserves_the_leaf_visible_after_scroll() {
    check_disabling_waits_for_end_follow(false);
}

#[test]
fn disabling_during_end_follow_does_not_pin_the_intermediate_spacer() {
    check_disabling_waits_for_end_follow(true);
}

fn check_disabling_waits_for_end_follow(pin: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (spacer, on_spacer) = hover_log("spacer");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let spacer = panel()
            .width(px(40.0))
            .height(px(0.0))
            .grow(1.0)
            .on_hover(on_spacer);
        let spacer = if pin {
            spacer.hover(|p| p.width(px(30.0)))
        } else {
            spacer
        };
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .follow(RwSignal::new(true))
            .child(
                panel()
                    .column()
                    .width(px(40.0))
                    .height(px(40.0))
                    .shrink(0.0)
                    .on_hover(on_parent)
                    .disabled(move || disabled.get())
                    .disabled_style(|p| p.height(px(80.0)))
                    .child(spacer)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .shrink(0.0)
                            .on_hover(on_leaf),
                    ),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert!(spacer.borrow().is_empty());

    disable.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert!(spacer.borrow().is_empty());
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn expanding_a_disabled_ancestor_projects_a_previously_empty_descendant_clip() {
    check_enabled_ancestor_opens_box_before_child_clip_resolves(false);
}

#[test]
fn expanding_a_disabled_ancestor_watches_a_previously_empty_descendant_clip() {
    check_enabled_ancestor_opens_box_before_child_clip_resolves(true);
}

fn check_enabled_ancestor_opens_box_before_child_clip_resolves(spring: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, set_disabled) = reactive::signal_local(false);
    let (radius, round_corner) = reactive::signal_local(0.0);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let clip = panel()
            .absolute()
            .inset(Edges::all(px(0.0)))
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(move || radius.get().into())
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf));
        let clip = if spring {
            clip.transition(Spring::SMOOTH)
        } else {
            clip
        };
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(clip),
        )
    });
    harness.frame();
    set_disabled.set(true);
    assert!(harness.frame().layout_ran);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());

    round_corner.set(20.0);
    set_disabled.set(false);
    assert!(harness.frame().layout_ran);
    if spring {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
        assert_eq!(*parent.borrow(), [("parent", true)]);
        harness.advance(Duration::from_secs(3));
        harness.frame();
        assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
        assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    } else {
        assert!(leaf.borrow().is_empty());
        assert!(parent.borrow().is_empty());
    }
}

#[test]
fn disabling_a_parent_during_a_keyed_restack_retargets_the_now_front_leaf() {
    use smudge_core::element::for_each;
    use smudge_core::style::Edges;
    let (rows, reorder) = reactive::signal_local(vec!["a", "b"]);
    let (disabled, disable) = reactive::signal_local(false);
    let leaf = HoverLog::default();
    let parent = HoverLog::default();
    let (records, parent_records) = (leaf.clone(), parent.clone());
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().child(
            for_each(
                move || rows.get(),
                |row| *row,
                move |row| {
                    let records = records.clone();
                    let parent_records = parent_records.clone();
                    let item = panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .on_hover(move |inside| records.borrow_mut().push((row, inside))),
                        );
                    if row == "b" {
                        let disabled = disabled.clone();
                        item.disabled(move || disabled.get())
                            .on_hover(move |inside| parent_records.borrow_mut().push((row, inside)))
                    } else {
                        item
                    }
                },
            )
            .width(px(40.0))
            .height(px(40.0)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(*parent.borrow(), [("b", true)]);
    assert_eq!(*leaf.borrow(), [("b", true)]);

    reorder.set(vec!["b", "a"]);
    reactive::flush();
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("b", true), ("b", false)]);
    assert_eq!(*leaf.borrow(), [("b", true), ("b", false), ("a", true)]);
    disable.set(false);
    harness.frame();
    assert_eq!(*parent.borrow(), [("b", true), ("b", false)]);
    assert_eq!(*leaf.borrow(), [("b", true), ("b", false), ("a", true)]);
}

#[test]
fn queued_scroll_before_disable_does_not_retarget_early() {
    check_queued_scroll_and_disable(true, false);
}

#[test]
fn queued_scroll_before_disable_cannot_pin_the_wrong_row() {
    check_queued_scroll_and_disable(true, true);
}

#[test]
fn queued_scroll_after_disable_preserves_the_visible_leaf() {
    check_queued_scroll_and_disable(false, false);
}

#[test]
fn queued_scroll_after_disable_cannot_pin_the_wrong_row() {
    check_queued_scroll_and_disable(false, true);
}

fn check_queued_scroll_and_disable(scroll_first: bool, pin: bool) {
    let (offset, scroll) = reactive::signal_local(Point::default());
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let (other, on_other) = hover_log("other");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let other = panel()
            .width(px(40.0))
            .height(px(40.0))
            .shrink(0.0)
            .on_hover(on_other);
        let other = if pin {
            other.hover(|p| p.width(px(30.0)))
        } else {
            other
        };
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .scroll_offset(move || offset.get())
            .child(
                panel()
                    .column()
                    .width(px(40.0))
                    .height(px(40.0))
                    .shrink(0.0)
                    .on_hover(on_parent)
                    .disabled(move || disabled.get())
                    .disabled_style(|p| p.height(px(80.0)))
                    .child(panel().width(px(40.0)).height(px(0.0)).grow(1.0))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .shrink(0.0)
                            .on_hover(on_leaf),
                    ),
            )
            .child(other)
    });
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert!(other.borrow().is_empty());

    let offset = Point { x: 0.0, y: 40.0 };
    if scroll_first {
        scroll.set(offset);
        reactive::flush();
        disable.set(true);
    } else {
        disable.set(true);
        reactive::flush();
        scroll.set(offset);
    }
    assert!(harness.frame().layout_ran);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert!(other.borrow().is_empty());
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn reopening_a_clip_uses_radius_changed_while_culled_last_frame() {
    check_queued_clip_radius_while_culled(false, false);
}

#[test]
fn reopening_a_clip_tracks_spring_changed_while_culled_last_frame() {
    check_queued_clip_radius_while_culled(true, false);
}

#[test]
fn reopening_a_never_painted_rounded_clip_does_not_enter_its_corner() {
    check_queued_clip_radius_while_culled(false, true);
}

fn check_queued_clip_radius_while_culled(spring: bool, first_paint: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, set_disabled) = reactive::signal_local(first_paint);
    let (radius, round_corner) = reactive::signal_local(0.0);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let clip = panel()
            .absolute()
            .inset(Edges::all(px(0.0)))
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf));
        let clip = if first_paint {
            clip.corner_radius(20.0)
        } else {
            clip.corner_radius(move || radius.get().into())
        };
        let clip = if spring {
            clip.transition(Spring::SMOOTH)
        } else {
            clip
        };
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(clip),
        )
    });
    harness.frame();
    if !first_paint {
        set_disabled.set(true);
        assert!(harness.frame().layout_ran);
    }
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());

    if !first_paint {
        round_corner.set(20.0);
        harness.frame();
        assert!(leaf.borrow().is_empty());
    }
    set_disabled.set(false);
    assert!(harness.frame().layout_ran);
    if spring {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
        assert_eq!(*parent.borrow(), [("parent", true)]);
        harness.advance(Duration::from_secs(3));
        harness.frame();
        assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
        assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    } else {
        assert!(leaf.borrow().is_empty());
        assert!(parent.borrow().is_empty());
    }
}

#[test]
fn reordering_only_lower_rows_does_not_cancel_foreground_hover_feedback() {
    check_noncovering_restack_preserves_foreground_hover(false);
}

#[test]
fn moving_an_off_pointer_row_above_does_not_cancel_foreground_hover_feedback() {
    check_noncovering_restack_preserves_foreground_hover(true);
}

fn check_noncovering_restack_preserves_foreground_hover(crosses_outside: bool) {
    use smudge_core::element::for_each;
    use smudge_core::style::Edges;
    let (rows, reorder) = reactive::signal_local(vec!["a", "b", "c"]);
    let (disabled, disable) = reactive::signal_local(false);
    let leaf = HoverLog::default();
    let parent = HoverLog::default();
    let (records, parent_records) = (leaf.clone(), parent.clone());
    let mut harness =
        Harness::new(40.0, 40.0, 1.0, move || {
            panel().child(
                for_each(
                    move || rows.get(),
                    |row| *row,
                    move |row| {
                        let records = records.clone();
                        let item =
                            panel()
                                .absolute()
                                .inset(if row == "b" && crosses_outside {
                                    Edges {
                                        left: px(25.0),
                                        ..Edges::all(px(0.0))
                                    }
                                } else {
                                    Edges::all(px(0.0))
                                })
                                .width(px(if row == "b" && crosses_outside {
                                    10.0
                                } else {
                                    40.0
                                }))
                                .height(px(40.0))
                                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(
                                    move |inside| records.borrow_mut().push((row, inside)),
                                ));
                        if row == "c" {
                            item.overflow(Overflow::Clip)
                                .hover(|p| p.corner_radius(20.0))
                        } else {
                            item
                        }
                    },
                )
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(move |inside| parent_records.borrow_mut().push(("root", inside))),
            )
        });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("c", true)]);
    assert_eq!(*parent.borrow(), [("root", true)]);

    reorder.set(if crosses_outside {
        vec!["a", "c", "b"]
    } else {
        vec!["b", "a", "c"]
    });
    reactive::flush();
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("root", true), ("root", false)]);
    assert_eq!(*leaf.borrow(), [("c", true)]);
}

#[test]
fn button_up_rechecks_a_disabled_radius_unmasked_after_the_press() {
    check_release_unmasks_disabled_clip(false, false);
}

#[test]
fn cancelling_capture_rechecks_a_disabled_radius_unmasked_after_the_press() {
    check_release_unmasks_disabled_clip(true, false);
}

#[test]
fn a_new_move_projects_the_clip_of_a_disabled_captured_branch() {
    check_release_unmasks_disabled_clip(false, true);
}

fn check_release_unmasks_disabled_clip(cancel: bool, move_after: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let corners = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .overflow(Overflow::Clip)
            .disabled(move || disabled.get())
            .corner_radius(move || {
                if corners.get() {
                    20.0.into()
                } else {
                    0.0.into()
                }
            })
            .pressed(|p| p.corner_radius(0.0))
            .on_hover(on_parent)
            .on_press(on_press)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf))
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    if cancel {
        harness.app().release_press();
    } else {
        harness.button_up(corner);
    }
    if move_after {
        harness.move_to(corner);
    }
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(pressed.get(), 0);
}

#[test]
fn button_up_never_enters_a_css_bridge_relying_on_the_ended_press() {
    let (disabled, enable) = reactive::signal_local(true);
    let (bridge, on_bridge) = hover_log("bridge");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().style_name("shell").on_press(on_press).child(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .responds_at(|_| false)
                .on_hover(on_bridge)
                .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "pressed-hover-response.css",
        "shell:active tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.button_down(inside);
    harness.frame();
    enable.set(false);
    harness.frame();
    assert!(bridge.borrow().is_empty());

    harness.button_up(inside);
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert_eq!(pressed.get(), 1);
}

#[test]
fn a_color_only_pressed_stylesheet_keeps_release_hover_synchronous() {
    let (second, on_second) = hover_log("second");
    let heard_by_release = second.clone();
    let mut harness = Harness::new(80.0, 40.0, 1.0, move || {
        panel()
            .row()
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("first")
                    .on_press(|| {})
                    .on_hover(|_| {})
                    .on_pointer_up(move |_| {
                        assert_eq!(*heard_by_release.borrow(), [("second", true)]);
                    }),
            )
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_second))
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "hold-color.css",
        "first:hover { background: red; } first:active { background: blue; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    harness.frame();
    let next = Point { x: 45.0, y: 5.0 };
    harness.move_to(next);
    assert!(second.borrow().is_empty());
    harness.button_up(next);
    assert_eq!(*second.borrow(), [("second", true)]);
}

#[test]
fn ending_a_pressed_stylesheet_layout_never_enters_the_collapsing_leaf() {
    let (leaf, on_leaf) = hover_log("leaf");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().style_name("shell").on_press(on_press).child(
            panel()
                .height(px(40.0))
                .style_name("tile")
                .on_hover(on_leaf),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "hold-width.css",
        "tile { width: 0px; } shell:active tile { width: 40px; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    let point = Point { x: 1.0, y: 1.0 };
    harness.button_down(point);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    harness.button_up(point);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    assert_eq!(pressed.get(), 1);
}

#[test]
fn css_release_projects_a_related_corner_before_hover_callbacks() {
    check_related_press_clip_ends(true, false, false, false, false);
}

#[test]
fn css_release_cannot_pin_a_leaf_behind_its_related_corner() {
    check_related_press_clip_ends(true, true, false, false, false);
}

#[test]
fn inline_release_projects_a_related_corner_before_hover_callbacks() {
    check_related_press_clip_ends(false, false, false, false, false);
}

#[test]
fn inline_cancellation_projects_a_related_corner_before_hover_callbacks() {
    check_related_press_clip_ends(false, false, true, false, false);
}

#[test]
fn a_new_move_keeps_a_clip_already_projected_by_release() {
    check_related_press_clip_ends(false, false, false, true, false);
}

#[test]
fn a_new_move_projects_the_clip_of_a_cancelled_capture() {
    check_related_press_clip_ends(false, true, true, true, false);
}

#[test]
fn a_move_after_membership_dirty_up_uses_the_pending_release_clip() {
    check_related_press_clip_ends(false, true, false, true, true);
}

fn check_related_press_clip_ends(
    css: bool,
    pin: bool,
    cancel: bool,
    move_after: bool,
    active_ancestor: bool,
) {
    let (disabled, enable) = reactive::signal_local(true);
    let ancestor_disabled = disabled.clone();
    let (bridge, on_bridge) = hover_log("bridge");
    let (leaf, on_leaf) = hover_log("leaf");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        let leaf = panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf);
        let leaf = if pin {
            leaf.hover(|p| p.width(px(30.0)))
        } else {
            leaf
        };
        let bridge = panel()
            .style_name("bridge")
            .width(px(40.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .responds_at(|_| false)
            .on_hover(on_bridge)
            .child(leaf);
        let shell = panel().style_name("shell").on_press(on_press);
        let shell = if css {
            shell.child(bridge.overflow(Overflow::Clip))
        } else {
            shell
                .overflow(Overflow::Clip)
                .corner_radius(20.0)
                .pressed(|p| p.corner_radius(0.0))
                .child(bridge)
        };
        if active_ancestor {
            panel()
                .disabled(move || ancestor_disabled.get())
                .on_hover(|_| {})
                .child(shell)
        } else {
            shell
        }
    });
    if css {
        let style = smudge_core::stylesheet::Stylesheet::parse(
            "pressed-related-clip.css",
            "bridge { border-radius: 20px; } shell:active bridge { border-radius: 0px; }",
        );
        assert!(style.diagnostics().is_empty());
        harness.app().add_stylesheet(style);
    }
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    enable.set(false);
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());

    if cancel {
        harness.app().release_press();
    } else {
        harness.button_up(corner);
    }
    if move_after {
        harness.move_to(corner);
    }
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    assert_eq!(pressed.get(), u32::from(!cancel));
}

#[test]
fn a_directly_hidden_clip_remembers_its_never_painted_rounded_shape() {
    let (closed, open) = reactive::signal_local(true);
    let disable = closed.clone();
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .corner_radius(20.0)
                .hidden(move || closed.get())
                .disabled(move || disable.get())
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    open.set(false);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    assert!(parent.borrow().is_empty());
}

#[test]
fn enabling_a_culled_nonclipping_bridge_projects_its_descendant_clip() {
    use smudge_core::style::Edges;
    let (closed, open) = reactive::signal_local(true);
    let sizing = closed.clone();
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(move || px(if sizing.get() { 0.0 } else { 40.0 }))
                .overflow(Overflow::Clip)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || closed.get())
                        .responds_at(|p| p.x > 10.0)
                        .on_hover(on_parent)
                        .child(
                            panel()
                                .absolute()
                                .inset(Edges::all(px(0.0)))
                                .width(px(40.0))
                                .height(px(40.0))
                                .overflow(Overflow::Clip)
                                .corner_radius(20.0)
                                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                        ),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    open.set(false);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    assert!(parent.borrow().is_empty());
}

#[test]
fn a_culled_clip_keeps_an_unsampled_overflow_change() {
    use smudge_core::style::Edges;
    let (closed, open) = reactive::signal_local(true);
    let (clipped, clip) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || closed.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .clip(move || clipped.get())
                        .corner_radius(20.0)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    clip.set(true);
    harness.frame();
    open.set(false);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    assert!(parent.borrow().is_empty());
}

#[test]
fn release_keeps_the_clip_of_a_branch_enabled_before_the_pointer_arrived() {
    check_held_pointer_keeps_the_future_release_clip(false);
}

#[test]
fn release_keeps_the_clip_of_a_branch_enabled_after_the_pointer_arrived() {
    check_held_pointer_keeps_the_future_release_clip(true);
}

fn check_held_pointer_keeps_the_future_release_clip(move_first: bool) {
    use smudge_core::animation::Spring;
    use std::time::Duration;
    let (closed, open) = reactive::signal_local(true);
    let rounded = closed.clone();
    let (bridge, on_bridge) = hover_log("bridge");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 40.0, 1.0, move || {
        panel()
            .row()
            .child(panel().width(px(40.0)).height(px(40.0)).on_press(|| {}))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .disabled(move || closed.get())
                            .responds_at(|_| false)
                            .on_hover(on_bridge)
                            .child(
                                panel()
                                    .width(px(40.0))
                                    .height(px(40.0))
                                    .overflow(Overflow::Clip)
                                    .corner_radius(move || {
                                        if rounded.get() {
                                            20.0.into()
                                        } else {
                                            0.0.into()
                                        }
                                    })
                                    .transition(Spring::SMOOTH)
                                    .child(
                                        panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf),
                                    ),
                            ),
                    ),
            )
    });
    let right = Point { x: 41.0, y: 1.0 };
    harness.frame();
    harness.button_down(Point { x: 5.0, y: 5.0 });
    if move_first {
        harness.move_to(right);
    }
    open.set(false);
    harness.frame();
    if !move_first {
        harness.move_to(right);
    }
    harness.button_up(right);
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
}

#[test]
fn ending_an_inline_pressed_layout_does_not_enter_the_old_descendant() {
    check_inline_release_reconciles_final_padding(false, false, false);
}

#[test]
fn ending_an_inline_pressed_layout_cannot_pin_the_old_descendant() {
    check_inline_release_reconciles_final_padding(true, false, false);
}

#[test]
fn a_new_move_waits_for_final_inline_release_padding() {
    check_inline_release_reconciles_final_padding(true, true, false);
}

#[test]
fn a_secondary_down_does_not_pin_hover_in_old_release_padding() {
    check_inline_release_reconciles_final_padding(true, false, true);
}

fn check_inline_release_reconciles_final_padding(
    pin: bool,
    move_after: bool,
    secondary_after: bool,
) {
    let (disabled, enable) = reactive::signal_local(true);
    let (bridge, on_bridge) = hover_log("bridge");
    let (leaf, on_leaf) = hover_log("leaf");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        let leaf = panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf);
        let leaf = if pin {
            leaf.hover(|p| p.width(px(30.0)))
        } else {
            leaf
        };
        panel()
            .padding(px(10.0))
            .pressed(|p| p.padding(px(0.0)))
            .on_press(on_press)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .disabled(move || disabled.get())
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(leaf),
            )
    });
    let corner = Point { x: 1.0, y: 1.0 };
    harness.frame();
    harness.button_down(corner);
    assert!(harness.frame().layout_ran);
    enable.set(false);
    harness.frame();
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    harness.button_up(corner);
    if move_after {
        harness.move_to(corner);
    }
    if secondary_after {
        harness.event(InputEvent::pointer_down(corner, PointerButton::Secondary));
    }
    assert!(harness.frame().layout_ran);
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    assert_eq!(pressed.get(), 1);
}

#[test]
fn a_disabled_change_outside_old_clip_bounds_projects_a_fixed_corner() {
    check_disabled_change_beyond_the_old_clip(false);
}

#[test]
fn a_disabled_change_outside_old_clip_bounds_watches_a_corner_spring() {
    check_disabled_change_beyond_the_old_clip(true);
}

fn check_disabled_change_beyond_the_old_clip(spring: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (closed, open) = reactive::signal_local(true);
    let sizing = closed.clone();
    let radius = closed.clone();
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let clip = panel()
            .absolute()
            .inset(Edges::all(px(0.0)))
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .corner_radius(move || {
                if radius.get() {
                    0.0.into()
                } else {
                    20.0.into()
                }
            })
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf));
        let clip = if spring {
            clip.transition(Spring::SMOOTH)
        } else {
            clip
        };
        scene(
            panel()
                .width(px(40.0))
                .height(move || px(if sizing.get() { 10.0 } else { 40.0 }))
                .overflow(Overflow::Clip)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || closed.get())
                        .responds_at(|p| p.x > 10.0)
                        .on_hover(on_parent)
                        .child(clip),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 39.0 });
    harness.frame();
    assert!(parent.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    open.set(false);
    assert!(harness.frame().layout_ran);
    if spring {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
        harness.advance(Duration::from_secs(3));
        harness.frame();
        assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    } else {
        assert!(leaf.borrow().is_empty());
        assert!(parent.borrow().is_empty());
    }
}

#[test]
fn inline_release_does_not_project_the_new_radius_into_the_old_width() {
    use smudge_core::style::Edges;
    let (disabled, enable) = reactive::signal_local(true);
    let (bridge, on_bridge) = hover_log("bridge");
    let (leaf, on_leaf) = hover_log("leaf");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .height(px(40.0))
                .width(px(20.0))
                .overflow(Overflow::Clip)
                .corner_radius(5.0)
                .pressed(|p| p.width(px(40.0)).corner_radius(20.0))
                .on_press(on_press)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || disabled.get())
                        .responds_at(|_| false)
                        .on_hover(on_bridge)
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .on_hover(on_leaf)
                                .hover(|p| p.width(px(30.0))),
                        ),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 1.0, y: 1.0 });
    assert!(harness.frame().layout_ran);
    enable.set(false);
    harness.frame();
    let corner = Point { x: 38.0, y: 2.0 };
    harness.move_to(corner);
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    harness.button_up(corner);
    assert!(harness.frame().layout_ran);
    assert!(bridge.borrow().is_empty());
    assert!(leaf.borrow().is_empty());
    assert_eq!(pressed.get(), 1);
}

#[test]
fn reopening_a_culled_clip_keeps_its_previously_started_external_spring() {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, set_disabled) = reactive::signal_local(false);
    let (radius, round_corner) = reactive::signal_local(0.0);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .corner_radius(move || radius.get().into())
                        .transition(Spring::SMOOTH)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    round_corner.set(20.0);
    harness.frame();
    set_disabled.set(true);
    assert!(harness.frame().layout_ran);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert!(leaf.borrow().is_empty());

    harness.advance(Duration::from_secs(3));
    set_disabled.set(false);
    assert!(harness.frame().layout_ran);
    assert!(leaf.borrow().is_empty());
    assert!(parent.borrow().is_empty());
}

#[test]
fn reopening_a_culled_clip_does_not_reuse_a_past_inline_hover_shape() {
    check_reopening_does_not_reuse_old_hover_shape(false);
}

#[test]
fn reopening_a_culled_clip_does_not_reuse_a_past_bound_hover_shape() {
    check_reopening_does_not_reuse_old_hover_shape(true);
}

fn check_reopening_does_not_reuse_old_hover_shape(bound: bool) {
    use smudge_core::style::Edges;
    let (disabled, toggle) = reactive::signal_local(false);
    let (hovering, record_hover) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, mut on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let clip = panel()
            .absolute()
            .inset(Edges::all(px(0.0)))
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .responds_at(|_| false)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_hover(move |inside| {
                        on_leaf(inside);
                        if bound {
                            record_hover.set(inside);
                        }
                    }),
            );
        let clip = if bound {
            clip.corner_radius(move || {
                if hovering.get() {
                    0.0.into()
                } else {
                    20.0.into()
                }
            })
        } else {
            clip.corner_radius(20.0).hover(|p| p.corner_radius(0.0))
        };
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(clip),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);

    toggle.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    toggle.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn enabling_an_ancestor_does_not_cycle_a_still_matching_css_hover_chain() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Frame, false, false);
}

#[test]
fn releasing_does_not_cycle_a_still_matching_css_hover_chain() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Release, false, false);
}

#[test]
fn a_move_before_the_release_frame_does_not_cycle_a_stable_css_hover_chain() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Move, false, false);
}

#[test]
fn a_replacement_press_does_not_cycle_a_stable_css_hover_chain() {
    check_css_hover_chain_survives_ancestor_enable(
        CssEnableDelivery::ReplacementPress,
        false,
        false,
    );
}

enum CssEnableDelivery {
    Frame,
    Release,
    Move,
    ReplacementPress,
}

#[test]
fn a_release_between_css_tiles_keeps_their_shared_bridge_hovered() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Release, true, false);
}

#[test]
fn a_replacement_press_between_css_tiles_keeps_their_shared_bridge_hovered() {
    check_css_hover_chain_survives_ancestor_enable(
        CssEnableDelivery::ReplacementPress,
        true,
        false,
    );
}

#[test]
fn enabling_a_rejecting_ancestor_preserves_its_matching_css_child() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Frame, false, true);
}

#[test]
fn releasing_into_a_reenabled_rejecting_ancestor_preserves_its_matching_css_child() {
    check_css_hover_chain_survives_ancestor_enable(CssEnableDelivery::Release, false, true);
}

fn check_css_hover_chain_survives_ancestor_enable(
    delivery: CssEnableDelivery,
    sibling: bool,
    rejecting_shell: bool,
) {
    let held = !matches!(delivery, CssEnableDelivery::Frame);
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().on_press(on_press).child(
            panel()
                .style_name("shell")
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(on_shell)
                .responds_at(move |_| !rejecting_shell)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .responds_at(|_| false)
                        .on_hover(on_bridge)
                        .row()
                        .child(
                            panel()
                                .width(px(if sibling { 20.0 } else { 40.0 }))
                                .height(px(40.0))
                                .style_name("tile"),
                        )
                        .child(
                            panel()
                                .width(px(if sibling { 20.0 } else { 0.0 }))
                                .height(px(40.0))
                                .style_name("tile"),
                        ),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stable-css-hover.css",
        "shell:disabled tile:hover { background: green; } shell:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.move_to(inside);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert!(shell.borrow().is_empty());
    if held {
        harness.button_down(inside);
        harness.frame();
    }

    enable.set(false);
    harness.frame();
    if held {
        assert!(shell.borrow().is_empty());
        assert_eq!(*bridge.borrow(), [("bridge", true)]);
        let end = if sibling {
            Point { x: 25.0, y: 5.0 }
        } else {
            inside
        };
        match delivery {
            CssEnableDelivery::ReplacementPress => harness.button_down(end),
            _ => {
                harness.button_up(end);
                if matches!(delivery, CssEnableDelivery::Move) {
                    harness.move_to(inside);
                }
            }
        }
        harness.frame();
    }
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(
        pressed.get(),
        u32::from(matches!(
            delivery,
            CssEnableDelivery::Release | CssEnableDelivery::Move
        ))
    );
}

#[test]
fn an_unclipped_external_spring_survives_culling_until_clipping_starts() {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (radius, round_corner) = reactive::signal_local(0.0);
    let (clipped, clip) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.height(px(0.0)))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .clip(move || clipped.get())
                        .corner_radius(move || radius.get().into())
                        .transition(Spring::SMOOTH)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    round_corner.set(20.0);
    harness.frame();
    disable.set(true);
    assert!(harness.frame().layout_ran);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert!(leaf.borrow().is_empty());
    clip.set(true);
    disable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);

    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn disabling_an_ancestor_projects_external_motion_when_reduced_motion_closes_the_clip() {
    check_external_clip_motion_snaps_with_policy(false, true, false);
}

#[test]
fn enabling_an_ancestor_projects_external_motion_when_reduced_motion_opens_the_clip() {
    check_external_clip_motion_snaps_with_policy(true, true, false);
}

#[test]
fn disabling_an_ancestor_projects_external_motion_when_its_spring_is_removed() {
    check_external_clip_motion_snaps_with_policy(false, false, false);
}

#[test]
fn a_disabled_change_remembers_an_already_painted_reduced_motion_close() {
    check_external_clip_motion_snaps_with_policy(false, true, true);
}

#[test]
fn an_enabled_change_remembers_an_already_painted_reduced_motion_open() {
    check_external_clip_motion_snaps_with_policy(true, true, true);
}

fn check_external_clip_motion_snaps_with_policy(
    opens: bool,
    reduced: bool,
    paint_snap_first: bool,
) {
    use smudge_core::animation::Spring;
    let (disabled, toggle) = reactive::signal_local(opens);
    let (radii, round) = reactive::signal_local(if opens { 20.0 } else { 0.0 });
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(40.0))
            .height(px(40.0))
            .overflow(Overflow::Clip)
            .transition(Spring::SMOOTH)
            .corner_radius(move || radii.get().into())
            .disabled(move || disabled.get())
            .responds_at(|_| false)
            .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf));
        if reduced {
            parent
        } else {
            parent.disabled_style(|p| p.transition(None))
        }
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    round.set(if opens { 0.0 } else { 20.0 });
    harness.frame();
    harness.move_to(Point { x: 2.0, y: 1.0 });
    if opens {
        assert!(leaf.borrow().is_empty());
    } else {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
    }

    if reduced {
        harness.app().set_reduced_motion(true);
        if paint_snap_first {
            harness.frame();
        }
    }
    toggle.set(!opens);
    harness.frame();
    if opens {
        assert_eq!(*leaf.borrow(), [("leaf", true)]);
    } else {
        assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    }
}

#[test]
fn opening_a_culled_clip_keeps_an_already_started_ordinary_leave_spring() {
    check_ordinary_leave_shape_is_current_on_new_exposure(false);
}

#[test]
fn partially_reopening_a_clip_uses_the_ordinary_leave_shape_after_reduced_motion() {
    check_ordinary_leave_shape_is_current_on_new_exposure(true);
}

fn check_ordinary_leave_shape_is_current_on_new_exposure(partial: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, toggle) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(move |p| p.height(px(if partial { 10.0 } else { 0.0 })))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .responds_at(|_| false)
                        .corner_radius(20.0)
                        .hover(|p| p.corner_radius(0.0))
                        .transition(Spring::SMOOTH)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    harness.advance(Duration::from_secs(3));
    harness.frame();
    harness.move_to(Point { x: 60.0, y: 50.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);

    toggle.set(true);
    assert!(harness.frame().layout_ran);
    harness.move_to(Point {
        x: 1.0,
        y: if partial { 39.0 } else { 1.0 },
    });
    if partial {
        harness.app().set_reduced_motion(true);
    } else {
        harness.advance(Duration::from_secs(3));
    }
    toggle.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn enabling_two_hover_gates_preserves_a_continuously_matching_css_leaf() {
    check_css_hover_gates(false, true);
}

#[test]
fn a_replacement_press_stages_multiple_hover_gates_before_publishing() {
    check_css_hover_gates(true, true);
}

#[test]
fn a_replacement_press_enters_a_newly_matching_css_hover_leaf() {
    check_css_hover_gates(true, false);
}

fn check_css_hover_gates(replacement: bool, starts_hovered: bool) {
    let (disabled, enable) = reactive::signal_local(true);
    let gate_disabled = disabled.clone();
    let (shell, on_shell) = hover_log("shell");
    let (gate, on_gate) = hover_log("gate");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().on_press(|| {}).child(
            panel()
                .style_name("shell")
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(on_shell)
                .child(
                    panel()
                        .style_name("gate")
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(move || gate_disabled.get())
                        .responds_at(|_| false)
                        .on_hover(on_gate)
                        .child(
                            panel()
                                .style_name("wrapper")
                                .width(px(40.0))
                                .height(px(40.0))
                                .child(
                                    panel()
                                        .width(px(40.0))
                                        .height(px(40.0))
                                        .responds_at(|_| false)
                                        .on_hover(on_bridge)
                                        .child(
                                            panel()
                                                .width(px(40.0))
                                                .height(px(40.0))
                                                .style_name("tile"),
                                        ),
                                ),
                        ),
                ),
        )
    });
    let css = if starts_hovered {
        "shell:disabled tile:hover { background: green; } shell:hover wrapper:hover { background: red; } gate:hover tile:hover { background: green; }"
    } else {
        "shell:hover tile:hover { background: green; }"
    };
    let css = smudge_core::stylesheet::Stylesheet::parse("css-hover-gates.css", css);
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.move_to(inside);
    harness.frame();
    let initial: &[(&str, bool)] = if starts_hovered {
        &[("bridge", true)]
    } else {
        &[]
    };
    assert_eq!(bridge.borrow().as_slice(), initial);
    if replacement {
        harness.button_down(inside);
        harness.frame();
    }
    enable.set(false);
    harness.frame();
    if replacement {
        assert_eq!(bridge.borrow().as_slice(), initial);
        harness.button_down(inside);
        harness.frame();
    }
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
}

#[test]
fn opening_an_ancestor_corner_does_not_reuse_a_hidden_descendants_old_hover_shape() {
    let (disabled, enable) = reactive::signal_local(true);
    let (parent, on_parent) = hover_log("parent");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.corner_radius(20.0))
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .responds_at(|_| false)
                        .corner_radius(20.0)
                        .hover(|p| p.corner_radius(0.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert!(parent.borrow().is_empty());

    enable.set(false);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert!(parent.borrow().is_empty());
}

#[test]
fn a_visible_tile_keeps_its_css_chain_across_an_ancestor_layout_change() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let height = Rc::new(Cell::new(0.0));
    let measured = height.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .disabled(move || disabled.get())
            .disabled_style(|p| p.max_height(px(32.0)))
            .on_layout(move |rect| measured.set(rect.height()))
            .on_hover(on_shell)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .responds_at(|_| false)
                    .hover(|p| p.width(px(35.0)))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .responds_at(|_| false)
                            .on_hover(on_bridge)
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stable-css-pinned-layout.css",
        "shell:disabled tile:hover { background: green; } shell:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 5.0, y: 5.0 });
    harness.frame();
    assert_eq!(height.get(), 32.0);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert!(shell.borrow().is_empty());

    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(height.get(), 40.0);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
}

#[test]
fn losing_only_a_raw_decoration_keeps_the_same_css_tile_after_layout() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 80.0, 1.0, move || {
        panel()
            .style_name("shell")
            .disabled(move || disabled.get())
            .disabled_style(|p| p.padding(px(8.0)))
            .on_hover(on_shell)
            .child(
                panel()
                    .width(px(45.0))
                    .height(px(40.0))
                    .responds_at(|_| false)
                    .hover(|p| p.width(px(40.0)))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .responds_at(|_| false)
                            .on_hover(on_bridge)
                            .child(
                                panel()
                                    .width(px(40.0))
                                    .height(px(40.0))
                                    .style_name("tile")
                                    .child(panel().width(px(20.0)).height(px(40.0))),
                            ),
                    ),
            )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "css-with-decorative-raw-hit.css",
        "shell:disabled tile:hover { background: green; } shell:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 24.0, y: 16.0 });
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert!(shell.borrow().is_empty());
    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
}

#[test]
fn removing_a_blocker_does_not_restore_an_inactive_branchs_old_hover_shape() {
    use smudge_core::style::Edges;
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (leaf, on_leaf) = hover_log("leaf");
    let (blocker, on_blocker) = hover_log("blocker");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .style_name("shell")
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .responds_at(|p| p.x > 10.0)
                .on_hover(on_shell)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .responds_at(|_| false)
                        .corner_radius(20.0)
                        .hover(|p| p.corner_radius(0.0))
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                )
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .height(px(8.0))
                        .style_name("blocker")
                        .on_hover(on_blocker),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "disabled-hover-occluder.css",
        "blocker { width: 0px; } shell:disabled blocker { width: 8px; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*blocker.borrow(), [("blocker", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert!(shell.borrow().is_empty());
    enable.set(false);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*blocker.borrow(), [("blocker", true), ("blocker", false)]);
    assert!(shell.borrow().is_empty());
}

#[test]
fn removing_a_new_capture_discards_its_pending_down_origin() {
    check_new_down_epoch(DeferredDownEpoch::Withdrawn);
}

#[test]
fn a_deferred_new_press_can_hover_before_its_own_width_contracts() {
    check_new_down_epoch(DeferredDownEpoch::OwnLayout);
}

#[test]
fn claiming_a_new_press_as_a_drag_keeps_its_pending_down_origin() {
    check_new_down_epoch(DeferredDownEpoch::Transferred);
}

#[derive(Clone, Copy)]
enum DeferredDownEpoch {
    Withdrawn,
    OwnLayout,
    Transferred,
}

fn check_new_down_epoch(epoch: DeferredDownEpoch) {
    let (disabled, disable) = reactive::signal_local(false);
    let (visible, show_next) = reactive::signal_local(true);
    let (old, old_hover) = hover_log("old child");
    let next = HoverLog::default();
    let next_records = next.clone();
    let mut harness = Harness::new(150.0, 90.0, 1.0, move || {
        let next = show(
            move || visible.get(),
            move || {
                let records = next_records.clone();
                let row = panel()
                    .width(px(60.0))
                    .height(px(30.0))
                    .on_press(|| {})
                    .on_hover(move |over| records.borrow_mut().push(("next", over)));
                if matches!(epoch, DeferredDownEpoch::OwnLayout) {
                    row.pressed(|p| p.width(px(20.0)))
                } else {
                    row
                }
            },
        );
        let column = panel()
            .column()
            .child(
                panel()
                    .row()
                    .width(px(60.0))
                    .height(px(30.0))
                    .hover(|p| p.width(px(20.0)))
                    .disabled(move || disabled.get())
                    .on_hover(|_| {})
                    .child(
                        panel()
                            .width(px(16.0))
                            .height(px(24.0))
                            .on_press(|| {})
                            .on_hover(old_hover),
                    ),
            )
            .child(next);
        scene(if matches!(epoch, DeferredDownEpoch::Transferred) {
            column.on_drag_claim(|| Handled::Yes)
        } else {
            column
        })
    });
    harness.frame();
    let first = Point { x: 5.0, y: 5.0 };
    harness.button_down(first);
    harness.frame();
    disable.set(true);
    harness.frame();
    assert_eq!(*old.borrow(), [("old child", true)]);
    assert!(next.borrow().is_empty());

    harness.button_up(first);
    let x = if matches!(epoch, DeferredDownEpoch::OwnLayout) {
        40.0
    } else {
        5.0
    };
    harness.button_down(Point { x, y: 45.0 });
    if !matches!(epoch, DeferredDownEpoch::OwnLayout) {
        harness.move_to(first);
    }
    if matches!(epoch, DeferredDownEpoch::Withdrawn) {
        show_next.set(false);
    }
    harness.frame();
    if matches!(epoch, DeferredDownEpoch::Withdrawn) {
        assert_eq!(*old.borrow(), [("old child", true)]);
        assert!(next.borrow().is_empty());
    } else {
        assert_eq!(*old.borrow(), [("old child", true), ("old child", false)]);
        assert_eq!(*next.borrow(), [("next", true)]);
    }
}

#[test]
fn restacking_a_blocker_does_not_revive_inactive_hover_feedback() {
    check_keyed_blocker_inactive_resting_clip(false);
}

#[test]
fn removing_a_keyed_blocker_does_not_revive_inactive_hover_feedback() {
    check_keyed_blocker_inactive_resting_clip(true);
}

fn check_keyed_blocker_inactive_resting_clip(remove: bool) {
    use smudge_core::element::for_each;
    use smudge_core::style::Edges;
    let (disabled, enable) = reactive::signal_local(true);
    let (rows, reorder) = reactive::signal_local(vec![0, 1]);
    let (shell, on_shell) = hover_log("shell");
    let leaf = HoverLog::default();
    let blocker = HoverLog::default();
    let leaf_record = leaf.clone();
    let blocker_record = blocker.clone();
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .responds_at(|p| p.x > 10.0)
                .disabled(move || disabled.get())
                .on_hover(on_shell)
                .child(
                    for_each(
                        move || rows.get(),
                        |key| *key,
                        move |key| {
                            let row = panel().absolute().inset(Edges::all(px(0.0)));
                            if key == 0 {
                                let log = leaf_record.clone();
                                row.width(px(40.0))
                                    .height(px(40.0))
                                    .overflow(Overflow::Clip)
                                    .responds_at(|_| false)
                                    .corner_radius(20.0)
                                    .hover(|p| p.corner_radius(0.0))
                                    .child(panel().width(px(40.0)).height(px(40.0)).on_hover(
                                        move |over| log.borrow_mut().push(("leaf", over)),
                                    ))
                            } else {
                                let log = blocker_record.clone();
                                row.width(px(8.0))
                                    .height(px(8.0))
                                    .on_hover(move |over| log.borrow_mut().push(("blocker", over)))
                            }
                        },
                    )
                    .width(px(40.0))
                    .height(px(40.0)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*blocker.borrow(), [("blocker", true)]);
    assert!(shell.borrow().is_empty());

    reorder.set(if remove { vec![0] } else { vec![1, 0] });
    enable.set(false);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    if remove {
        assert_eq!(*blocker.borrow(), [("blocker", true)]);
    } else {
        assert_eq!(*blocker.borrow(), [("blocker", true), ("blocker", false)]);
    }
    assert!(shell.borrow().is_empty());
}

#[test]
fn a_raw_hit_without_a_semantic_hover_does_not_keep_its_past_clip() {
    let (disabled, enable) = reactive::signal_local(true);
    let response = disabled.clone();
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        panel()
            .disabled(move || disabled.get())
            .disabled_style(|p| p.padding(px(1.0)))
            .responds_at(|_| false)
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .overflow(Overflow::Clip)
                    .responds_at(|_| false)
                    .corner_radius(20.0)
                    .hover(|p| p.corner_radius(0.0))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .responds_at(move |p| !response.get() || p.x > 10.0)
                            .on_hover(on_leaf),
                    ),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.move_to(Point { x: 2.0, y: 2.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}

#[test]
fn a_blocked_primary_down_does_not_displace_a_later_unheld_button() {
    let (disabled, disable) = reactive::signal_local(false);
    let (old, on_old) = hover_log("old");
    let (blocked, on_blocked) = hover_log("blocked");
    let (latest, on_latest) = hover_log("latest");
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .column()
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .hover(|p| p.width(px(20.0)))
                        .disabled(move || disabled.get())
                        .on_hover(|_| {})
                        .child(
                            panel()
                                .width(px(16.0))
                                .height(px(24.0))
                                .on_press(|| {})
                                .on_hover(on_old),
                        ),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(30.0))
                        .disabled(true)
                        .on_press(|| {})
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(24.0))
                                .on_hover(on_blocked),
                        ),
                )
                .child(panel().width(px(60.0)).height(px(30.0)).on_hover(on_latest)),
        )
    });
    harness.frame();
    let first = Point { x: 5.0, y: 5.0 };
    harness.button_down(first);
    harness.frame();
    disable.set(true);
    harness.frame();
    assert_eq!(*old.borrow(), [("old", true)]);
    harness.button_up(first);
    harness.button_down(Point { x: 5.0, y: 45.0 });
    harness.event(InputEvent::pointer_down(
        Point { x: 5.0, y: 75.0 },
        PointerButton::Secondary,
    ));
    harness.frame();
    assert_eq!(*old.borrow(), [("old", true), ("old", false)]);
    assert!(blocked.borrow().is_empty());
    assert_eq!(*latest.borrow(), [("latest", true)]);
}

#[test]
fn a_pending_down_keeps_its_ancestor_when_disabled_during_capture() {
    check_pending_down_uses_earlier_enabled_state(false);
}

#[test]
fn a_pending_down_does_not_enter_an_ancestor_enabled_during_capture() {
    check_pending_down_uses_earlier_enabled_state(true);
}

fn check_pending_down_uses_earlier_enabled_state(initially_disabled: bool) {
    let (disabled, toggle) = reactive::signal_local(initially_disabled);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (_, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .pressed(|p| p.width(px(16.0)))
                        .on_hover(on_child)
                        .on_press(on_press),
                ),
        )
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert!(harness.frame().layout_ran);
    harness.button_up(inside);
    harness.button_down(inside);
    toggle.set(!initially_disabled);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    let during: &[(&str, bool)] = if initially_disabled {
        &[]
    } else {
        &[("parent", true)]
    };
    assert_eq!(parent.borrow().as_slice(), during);

    harness.button_up(inside);
    harness.frame();
    let after: &[(&str, bool)] = if initially_disabled {
        &[("parent", true)]
    } else {
        &[("parent", true), ("parent", false)]
    };
    assert_eq!(parent.borrow().as_slice(), after);
    assert_eq!(*child.borrow(), [("child", true)]);
}

#[test]
fn an_active_fallback_ancestor_does_not_keep_the_descendants_past_clip() {
    let (disabled, enable) = reactive::signal_local(true);
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        panel().on_hover(|_| {}).child(
            panel()
                .width(px(60.0))
                .height(px(60.0))
                .disabled(move || disabled.get())
                .disabled_style(|p| p.padding(px(1.0)))
                .responds_at(|_| false)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .responds_at(|_| false)
                        .corner_radius(20.0)
                        .hover(|p| p.corner_radius(0.0))
                        .child(
                            panel()
                                .width(px(40.0))
                                .height(px(40.0))
                                .responds_at(|p| p.x > 1.5)
                                .on_hover(on_leaf),
                        ),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    harness.move_to(Point { x: 2.0, y: 2.0 });
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
}
#[test]
fn current_hover_feedback_does_not_open_a_higher_unhovered_clip() {
    use smudge_core::style::Edges;
    let (disabled, disable) = reactive::signal_local(false);
    let (over, set_over) = reactive::signal_local(false);
    let (lower, mut on_lower) = hover_log("lower");
    let (upper, on_upper) = hover_log("upper");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_hover(move |value| {
                            on_lower(value);
                            set_over.set(value);
                        }),
                )
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(40.0))
                        .height(px(40.0))
                        .disabled(true)
                        .responds_at(|_| false)
                        .overflow(Overflow::Clip)
                        .corner_radius(move || {
                            if over.get() {
                                0.0_f32.into()
                            } else {
                                20.0_f32.into()
                            }
                        })
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_upper)),
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 2.0, y: 2.0 });
    assert_eq!(*lower.borrow(), [("lower", true)]);
    assert!(upper.borrow().is_empty());
    disable.set(true);
    harness.frame();
    assert_eq!(*lower.borrow(), [("lower", true)]);
    assert!(upper.borrow().is_empty());
}

#[test]
fn a_deferred_captured_down_survives_disabled_padding_moving_the_child() {
    check_deferred_capture_keeps_the_accepted_hit(true);
}

#[test]
fn a_deferred_captured_down_survives_an_enabled_blocker_above_the_child() {
    check_deferred_capture_keeps_the_accepted_hit(false);
}

fn check_deferred_capture_keeps_the_accepted_hit(padding: bool) {
    use smudge_core::style::Edges;
    let (disabled, disable) = reactive::signal_local(false);
    let covered = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let (_, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let parent = panel()
            .width(px(60.0))
            .height(px(40.0))
            .disabled(move || disabled.get())
            .on_hover(on_parent)
            .child(
                panel()
                    .width(px(24.0))
                    .height(px(24.0))
                    .pressed(|p| p.width(px(16.0)))
                    .on_hover(on_child)
                    .on_press(on_press),
            );
        if padding {
            scene(parent.disabled_style(|p| p.padding(px(10.0))))
        } else {
            scene(
                parent.child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .width(px(24.0))
                        .height(px(24.0))
                        .disabled(move || !covered.get()),
                ),
            )
        }
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert!(harness.frame().layout_ran);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.button_up(inside);
    harness.button_down(inside);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);

    harness.button_up(inside);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn a_deferred_captured_down_survives_a_clip_rounded_while_held() {
    let (disabled, disable) = reactive::signal_local(false);
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .overflow(Overflow::Clip)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.corner_radius(20.0))
                .on_hover(on_parent)
                .child(
                    panel()
                        .width(px(24.0))
                        .height(px(24.0))
                        .pressed(|p| p.width(px(16.0)))
                        .on_press(|| {})
                        .on_hover(on_child),
                ),
        )
    });
    harness.frame();
    let point = Point { x: 5.0, y: 5.0 };
    harness.button_down(point);
    assert!(harness.frame().layout_ran);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.button_up(point);
    harness.button_down(point);
    disable.set(true);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true)]);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    harness.button_up(point);
    harness.frame();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn releasing_a_blocker_watches_the_newly_exposed_resting_clip_spring() {
    check_capture_exit_watches_newly_exposed_resting_clip(false);
}

#[test]
fn cancelling_a_blocker_capture_watches_the_newly_exposed_resting_clip_spring() {
    check_capture_exit_watches_newly_exposed_resting_clip(true);
}

fn check_capture_exit_watches_newly_exposed_resting_clip(cancel: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::style::Edges;
    use std::time::Duration;
    let (disabled, enable) = reactive::signal_local(true);
    let (leaf, on_leaf) = hover_log("leaf");
    let (blocker, on_blocker) = hover_log("blocker");
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        scene(
            panel()
                .style_name("shell")
                .width(px(40.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .responds_at(|p| p.x > 10.0)
                .on_hover(|_| {})
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .overflow(Overflow::Clip)
                        .responds_at(|_| false)
                        .corner_radius(0.0)
                        .hover(|p| p.corner_radius(20.0))
                        .transition(Spring::SMOOTH)
                        .child(panel().width(px(40.0)).height(px(40.0)).on_hover(on_leaf)),
                )
                .child(
                    panel()
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .height(px(8.0))
                        .style_name("blocker")
                        .on_press(|| {})
                        .on_hover(on_blocker),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "held-hover-occluder.css",
        "blocker { width: 0px; } shell:disabled blocker { width: 8px; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 20.0, y: 20.0 });
    harness.frame();
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    let corner = Point { x: 1.0, y: 1.0 };
    harness.button_down(corner);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*blocker.borrow(), [("blocker", true)]);
    enable.set(false);
    harness.frame();
    assert_eq!(*blocker.borrow(), [("blocker", true)]);
    if cancel {
        harness.app().release_press();
    } else {
        harness.button_up(corner);
    }
    harness.frame();
    assert_eq!(*blocker.borrow(), [("blocker", true), ("blocker", false)]);
    harness.advance(Duration::from_secs(3));
    harness.frame();
    assert_eq!(
        *leaf.borrow(),
        [("leaf", true), ("leaf", false), ("leaf", true)]
    );
}

#[test]
fn a_deferred_capture_does_not_admit_a_css_responder_enabled_after_down() {
    let (disabled, disable) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(40.0))
            .style_name("shell")
            .on_hover(on_shell)
            .on_press(|| {})
            .pressed(|p| p.padding(px(1.0)))
            .disabled(move || disabled.get())
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .style_name("bridge")
                    .responds_at(|_| false)
                    .on_hover(on_bridge)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .style_name("wrapper")
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "nested-disabled-hover-responders.css",
        "shell:disabled wrapper:hover { background: red; } shell:disabled bridge:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    let point = Point { x: 5.0, y: 5.0 };
    harness.move_to(point);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(bridge.borrow().is_empty());
    harness.button_down(point);
    assert!(harness.frame().layout_ran);
    harness.button_up(point);
    harness.button_down(point);
    disable.set(true);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert!(bridge.borrow().is_empty());
    harness.button_up(point);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(5, 5), Some([0, 128, 0, 255]));
}

#[test]
fn removing_the_deferred_hover_leaf_keeps_the_surviving_captured_ancestor() {
    let (disabled, disable) = reactive::signal_local(false);
    let shown_disabled = disabled.clone();
    let region = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let child = HoverLog::default();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(60.0))
                .height(px(40.0))
                .disabled(move || disabled.get())
                .responds_at(move |_| !region.get())
                .on_hover(on_parent)
                .on_press(|| {})
                .pressed(|p| p.width(px(50.0)))
                .child(show(
                    move || !shown_disabled.get(),
                    move || {
                        let child = child.clone();
                        panel()
                            .width(px(18.0))
                            .height(px(18.0))
                            .on_hover(move |over| child.borrow_mut().push(("child", over)))
                    },
                )),
        )
    });
    harness.frame();
    let inside = Point { x: 5.0, y: 5.0 };
    harness.button_down(inside);
    assert!(harness.frame().layout_ran);
    assert_eq!(*parent.borrow(), [("parent", true)]);
    harness.button_up(inside);
    harness.button_down(inside);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true)]);
    harness.button_up(inside);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
}

#[test]
fn a_deferred_second_press_accepts_the_css_hover_path_admitted_at_down() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let (pressed, on_press) = press_counter();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel()
            .on_press(on_press)
            .pressed(|p| p.padding(px(1.0)))
            .child(
                panel()
                    .style_name("shell")
                    .width(px(40.0))
                    .height(px(40.0))
                    .disabled(move || disabled.get())
                    .on_hover(on_shell)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .responds_at(|_| false)
                            .on_hover(on_bridge)
                            .row()
                            .child(panel().width(px(40.0)).height(px(40.0)).style_name("tile"))
                            .child(panel().width(px(0.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stable-css-hover.css",
        "shell:disabled tile:hover { background: green; } shell:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    let inside = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.move_to(inside);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert!(shell.borrow().is_empty());
    harness.button_down(inside);
    assert!(harness.frame().layout_ran);
    enable.set(false);
    harness.frame();
    assert!(shell.borrow().is_empty());
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    harness.button_up(inside);
    harness.button_down(inside);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(pressed.get(), 1);
    harness.button_up(inside);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
}

#[test]
fn a_deferred_popup_capture_does_not_use_the_old_hosts_hover_for_css() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .pressed(|p| p.padding(px(1.0)))
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let records = records.clone();
                                let gate_records = gate_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_press(|| {})
                                    .on_hover(move |over| {
                                        gate_records.borrow_mut().push(("gate", over))
                                    })
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                records.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "popup-host-state.css",
        "outer:disabled host:hover gate:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    let on_host = Point { x: 5.0, y: 5.0 };
    let in_popup = Point { x: 5.0, y: 40.0 };
    harness.frame();
    harness.button_down(on_host);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    disable.set(true);
    harness.frame();
    harness.button_up(on_host);
    harness.button_down(in_popup);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
    harness.button_up(in_popup);
    harness.frame();
    assert!(bridge.borrow().is_empty());
}

#[test]
fn replacing_capture_drops_a_css_path_behind_a_newly_disabled_hover_gate() {
    check_replace_capture_disabled_css_gate(false);
}

#[test]
fn replacing_capture_keeps_a_css_path_with_a_disabled_gate_fallback() {
    check_replace_capture_disabled_css_gate(true);
}

fn check_replace_capture_disabled_css_gate(fallback: bool) {
    let (disabled, disable) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 60.0, 1.0, move || {
        panel()
            .on_press(|| {})
            .width(px(60.0))
            .height(px(60.0))
            .child(
                panel()
                    .style_name("shell")
                    .width(px(40.0))
                    .height(px(40.0))
                    .disabled(move || disabled.get())
                    .on_hover(on_shell)
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .on_hover(on_bridge)
                            .responds_at(|_| false)
                            .child(panel().style_name("tile").width(px(40.0)).height(px(40.0))),
                    ),
            )
    });
    let css = if fallback {
        "shell:hover tile:hover { background: green; } shell:disabled tile:hover { background: green; }"
    } else {
        "shell:hover tile:hover { background: green; }"
    };
    let css = smudge_core::stylesheet::Stylesheet::parse("replacement-capture.css", css);
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    let pt = Point { x: 5.0, y: 5.0 };
    harness.frame();
    harness.move_to(pt);
    harness.frame();
    harness.button_down(pt);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    harness.button_down(pt);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    if fallback {
        assert_eq!(*bridge.borrow(), [("bridge", true)]);
    } else {
        assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
    }
    harness.button_up(pt);
    harness.frame();
    if fallback {
        assert_eq!(*bridge.borrow(), [("bridge", true)]);
    } else {
        assert_eq!(*bridge.borrow(), [("bridge", true), ("bridge", false)]);
    }
}

#[test]
fn a_deferred_popup_cannot_seed_hover_from_a_host_that_the_release_left() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .pressed(|p| p.padding(px(1.0)))
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let records = records.clone();
                                let gate_records = gate_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_press(|| {})
                                    .on_hover(move |over| {
                                        gate_records.borrow_mut().push(("gate", over))
                                    })
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                records.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "popup-host-state.css",
        "outer:disabled host:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    let on_host = Point { x: 5.0, y: 5.0 };
    let in_popup = Point { x: 5.0, y: 40.0 };
    harness.frame();
    harness.button_down(on_host);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    disable.set(true);
    harness.frame();
    harness.button_up(Point { x: 90.0, y: 90.0 });
    harness.button_down(in_popup);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
    harness.button_up(in_popup);
    harness.frame();
    assert!(bridge.borrow().is_empty());
}

#[test]
fn releasing_onto_a_popup_cannot_seed_hover_from_the_host_it_left() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .pressed(|p| p.padding(px(1.0)))
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let records = records.clone();
                                let gate_records = gate_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_press(|| {})
                                    .on_hover(move |over| {
                                        gate_records.borrow_mut().push(("gate", over))
                                    })
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                records.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "popup-host-state.css",
        "outer:disabled host:hover tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    let on_host = Point { x: 5.0, y: 5.0 };
    let in_popup = Point { x: 5.0, y: 40.0 };
    harness.frame();
    harness.button_down(on_host);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    disable.set(true);
    harness.frame();
    harness.button_up(in_popup);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
}

#[test]
fn releasing_onto_a_popup_keeps_its_independent_css_fallback() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .pressed(|p| p.padding(px(1.0)))
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let records = records.clone();
                                let gate_records = gate_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_press(|| {})
                                    .on_hover(move |over| {
                                        gate_records.borrow_mut().push(("gate", over))
                                    })
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                records.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "popup-host-state.css",
        "outer:disabled host:hover tile:hover { background: green; } outer:disabled tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    let on_host = Point { x: 5.0, y: 5.0 };
    let in_popup = Point { x: 5.0, y: 40.0 };
    harness.frame();
    harness.button_down(on_host);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    disable.set(true);
    harness.frame();
    harness.button_up(in_popup);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
}

#[test]
fn replacing_capture_in_a_popup_cannot_use_the_old_hosts_active_style() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .on_hover(|_| {})
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .pressed(|p| p.padding(px(1.0)))
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let records = records.clone();
                                let gate_records = gate_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_press(|| {})
                                    .on_hover(move |over| {
                                        gate_records.borrow_mut().push(("gate", over))
                                    })
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                records.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let sheet = smudge_core::stylesheet::Stylesheet::parse(
        "popup-host-state.css",
        "outer:disabled host:active tile:hover { background: green; }",
    );
    assert!(sheet.diagnostics().is_empty());
    harness.app().add_stylesheet(sheet);
    let on_host = Point { x: 5.0, y: 5.0 };
    let in_popup = Point { x: 5.0, y: 40.0 };
    harness.frame();
    harness.button_down(on_host);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    disable.set(true);
    harness.frame();
    harness.button_down(in_popup);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
    harness.button_up(in_popup);
    harness.frame();
    assert!(bridge.borrow().is_empty());
}

#[test]
fn disabling_a_laid_out_host_does_not_admit_its_stale_css_in_a_moved_popup() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let bridge_records = bridge.clone();
    let mut harness = Harness::new(110.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(90.0))
                .height(px(60.0))
                .hover(|p| p.padding(px(10.0)))
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_hover(on_host)
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let gate = gate_records.clone();
                                let bridge = bridge_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_hover(move |over| gate.borrow_mut().push(("gate", over)))
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                bridge.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stationary-popup-boundary.css",
        "outer:disabled host:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    assert!(harness.frame().layout_ran);
    harness.move_to(Point { x: 15.0, y: 35.0 });
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true)]);
    assert!(gate.borrow().is_empty());
    assert!(bridge.borrow().is_empty());
    disable.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
}

#[test]
fn opening_a_stationary_toast_clip_does_not_use_the_departing_hosts_hover() {
    check_open_toast_keeps_pointer_roots_separate(false);
}

#[test]
fn settling_a_toast_clip_after_release_does_not_use_the_departing_hosts_hover() {
    check_open_toast_keeps_pointer_roots_separate(true);
}

fn check_open_toast_keeps_pointer_roots_separate(held_spring: bool) {
    use smudge_core::animation::Spring;
    use smudge_core::element::{Layer, Placement};
    use std::time::Duration;
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let bridge_records = bridge.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(60.0))
                .height(px(30.0))
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(30.0))
                        .on_press(|| {})
                        .on_hover(on_host)
                        .overlay_in(
                            Layer::Toast,
                            RwSignal::new(true),
                            Placement::TopLeft,
                            move || {
                                let gate = gate_records.clone();
                                let bridge = bridge_records.clone();
                                let toast = panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .overflow(Overflow::Clip)
                                    .on_hover(move |over| gate.borrow_mut().push(("gate", over)))
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                bridge.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    );
                                if held_spring {
                                    toast.transition(Spring::SMOOTH)
                                } else {
                                    toast
                                }
                            },
                        ),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stationary-toast-boundary.css",
        "gate { border-radius: 15px; } outer:disabled gate { border-radius: 0px; } outer:disabled host:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    let corner = Point { x: 1.0, y: 1.0 };
    if held_spring {
        harness.button_down(corner);
    } else {
        harness.move_to(corner);
    }
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true)]);
    assert!(gate.borrow().is_empty());
    disable.set(true);
    harness.frame();
    if held_spring {
        assert!(gate.borrow().is_empty());
        harness.button_up(corner);
        harness.frame();
        assert!(bridge.borrow().is_empty());
        harness.advance(Duration::from_secs(3));
        harness.frame();
        harness.frame();
    }
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
}

#[test]
fn enabled_layout_can_move_between_css_tiles_without_cycling_the_shared_bridge() {
    let (disabled, enable) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(80.0, 80.0, 1.0, move || {
        panel()
            .style_name("shell")
            .disabled(move || disabled.get())
            .disabled_style(|p| p.padding(px(8.0)))
            .on_hover(on_shell)
            .child(
                panel()
                    .width(px(45.0))
                    .height(px(40.0))
                    .responds_at(|_| false)
                    .hover(|p| p.width(px(40.0)))
                    .child(
                        panel()
                            .width(px(40.0))
                            .height(px(40.0))
                            .responds_at(|_| false)
                            .on_hover(on_bridge)
                            .row()
                            .child(panel().width(px(20.0)).height(px(40.0)).style_name("tile"))
                            .child(panel().width(px(20.0)).height(px(40.0)).style_name("tile")),
                    ),
            )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "css-with-decorative-raw-hit.css",
        "shell:disabled tile:hover { background: green; } shell:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 24.0, y: 16.0 });
    harness.frame();
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert!(shell.borrow().is_empty());
    enable.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(24, 16), Some([0, 128, 0, 255]));
}

#[test]
fn a_popup_does_not_break_the_hosts_own_hover_layout_pin() {
    let (disabled, disable) = reactive::signal_local(false);
    let (host, on_host) = hover_log("host");
    let gate = HoverLog::default();
    let gate_records = gate.clone();
    let bridge = HoverLog::default();
    let bridge_records = bridge.clone();
    let mut harness = Harness::new(110.0, 100.0, 1.0, move || {
        scene(
            panel()
                .style_name("outer")
                .width(px(90.0))
                .height(px(60.0))
                .hover(|p| p.padding(px(10.0)))
                .disabled(move || disabled.get())
                .child(
                    panel()
                        .style_name("host")
                        .width(px(60.0))
                        .height(px(40.0))
                        .hover(|p| p.height(px(30.0)))
                        .on_hover(on_host)
                        .overlay(
                            RwSignal::new(true),
                            smudge_core::element::Placement::Below,
                            move || {
                                let gate = gate_records.clone();
                                let bridge = bridge_records.clone();
                                panel()
                                    .style_name("gate")
                                    .width(px(60.0))
                                    .height(px(30.0))
                                    .on_hover(move |over| gate.borrow_mut().push(("gate", over)))
                                    .child(
                                        panel()
                                            .width(px(60.0))
                                            .height(px(30.0))
                                            .responds_at(|_| false)
                                            .on_hover(move |over| {
                                                bridge.borrow_mut().push(("bridge", over))
                                            })
                                            .child(
                                                panel()
                                                    .style_name("tile")
                                                    .width(px(60.0))
                                                    .height(px(30.0)),
                                            ),
                                    )
                            },
                        ),
                ),
        )
    });
    let css = smudge_core::stylesheet::Stylesheet::parse(
        "stationary-popup-boundary.css",
        "outer:disabled host:hover tile:hover { background: green; }",
    );
    assert!(css.diagnostics().is_empty());
    harness.app().add_stylesheet(css);
    harness.frame();
    harness.move_to(Point { x: 15.0, y: 15.0 });
    assert!(harness.frame().layout_ran);
    harness.move_to(Point { x: 15.0, y: 35.0 });
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true)]);
    assert!(gate.borrow().is_empty());
    assert!(bridge.borrow().is_empty());
    disable.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*host.borrow(), [("host", true)]);
    assert!(gate.borrow().is_empty());
    assert!(bridge.borrow().is_empty());
    harness.move_to(Point { x: 15.0, y: 50.0 });
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
    assert_eq!(*gate.borrow(), [("gate", true)]);
    assert!(bridge.borrow().is_empty());
}

#[test]
fn disabling_a_parent_does_not_reinterpret_a_layout_pinned_childs_region() {
    check_pinned_local_region_after_parent_toggle(false, RegionToggleTiming::AlreadyPinned);
}

#[test]
fn disabling_a_parent_still_retests_a_changed_pinned_childs_region() {
    check_pinned_local_region_after_parent_toggle(true, RegionToggleTiming::AlreadyPinned);
}

#[test]
fn reenabling_a_parent_does_not_break_a_layout_pin_with_stylesheets_active() {
    check_pinned_local_region_after_parent_toggle(false, RegionToggleTiming::Reenable);
}

#[test]
fn disabling_before_the_first_hover_layout_preserves_the_accepted_region() {
    check_pinned_local_region_after_parent_toggle(false, RegionToggleTiming::BeforeLayout);
}

#[test]
fn disabling_before_the_first_hover_layout_rechecks_a_real_region_change() {
    check_pinned_local_region_after_parent_toggle(true, RegionToggleTiming::BeforeLayout);
}

#[derive(Clone, Copy)]
enum RegionToggleTiming {
    AlreadyPinned,
    Reenable,
    BeforeLayout,
}

fn check_pinned_local_region_after_parent_toggle(changes: bool, timing: RegionToggleTiming) {
    let (disabled, disable) = reactive::signal_local(false);
    let eligibility = disabled.clone();
    let (parent, on_parent) = hover_log("parent");
    let (child, on_child) = hover_log("child");
    let mut harness = Harness::new(80.0, 40.0, 1.0, move || {
        panel()
            .column()
            .align_items(smudge_core::style::Align::End)
            .disabled(move || disabled.get())
            .on_hover(on_parent)
            .child(
                panel()
                    .width(px(60.0))
                    .height(px(30.0))
                    .hover(|p| p.width(px(20.0)))
                    .responds_at(move |p| {
                        p.x > if changes && eligibility.get() {
                            55.0
                        } else {
                            12.0
                        }
                    })
                    .on_hover(on_child),
            )
    });
    if matches!(timing, RegionToggleTiming::Reenable) {
        let sheet = smudge_core::stylesheet::Stylesheet::parse(
            "unrelated-css.css",
            "spare:hover { background: green; }",
        );
        assert!(sheet.diagnostics().is_empty());
        harness.app().add_stylesheet(sheet);
    }
    harness.frame();
    harness.move_to(Point { x: 68.0, y: 5.0 });
    if !matches!(timing, RegionToggleTiming::BeforeLayout) {
        assert!(harness.frame().layout_ran);
    }
    assert_eq!(*parent.borrow(), [("parent", true)]);
    assert_eq!(*child.borrow(), [("child", true)]);
    disable.set(true);
    harness.frame();
    assert_eq!(*parent.borrow(), [("parent", true), ("parent", false)]);
    if changes {
        assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
    } else {
        assert_eq!(*child.borrow(), [("child", true)]);
    }
    if matches!(timing, RegionToggleTiming::Reenable) {
        disable.set(false);
        harness.frame();
        assert_eq!(
            *parent.borrow(),
            [("parent", true), ("parent", false), ("parent", true)]
        );
        assert_eq!(*child.borrow(), [("child", true)]);
    }
}

#[test]
fn truncating_hover_preserves_a_layout_pinned_ancestors_region() {
    check_truncation_preserves_the_accepted_region(false);
}

#[test]
fn a_layout_pin_uses_the_region_sample_from_when_the_ancestor_joined_hover() {
    check_truncation_preserves_the_accepted_region(true);
}

fn check_truncation_preserves_the_accepted_region(initially_disabled: bool) {
    let (shell_disabled, disable_shell) = reactive::signal_local(false);
    let (anchor_disabled, disable_anchor) = reactive::signal_local(initially_disabled);
    let (leaf_disabled, disable_leaf) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (anchor, on_anchor) = hover_log("anchor");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 40.0, 1.0, move || {
        panel()
            .column()
            .align_items(smudge_core::style::Align::End)
            .disabled(move || shell_disabled.get())
            .on_hover(on_shell)
            .child(
                panel()
                    .width(px(60.0))
                    .height(px(30.0))
                    .disabled(move || anchor_disabled.get())
                    .disabled_style(|p| p.width(px(20.0)))
                    .hover(|p| p.width(px(20.0)))
                    .responds_at(|p| p.x > 12.0)
                    .on_hover(on_anchor)
                    .child(
                        panel()
                            .absolute()
                            .inset(smudge_core::style::Edges::all(px(0.0)))
                            .width(px(60.0))
                            .height(px(30.0))
                            .disabled(move || leaf_disabled.get())
                            .on_hover(on_leaf),
                    ),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 68.0, y: 5.0 });
    let moved = harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    if initially_disabled {
        assert!(anchor.borrow().is_empty());
        disable_anchor.set(false);
        assert!(harness.frame().layout_ran);
    } else {
        assert!(moved.layout_ran);
    }
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
    disable_leaf.set(true);
    harness.frame();
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
    disable_shell.set(true);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
}

#[test]
fn deferred_release_refreshes_the_local_region_of_the_hover_path() {
    check_release_region_sample(false);
}

#[test]
fn a_pointer_move_refreshes_the_local_region_of_the_hover_path() {
    check_release_region_sample(true);
}

fn check_release_region_sample(move_after_release: bool) {
    let (shell_disabled, disable_shell) = reactive::signal_local(false);
    let (leaf_disabled, disable_leaf) = reactive::signal_local(false);
    let (left_aligned, align_left) = reactive::signal_local(false);
    let (shell, on_shell) = hover_log("shell");
    let (anchor, on_anchor) = hover_log("anchor");
    let (leaf, on_leaf) = hover_log("leaf");
    let mut harness = Harness::new(80.0, 40.0, 1.0, move || {
        use smudge_core::style::{Align, Edges};
        panel()
            .column()
            .align_items(move || {
                if left_aligned.get() {
                    Align::Start
                } else {
                    Align::End
                }
            })
            .disabled(move || shell_disabled.get())
            .on_hover(on_shell)
            .child(
                panel()
                    .width(px(60.0))
                    .height(px(30.0))
                    .hover(|p| p.width(px(20.0)))
                    .responds_at(|p| p.x < 12.0)
                    .on_hover(on_anchor)
                    .child(
                        panel()
                            .absolute()
                            .inset(Edges::all(px(0.0)))
                            .width(px(60.0))
                            .height(px(30.0))
                            .disabled(move || leaf_disabled.get())
                            .on_hover(on_leaf)
                            .on_press(|| {}),
                    ),
            )
    });
    let point = Point { x: 68.0, y: 5.0 };
    harness.frame();
    harness.button_down(point);
    disable_shell.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*leaf.borrow(), [("leaf", true)]);
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
    harness.button_up(point);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true), ("shell", false)]);
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
    if move_after_release {
        harness.move_to(point);
        harness.frame();
    }
    align_left.set(true);
    disable_leaf.set(true);
    assert!(harness.frame().layout_ran);
    assert_eq!(*leaf.borrow(), [("leaf", true), ("leaf", false)]);
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
    disable_shell.set(false);
    harness.frame();
    assert_eq!(*anchor.borrow(), [("anchor", true)]);
}

#[test]
fn a_pinned_css_leaf_keeps_its_matching_fallback_after_ancestor_enable() {
    let (disabled, toggle) = reactive::signal_local(true);
    let (shell, on_shell) = hover_log("shell");
    let (outer, on_outer) = hover_log("outer");
    let (bridge, on_bridge) = hover_log("bridge");
    let mut harness = Harness::new(130.0, 60.0, 1.0, move || {
        scene(
            panel()
                .row()
                .style_name("shell")
                .disabled(move || disabled.get())
                .on_hover(on_shell)
                .child(
                    panel()
                        .row()
                        .width(px(60.0))
                        .height(px(24.0))
                        .overflow(Overflow::Clip)
                        .on_hover(on_outer)
                        .hover(|patch| patch.width(px(20.0)))
                        .child(
                            panel()
                                .width(px(60.0))
                                .height(px(24.0))
                                .on_hover(on_bridge)
                                .responds_at(|_| false)
                                .child(panel().width(px(60.0)).height(px(24.0)).style_name("leaf")),
                        ),
                )
                .child(panel().width(px(70.0)).height(px(24.0)).on_hover(|_| {})),
        )
    });
    let stylesheet = smudge_core::stylesheet::Stylesheet::parse(
        "pinned-css-fallback.css",
        "shell:disabled leaf:hover { background: green; } shell:hover leaf:hover { background: green; }",
    );
    assert!(stylesheet.diagnostics().is_empty());
    harness.app().add_stylesheet(stylesheet);
    harness.frame();
    harness.move_to(Point { x: 50.0, y: 5.0 });
    harness.frame();
    assert!(shell.borrow().is_empty());
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(5, 5), Some([0, 128, 0, 255]));
    toggle.set(false);
    harness.frame();
    assert_eq!(*shell.borrow(), [("shell", true)]);
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert_eq!(*bridge.borrow(), [("bridge", true)]);
    assert_eq!(harness.pixel(5, 5), Some([0, 128, 0, 255]));
}

#[test]
fn a_withdrawn_ancestor_suppresses_captured_moves_and_disarms_the_source() {
    let (hidden, hide) = reactive::signal_local(false);
    let log: EventLog = Rc::default();
    let observer = drag_logger(&log, "child", Handled::No);
    let record = |event: &'static str| {
        let log = log.clone();
        move || log.borrow_mut().push(event.to_owned())
    };
    let (moved, button, up) = (record("move"), record("button"), record("button up"));
    let (payload, cancel, release) = (record("payload"), record("cancel"), record("release"));
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel().disabled(true).hidden(move || hidden.get()).child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .on_pointer_move(move |_| moved())
                    .on_pointer_up(move |_| release())
                    .on_pointer_cancel(cancel)
                    .on_button_down(|_| Handled::Yes)
                    .on_button_move(move |_| button())
                    .on_button_up(move |_| up())
                    .on_drag(observer)
                    .drag_source(payload),
            ),
        )
    });
    harness.frame();
    let at = Point { x: 10.0, y: 10.0 };
    harness.button_down(at);
    harness.move_to(Point { x: 11.0, y: 10.0 });
    assert_eq!(*log.borrow(), ["move", "button", "child moved", "move"]);
    log.borrow_mut().clear();
    hide.set(true);
    harness.frame();
    harness.move_to(Point { x: 30.0, y: 10.0 });
    harness.button_up(at);
    harness.app().release_press();
    log.borrow_mut().sort();
    assert_eq!(*log.borrow(), ["button up", "cancel", "child ended"]);
}

#[test]
fn a_withdrawn_drag_observer_skips_claims_and_moves_but_hears_the_end() {
    use smudge_core::animation::Spring;

    let (open, close) = reactive::signal_local(true);
    let log: EventLog = Rc::default();
    let (outer, inner) = (drag_logger(&log, "outer", Handled::No), log.clone());
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel().on_drag(outer).child(show(
            move || open.get(),
            move || {
                let claim = inner.clone();
                panel().exit(Spring::SMOOTH).child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .on_drag(drag_logger(&inner, "inner", Handled::No))
                        .on_drag_claim(move || {
                            claim.borrow_mut().push("claim".into());
                            Handled::Yes
                        }),
                )
            },
        ))
    });
    harness.frame();
    let at = Point { x: 10.0, y: 10.0 };
    harness.button_down(at);
    close.set(false);
    harness.frame();
    assert!(harness.app().is_animating());
    harness.move_to(Point { x: 30.0, y: 10.0 });
    harness.button_up(at);
    assert_eq!(*log.borrow(), ["outer moved", "inner ended", "outer ended"]);
}

#[test]
fn a_withdrawn_source_hears_drag_end_without_a_miss() {
    let (hidden, hide) = reactive::signal_local(false);
    let log: EventLog = Rc::default();
    let (miss, end, cancel) = (log.clone(), log.clone(), log.clone());
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel().hidden(move || hidden.get()).child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .drag_source(|| 1)
                    .on_drag_miss(move |_| miss.borrow_mut().push("miss".into()))
                    .on_drag_end(move |dropped| end.borrow_mut().push(format!("end {dropped}")))
                    .on_pointer_cancel(move || cancel.borrow_mut().push("cancel".into())),
            ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 10.0 });
    let away = Point { x: 70.0, y: 10.0 };
    harness.move_to(away);
    hide.set(true);
    harness.frame();
    harness.button_up(away);
    assert_eq!(*log.borrow(), ["end false", "cancel"]);
}

#[test]
fn a_withdrawn_capture_hears_cancellation_instead_of_an_ordinary_release() {
    let (hidden, hide) = reactive::signal_local(false);
    let (ups, on_up) = point_log();
    let (cancels, on_cancel) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel().hidden(move || hidden.get()).child(
            panel()
                .width(px(40.0))
                .height(px(40.0))
                .on_pointer_up(on_up)
                .on_pointer_cancel(on_cancel),
        )
    });
    harness.frame();
    let at = Point { x: 10.0, y: 10.0 };
    harness.button_down(at);
    hide.set(true);
    harness.frame();
    harness.button_up(at);
    assert!(ups.borrow().is_empty());
    assert_eq!(cancels.get(), 1);
}

#[test]
fn revealing_a_withdrawn_control_cannot_resume_its_released_drag() {
    for hide_parent in [true, false] {
        let (hidden, hide) = reactive::signal_local(false);
        let parent = hidden.clone();
        let dragging = Rc::new(Cell::new(false));
        let (down, up) = (dragging.clone(), dragging.clone());
        let (moves, mut on_move) = point_log();
        let (releases, mut on_release) = press_counter();
        let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
            panel().hidden(move || hide_parent && parent.get()).child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .hidden(move || !hide_parent && hidden.get())
                    .on_pointer_down(move |_| down.set(true))
                    .on_pointer_move(move |at| {
                        if dragging.get() {
                            on_move(at);
                        }
                    })
                    .on_pointer_up(move |_| {
                        up.set(false);
                        on_release();
                    }),
            )
        });
        harness.frame();
        let at = Point { x: 10.0, y: 10.0 };
        for cancel in [false, true] {
            harness.button_down(at);
            harness.move_to(at);
            assert_eq!(*moves.borrow(), [at]);
            moves.borrow_mut().clear();
            hide.set(true);
            harness.frame();
            if cancel {
                harness.app().release_press();
            }
            harness.button_up(at);
            hide.set(false);
            harness.frame();
            harness.move_to(Point { x: 25.0, y: 10.0 });
            assert!(moves.borrow().is_empty(), "hover continued the drag");
            assert_eq!(releases.get(), 1 + u32::from(cancel));
        }
    }
}

#[test]
fn clearing_the_pressed_style_cannot_turn_a_withdrawn_release_into_a_click() {
    for hidden_while_pressed in [true, false] {
        let (hidden, hide) = reactive::signal_local(false);
        let (presses, on_press) = press_counter();
        let (ups, on_up) = point_log();
        let (cancels, cancel) = press_counter();
        let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
            scene(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .hidden(move || hidden.get())
                    .pressed(|style| style.hidden(hidden_while_pressed))
                    .on_press(on_press)
                    .on_pointer_up(on_up)
                    .on_pointer_cancel(cancel),
            )
        });
        harness.frame();
        let at = Point { x: 10.0, y: 10.0 };
        harness.button_down(at);
        hide.set(!hidden_while_pressed);
        harness.frame();
        harness.button_up(at);
        assert_eq!(presses.get(), 0);
        assert!(ups.borrow().is_empty());
        assert_eq!(cancels.get(), 1);
    }
}

#[test]
fn clearing_the_drop_style_rechecks_the_destination_before_delivery() {
    let (hidden, hide) = reactive::signal_local(false);
    let log: EventLog = Rc::default();
    let (drop, miss, end) = (log.clone(), log.clone(), log.clone());
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel()
            .row()
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .drag_source(|| 1)
                    .on_drag_miss(move |_| miss.borrow_mut().push("miss".into()))
                    .on_drag_end(move |dropped| end.borrow_mut().push(format!("end {dropped}"))),
            )
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .hidden(move || hidden.get())
                    .drop_style(|style| style.hidden(false))
                    .drop_target::<i32>(
                        |_| true,
                        move |_, _| drop.borrow_mut().push("drop".into()),
                    ),
            )
    });
    harness.frame();
    for withdraw in [false, true] {
        let destination = Point { x: 50.0, y: 10.0 };
        harness.button_down(Point { x: 10.0, y: 10.0 });
        harness.move_to(destination);
        hide.set(withdraw);
        harness.frame();
        harness.button_up(destination);
        harness.frame();
    }
    assert_eq!(*log.borrow(), ["drop", "end true", "miss", "end false"]);
}

#[test]
fn a_pointer_down_rechecks_a_target_whose_ancestor_hover_just_hid_it() {
    let (downs, mut on_down) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel().hover(|style| style.hidden(true)).child(
                panel()
                    .width(px(40.0))
                    .height(px(40.0))
                    .focusable()
                    .on_pointer_down(move |_| on_down()),
            ),
        )
    });
    harness.frame();
    harness.event(InputEvent::pointer_down(
        Point { x: 10.0, y: 10.0 },
        PointerButton::Primary,
    ));
    assert_eq!(downs.get(), 0);
    assert_eq!(harness.app().focused(), None);
}

#[test]
fn clearing_the_drop_style_cannot_reveal_a_source_for_the_same_release() {
    let log: EventLog = Rc::default();
    let (miss, end, cancel) = (log.clone(), log.clone(), log.clone());
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .drop_style(|style| style.hidden(true))
                .drop_target::<i32>(|_| true, |_, _| panic!("the target hid on drag over"))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .drag_source(|| 1)
                        .on_drag_miss(move |_| miss.borrow_mut().push("miss".into()))
                        .on_drag_end(move |dropped| end.borrow_mut().push(format!("end {dropped}")))
                        .on_pointer_cancel(move || cancel.borrow_mut().push("cancel".into())),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 10.0 });
    let at = Point { x: 20.0, y: 10.0 };
    harness.move_to(at);
    harness.button_up(at);
    assert_eq!(*log.borrow(), ["end false", "cancel"]);
}

#[test]
fn clearing_the_drop_style_cannot_reveal_a_source_for_the_same_move() {
    let log: EventLog = Rc::default();
    let outer = drag_logger(&log, "outer", Handled::No);
    let (moved, observer) = (log.clone(), drag_logger(&log, "observer", Handled::No));
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel().on_drag(outer).child(
            panel()
                .drop_style(|style| style.hidden(true))
                .drop_target::<i32>(|_| true, |_, _| {})
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(40.0))
                        .drag_source(|| 1)
                        .on_drag(observer)
                        .on_pointer_move(move |_| moved.borrow_mut().push("move".into())),
                ),
        )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 10.0 });
    log.borrow_mut().clear();
    harness.move_to(Point { x: 20.0, y: 10.0 });
    harness.move_to(Point { x: 60.0, y: 10.0 });
    assert_eq!(*log.borrow(), ["outer moved", "outer moved"]);
    log.borrow_mut().clear();
    harness.move_to(Point { x: 70.0, y: 10.0 });
    assert_eq!(*log.borrow(), ["observer moved", "outer moved", "move"]);
}

#[test]
fn a_retained_capture_cannot_reveal_a_hidden_destination_by_hovering_it() {
    check_retained_capture_withdrawal(true);
}

#[test]
fn a_retained_capture_skips_new_members_hidden_by_an_ancestor_enter() {
    check_retained_capture_withdrawal(false);
}

fn check_retained_capture_withdrawal(initially_hidden: bool) {
    let (right, move_right) = reactive::signal_local(false);
    let left = right.clone();
    let (outer, outer_hover) = hover_log("outer");
    let (inner, inner_hover) = hover_log("inner");
    let moves = Rc::new(Cell::new(0));
    let cancels = Rc::new(Cell::new(0));
    let (moved, cancelled) = (moves.clone(), cancels.clone());
    let mut harness = Harness::new(120.0, 60.0, 1.0, move || {
        let shared = KeepAlive::new(move |_| {
            let (moved, cancelled) = (moved.clone(), cancelled.clone());
            panel()
                .width(px(30.0))
                .height(px(30.0))
                .on_pointer_move(move |_| moved.set(moved.get() + 1))
                .on_pointer_cancel(move || cancelled.set(cancelled.get() + 1))
        });
        let other = shared.clone();
        panel()
            .row()
            .child(
                panel()
                    .width(px(50.0))
                    .child(show(move || !left.get(), move || shared.slot("panel"))),
            )
            .child(
                panel().width(px(50.0)).on_hover(outer_hover).child(
                    panel()
                        .hover(|style| style.hidden(!initially_hidden))
                        .child(
                            panel()
                                .hidden(initially_hidden)
                                .hover(|style| style.hidden(false))
                                .on_hover(inner_hover)
                                .child(show(move || right.get(), move || other.slot("panel"))),
                        ),
                ),
            )
    });
    harness.frame();
    harness.button_down(Point { x: 10.0, y: 10.0 });
    moves.set(0);
    move_right.set(true);
    harness.frame();
    let away = Point { x: 110.0, y: 40.0 };
    harness.move_to(away);
    assert_eq!(*outer.borrow(), [("outer", true)]);
    assert!(inner.borrow().is_empty(), "{inner:?}");
    assert_eq!(moves.get(), 0);
    harness.button_up(away);
    harness.frame();
    assert_eq!(cancels.get(), 1);
    assert_eq!(*outer.borrow(), [("outer", true), ("outer", false)]);
    assert!(inner.borrow().is_empty());
}

#[test]
fn revealing_a_retained_host_reconciles_hover_when_capture_ends_over_the_same_child() {
    let (right, move_right) = reactive::signal_local(false);
    let left = right.clone();
    let (hidden, hide) = reactive::signal_local(true);
    let (host, on_hover) = hover_log("host");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let shared = KeepAlive::new(|_| panel().width(px(40.0)).height(px(40.0)).on_press(|| {}));
        let other = shared.clone();
        panel()
            .child(show(move || !left.get(), move || shared.slot("panel")))
            .child(
                panel()
                    .hidden(move || hidden.get())
                    .on_hover(on_hover)
                    .child(show(move || right.get(), move || other.slot("panel"))),
            )
    });
    harness.frame();
    let at = Point { x: 10.0, y: 10.0 };
    harness.button_down(at);
    move_right.set(true);
    harness.frame();
    assert!(host.borrow().is_empty());
    hide.set(false);
    harness.frame();
    harness.button_up(at);
    harness.frame();
    assert_eq!(*host.borrow(), [("host", true)]);
    harness.move_to(Point { x: 90.0, y: 55.0 });
    assert_eq!(*host.borrow(), [("host", true), ("host", false)]);
}

#[test]
fn a_hover_enter_that_hides_its_branch_cannot_enter_the_child_too() {
    let (disabled, disable) = reactive::signal_local(false);
    let (child, enter) = hover_log("child");
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .disabled(move || disabled.get())
                .hover(|style| style.hidden(true))
                .child(panel().width(px(40.0)).height(px(40.0)).on_hover(enter)),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 10.0 });
    assert!(child.borrow().is_empty());
    disable.set(true);
    harness.frame();
    harness.settle();
    assert_eq!(*child.borrow(), [("child", true)]);
    harness.move_to(Point { x: 10.0, y: 10.0 });
    harness.move_to(Point { x: 80.0, y: 50.0 });
    harness.settle();
    assert_eq!(*child.borrow(), [("child", true), ("child", false)]);
}

#[test]
fn leaving_a_host_that_hides_itself_cannot_enter_its_popup() {
    check_popup_after_host_leave(true);
}

#[test]
fn a_popup_revealed_before_layout_gets_one_enter_over_unchanged_geometry() {
    check_popup_after_host_leave(false);
}

fn check_popup_after_host_leave(frame_while_hidden: bool) {
    let (hidden, hide) = reactive::signal_local(false);
    let popup = HoverLog::default();
    let entered = popup.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scene(
            panel()
                .width(px(50.0))
                .height(px(30.0))
                .hidden(move || hidden.get())
                .hover(|style| style.hidden(false))
                .overlay(
                    RwSignal::new(true),
                    smudge_core::element::Placement::Below,
                    move || {
                        let entered = entered.clone();
                        panel()
                            .width(px(50.0))
                            .height(px(30.0))
                            .on_hover(move |over| entered.borrow_mut().push(("popup", over)))
                    },
                ),
        )
    });
    harness.frame();
    harness.move_to(Point { x: 10.0, y: 10.0 });
    hide.set(true);
    harness.frame();
    let inside = Point { x: 10.0, y: 40.0 };
    harness.move_to(inside);
    assert!(popup.borrow().is_empty());
    if frame_while_hidden {
        harness.frame();
        harness.settle();
        assert!(popup.borrow().is_empty());
    }
    hide.set(false);
    harness.frame();
    harness.settle();
    assert_eq!(*popup.borrow(), [("popup", true)]);
    harness.move_to(inside);
    harness.move_to(Point { x: 80.0, y: 80.0 });
    harness.settle();
    assert_eq!(*popup.borrow(), [("popup", true), ("popup", false)]);
}

#[test]
fn only_the_primary_release_ends_a_press_that_another_button_joined() {
    let (presses, on_press) = press_counter();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        scene(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .on_press(on_press)
                .on_button_down(|_| Handled::Yes),
        )
    });
    harness.frame();
    let at = Point { x: 10.0, y: 5.0 };
    let (primary, secondary) = (PointerButton::Primary, PointerButton::Secondary);

    harness.event(InputEvent::pointer_down(at, primary));
    harness.event(InputEvent::pointer_down(at, secondary));
    harness.event(InputEvent::pointer_up(at, secondary));
    assert_eq!(presses.get(), 0, "the primary button is still held");
    harness.event(InputEvent::pointer_down(at, secondary));
    harness.event(InputEvent::pointer_up(at, primary));
    assert_eq!(presses.get(), 1, "the secondary button is still held");
}
