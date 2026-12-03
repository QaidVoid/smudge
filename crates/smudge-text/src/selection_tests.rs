use std::rc::Rc;

use super::{Endpoint, Order, block_range, carried, join, ordered};

#[test]
fn revealing_a_caret_in_a_cut_rtl_label_uses_the_painted_edge() {
    use crate::a11y::{Hidden, text_runs};
    use crate::layout::TextLayout;
    use crate::{TextStyle, TextSystem};
    use smudge_core::geometry::Point;

    TextSystem::bundled_only().install();
    let style = TextStyle::default();
    let text = "שלום\nעוד";
    let mut layout = TextLayout::new(text, &style, None);
    layout.truncate(text, Some(1), None, &style);
    let (_, cut) = layout.last_cut().expect("the first row is cut");
    let runs = text_runs(
        &layout.layout,
        text,
        Point::default(),
        Some(Hidden {
            kept_lines: 1,
            cut: Some(cut),
        }),
        &[],
    );
    let visible = &runs[0];
    let start = super::label_caret(&layout, 0, false);
    assert!((start.x0 - visible.bounds.x1).abs() < 0.01);
    assert!(
        start.y0 < visible.bounds.y1,
        "the reading start is on the first row"
    );

    let after_first_glyph = visible.bounds.x1 - visible.character_widths[0];
    let inside = super::label_caret(&layout, 'ש'.len_utf8(), false);
    assert!((inside.x0 - after_first_glyph).abs() < 0.01);

    let hidden = super::label_caret(&layout, text.len(), true);
    assert!((hidden.x0 - visible.bounds.x0).abs() < 0.01);
    assert!(
        hidden.y1 <= visible.bounds.y1,
        "reveal stays on the visible row"
    );
}

/// An end in the block of `key` at `offset`.
fn end(key: u32, offset: usize) -> Endpoint<u32> {
    Endpoint {
        key,
        offset,
        affinity: Default::default(),
    }
}

/// The order of `keys`.
fn order(keys: &[u32]) -> Order<u32> {
    Order::new(super::Keys::Fixed(Rc::from(keys)))
}

#[test]
fn ends_order_by_block_then_offset() {
    let order = order(&[3, 1, 2]);
    assert_eq!(
        ordered(&order, &end(2, 0), &end(1, 5)),
        Some((end(1, 5), end(2, 0)))
    );
    assert_eq!(
        ordered(&order, &end(1, 4), &end(1, 2)),
        Some((end(1, 2), end(1, 4)))
    );
    assert_eq!(
        ordered(&order, &end(9, 0), &end(1, 0)),
        None,
        "a key not in the list"
    );
}

#[test]
fn each_block_gets_its_part_of_the_selection() {
    let order = order(&[10, 11, 12, 13]);
    let (start, finish) = (end(11, 3), end(12, 4));
    assert_eq!(block_range(&order, &start, &finish, &10), None);
    assert_eq!(
        block_range(&order, &start, &finish, &11),
        Some(3..usize::MAX)
    );
    assert_eq!(block_range(&order, &start, &finish, &12), Some(0..4));
    assert_eq!(block_range(&order, &start, &finish, &13), None);
    assert_eq!(
        block_range(&order, &end(11, 2), &end(11, 2), &11),
        None,
        "an empty selection covers nothing"
    );
}

#[test]
fn copy_joins_blocks_in_order_with_newlines() {
    let order = order(&[0, 1, 2]);
    let texts = ["alpha beta", "gamma", "delta epsilon"];
    let joined = join(&order, &end(0, 6), &end(2, 5), |key| {
        texts[*key as usize].to_owned()
    });
    assert_eq!(joined, "beta\ngamma\ndelta");
}

#[test]
fn copy_keeps_to_character_boundaries() {
    let order = order(&[0]);
    // The offset 2 falls inside the two bytes of "é".
    let joined = join(&order, &end(0, 0), &end(0, 2), |_| String::from("aé"));
    assert_eq!(joined, "a");
}

#[test]
fn a_selection_keeps_the_blocks_that_remain_when_its_ends_leave() {
    let old = order(&[0, 1, 2, 3, 4]);
    // The first two lines are trimmed from the top, the start's among them.
    let trimmed = order(&[2, 3, 4]);
    assert_eq!(
        carried(&old, &trimmed, &end(1, 3), &end(3, 2)),
        Some((end(2, 0), end(3, 2))),
        "the start moves to the beginning of the first block that remains"
    );
    // The end's block goes from the middle.
    let without_end = order(&[0, 1, 2, 4]);
    assert_eq!(
        carried(&old, &without_end, &end(1, 3), &end(3, 2)),
        Some((end(1, 3), end(2, usize::MAX))),
        "the end moves to the end of the last block that remains"
    );
    // Every selected block goes.
    assert_eq!(carried(&old, &order(&[0, 4]), &end(1, 3), &end(3, 2)), None);
}

#[test]
fn a_block_without_a_layout_steps_through_its_text() {
    use super::{Step, step_text};

    let text = "one two\nthree";
    assert_eq!(step_text(text, 0, Step::Right), Some(1));
    assert_eq!(step_text(text, 0, Step::Left), None, "the start is an edge");
    assert_eq!(step_text(text, 0, Step::WordRight), Some(3));
    assert_eq!(step_text(text, 7, Step::WordLeft), Some(4));
    assert_eq!(
        step_text(text, 2, Step::Down),
        Some(8),
        "to the next hard line"
    );
    assert_eq!(step_text(text, 10, Step::Up), Some(7));
    assert_eq!(step_text(text, 10, Step::LineStart), Some(8));
    assert_eq!(step_text(text, 2, Step::LineEnd), Some(7));
    assert_eq!(step_text(text, 13, Step::Right), None, "the end is an edge");
    assert_eq!(
        step_text("aé", 1, Step::Right),
        Some(3),
        "a whole character"
    );
}

struct AppendingScope {
    harness: smudge_test::Harness,
    keys: smudge_core::reactive::RwSignal<super::SelectionKeys<u32>>,
    scope: Rc<super::Scope<u32>>,
}

impl AppendingScope {
    fn new(keys: Vec<u32>) -> Self {
        use smudge_core::reactive::{RwSignal, prelude::*, use_context};
        use smudge_core::widget::panel;
        use std::cell::RefCell;

        let keys = RwSignal::new(super::SelectionKeys::new(keys));
        let read = keys.clone();
        let found = Rc::new(RefCell::new(None));
        let capture = Rc::clone(&found);
        let mut harness = smudge_test::Harness::new(80.0, 40.0, 1.0, move || {
            super::selection_scope_appending(
                move || read.get(),
                u32::to_string,
                move || {
                    *capture.borrow_mut() = use_context::<Rc<super::Scope<u32>>>();
                    panel()
                },
            )
        });
        harness.settle();
        let scope = found.borrow().clone().expect("content finds its scope");
        Self {
            harness,
            keys,
            scope,
        }
    }
}

#[test]
fn extending_a_thousand_keys_indexes_only_the_three_added_keys() {
    use smudge_core::reactive::prelude::*;

    let mut fixture = AppendingScope::new((0..1000).collect());
    super::KEYS_INDEXED.set(0);
    fixture.keys.update(|keys| keys.extend([1000]));
    fixture.keys.update(|keys| keys.extend([1001, 1002]));
    fixture.harness.settle();
    assert_eq!(super::KEYS_INDEXED.get(), 3);
    *fixture.scope.anchor.borrow_mut() = Some(end(999, 0));
    *fixture.scope.focus.borrow_mut() = Some(end(1002, 4));
    assert_eq!(
        fixture.scope.selected_text().as_deref(),
        Some("999\n1000\n1001\n1002")
    );
    super::KEYS_INDEXED.set(0);
    fixture.scope.refresh();
    assert_eq!(
        super::KEYS_INDEXED.get(),
        0,
        "an unchanged snapshot is free"
    );
}

#[test]
fn appending_an_older_snapshot_branches_without_exposing_later_keys() {
    let mut latest = super::SelectionKeys::new(vec![0, 1]);
    let mut branch = latest.clone();
    let old = Order::new(super::Keys::Appending(branch.clone()));
    latest.extend([2, 3]);
    branch.extend([4]);
    let latest = Order::new(super::Keys::Appending(latest));
    let branch = Order::new(super::Keys::Appending(branch));
    let whole = |order: &Order<u32>, last| join(order, &end(0, 0), &end(last, 1), u32::to_string);
    assert_eq!(whole(&old, 1), "0\n1");
    assert_eq!(whole(&latest, 3), "0\n1\n2\n3");
    assert_eq!(whole(&branch, 4), "0\n1\n4");
    assert_eq!(old.position(&2), None);
}

#[test]
fn appended_duplicates_preserve_backward_selection_and_first_position() {
    use smudge_core::reactive::prelude::*;

    let mut fixture = AppendingScope::new(vec![0, 1, 2]);
    *fixture.scope.anchor.borrow_mut() = Some(end(2, 1));
    *fixture.scope.focus.borrow_mut() = Some(end(0, 0));
    fixture.keys.update(|keys| keys.extend([0, 3]));
    fixture.harness.settle();
    assert_eq!(*fixture.scope.anchor.borrow(), Some(end(2, 1)));
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(0, 0)));
    assert_eq!(fixture.scope.selected_text().as_deref(), Some("0\n1\n2"));
    fixture.scope.move_focus(super::Step::Right);
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(0, 1)));
}

#[test]
fn replacing_or_shortening_a_snapshot_carries_then_clears_the_selection() {
    use smudge_core::reactive::prelude::*;

    let mut fixture = AppendingScope::new(vec![0, 1, 2, 3]);
    let shorter = fixture.keys.get();
    fixture.keys.update(|keys| keys.extend([4]));
    fixture.harness.settle();
    *fixture.scope.anchor.borrow_mut() = Some(end(4, 1));
    *fixture.scope.focus.borrow_mut() = Some(end(1, 0));
    fixture.keys.set(shorter);
    fixture.harness.settle();
    assert_eq!(*fixture.scope.anchor.borrow(), Some(end(3, usize::MAX)));
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(1, 0)));
    assert_eq!(fixture.scope.selected_text().as_deref(), Some("1\n2\n3"));
    fixture.keys.set(super::SelectionKeys::new(vec![2, 3]));
    fixture.harness.settle();
    assert_eq!(*fixture.scope.anchor.borrow(), Some(end(3, usize::MAX)));
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(2, 0)));
    fixture.keys.set(super::SelectionKeys::new(vec![9]));
    fixture.harness.settle();
    assert_eq!(fixture.scope.selected_text(), None);
    assert_eq!(*fixture.scope.anchor.borrow(), None);
    assert_eq!(*fixture.scope.focus.borrow(), None);
}

#[test]
fn appending_from_a_lazy_snapshot_iterator_keeps_reads_available() {
    let mut keys = super::SelectionKeys::new(vec![10, 20]);
    let snapshot = keys.clone();
    keys.extend((0..2).map(|at| snapshot.to_vec()[at] + 1));
    assert_eq!(snapshot.to_vec(), [10, 20]);
    assert_eq!(keys.to_vec(), [10, 20, 11, 21]);
}
