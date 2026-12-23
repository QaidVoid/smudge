use std::rc::Rc;

use super::{Endpoint, Order, block_range, carried, join, ordered};

#[test]
fn revealing_a_caret_in_a_cut_label_uses_the_painted_edge() {
    use crate::a11y::{Hidden, text_runs};
    use crate::layout::{LinePlacement, TextLayout};
    use crate::{TextAlign, TextStyle, TextSystem};
    use smudge_core::geometry::Point;
    use smudge_core::style::WritingDirection::{self, LeftToRight, RightToLeft};

    TextSystem::bundled_only().install();
    let style = TextStyle::default();
    let placements = |directions: &'static [WritingDirection]| {
        directions.iter().flat_map(|&direction| {
            [TextAlign::Start, TextAlign::Center, TextAlign::End]
                .map(|align| LinePlacement::new(120.0, align, direction))
        })
    };
    let ways = [
        ("שלום\nעוד", &[LeftToRight, RightToLeft][..]),
        ("four\nmore", &[LeftToRight]),
    ]
    .into_iter()
    .flat_map(|(text, directions)| {
        placements(directions).flat_map(move |before| {
            placements(directions).map(move |placement| (text, before, placement))
        })
    });
    for (text, before, placement) in ways {
        let mut layout = TextLayout::new(text, &style, None);
        layout.truncate(text, Some(1), None, &style);
        layout.place_lines(None, before);
        let caret = |offset, upstream| {
            let layout = &layout;
            let shift = super::moves(&layout.layout, placement)
                .then_some(|row| layout.line_shift(row, placement));
            super::caret_in(&layout.layout, offset, upstream, shift, layout.last_cut())
        };
        let start = caret(0, false);
        let first = text.chars().next().expect("a letter");
        let inside = caret(first.len_utf8(), false);
        let hidden = caret(text.len(), true);
        layout.place_lines(None, placement);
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
        let (first, last) = (visible.bounds.x0, visible.bounds.x1);
        let (begin, end, step) = if layout.layout.is_rtl() {
            (last, first, -visible.character_widths[0])
        } else {
            (first, last, visible.character_widths[0])
        };
        assert!((start.x0 - begin).abs() < 0.01);
        assert!(
            start.y0 < visible.bounds.y1,
            "the reading start is on the first row"
        );

        assert!((inside.x0 - (begin + step)).abs() < 0.01);
        assert!((hidden.x0 - end).abs() < 0.01);
        assert!(
            hidden.y1 <= visible.bounds.y1,
            "reveal stays on the visible row"
        );
    }
}

#[test]
fn revealing_a_caret_in_the_hidden_end_of_a_row_stays_at_its_ellipsis() {
    use crate::layout::{LinePlacement, TextLayout};
    use crate::{TextStyle, TextSystem};

    TextSystem::bundled_only().install();
    let style = TextStyle::default();
    for text in ["four five six", "שלום עולם עוד"] {
        let mut layout = TextLayout::new(text, &style, None);
        layout.truncate(text, Some(1), Some(60.0), &style);
        let (_, cut) = layout.last_cut().expect("the row is cut");
        let shift = super::moves(&layout.layout, LinePlacement::default())
            .then_some(|row| layout.line_shift(row, LinePlacement::default()));
        let caret = super::caret_in(&layout.layout, text.len(), true, shift, layout.last_cut());
        assert!(
            (caret.x0 - (cut.edge + cut.shift)).abs() < 0.01,
            "{text}: {caret:?}"
        );
    }
}

#[test]
fn revealing_a_wrapped_rtl_caret_preserves_drag_hits_and_wrap_affinity() {
    use super::{Nav, RichNav, drag_hit};
    use crate::layout::{LinePlacement, RichLayout, RichLayoutOptions};
    use crate::{TextAlign, TextStyle, TextSystem};
    use smudge_core::geometry::Point;
    use smudge_core::style::WritingDirection;
    use std::cell::RefCell;

    TextSystem::bundled_only().install();
    let text = "שלום   עולם";
    let layout = RichLayout::new(
        text,
        &TextStyle::default(),
        &[(0..text.len(), Default::default())],
        Some(48.0),
        RichLayoutOptions {
            direction: WritingDirection::RightToLeft,
            ..Default::default()
        },
    );
    let shared = Rc::new(RefCell::new(Some(layout)));
    let nav = RichNav(Rc::new(RefCell::new(Some(shared))));
    let hit = drag_hit(nav.0.clone(), ());
    let point = Point { x: 15.0, y: 6.0 };
    let before = hit(point).unwrap().at;
    let boundary = "שלום   ".len();
    let placement = LinePlacement::new(120.0, TextAlign::Start, WritingDirection::RightToLeft);
    let previous = nav.caret(boundary, true, placement).unwrap();
    let next = nav.caret(boundary, false, placement).unwrap();
    assert_eq!(hit(point).unwrap().at, before);
    assert!(previous.y0 < next.y0);
    assert!((next.x0 - 120.0).abs() < 0.01);
    let runs = nav
        .with(|rich| crate::a11y::text_runs(&rich.layout, text, Point::default(), None, &[]))
        .unwrap();
    let first = &runs[0];
    assert_eq!(first.text, &text[..boundary]);
    assert!((previous.x0 - (120.0 - first.bounds.width())).abs() < 0.01);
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
fn keys_appended_before_a_tail_are_indexed_alone_and_join_the_selection() {
    use smudge_core::reactive::prelude::*;

    let mut fixture = AppendingScope::new(Vec::new());
    fixture
        .keys
        .set(super::SelectionKeys::new((0..1000).collect()).with_tail(vec![5000, 5001]));
    fixture.harness.settle();
    fixture.scope.select_all();
    super::KEYS_INDEXED.set(0);
    fixture.keys.update(|keys| keys.extend([1000]));
    fixture.harness.settle();
    assert_eq!(super::KEYS_INDEXED.get(), 1);
    assert_eq!(*fixture.scope.anchor.borrow(), Some(end(0, 0)));
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(5001, 4)));
    let text = fixture
        .scope
        .selected_text()
        .expect("everything is selected");
    assert!(text.ends_with("\n999\n1000\n5000\n5001"));
    fixture.scope.move_focus(super::Step::Left);
    *fixture.scope.focus.borrow_mut() = Some(end(1000, 4));
    fixture.scope.move_focus(super::Step::Right);
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(5000, 0)));
    fixture.scope.move_focus(super::Step::Left);
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(1000, 4)));
}

#[test]
fn replacing_the_tail_carries_the_end_of_a_selection_inside_it() {
    use smudge_core::reactive::prelude::*;

    let mut fixture = AppendingScope::new(Vec::new());
    let keys = super::SelectionKeys::new(vec![0, 1]).with_tail(vec![8, 9]);
    fixture.keys.set(keys.clone());
    fixture.harness.settle();
    fixture.scope.select_all();
    fixture.keys.set(keys.clone().with_tail(vec![7, 8]));
    fixture.harness.settle();
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(8, usize::MAX)));
    assert_eq!(fixture.scope.selected_text().as_deref(), Some("0\n1\n7\n8"));
    fixture.keys.set(keys.with_tail(Vec::new()));
    fixture.harness.settle();
    assert_eq!(*fixture.scope.focus.borrow(), Some(end(1, usize::MAX)));
}

#[test]
fn appending_from_a_lazy_snapshot_iterator_keeps_reads_available() {
    let mut keys = super::SelectionKeys::new(vec![10, 20]);
    let snapshot = keys.clone();
    keys.extend((0..2).map(|at| snapshot.to_vec()[at] + 1));
    assert_eq!(snapshot.to_vec(), [10, 20]);
    assert_eq!(keys.to_vec(), [10, 20, 11, 21]);
}

#[test]
fn escape_preserves_empty_selection_gestures_and_clearing_or_withdrawal_cancels_mounts() {
    use crate::{SelectableExt, TextSystem, label, selection_scope_revealing};
    use smudge_core::element::show;
    use smudge_core::geometry::Point;
    use smudge_core::input::{Handled, Key, Modifiers};
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::{Overflow, px};
    use smudge_core::widget::panel;
    use std::cell::Cell;

    TextSystem::bundled_only().install();
    for action in [
        "offscreen",
        "mounted",
        "clear",
        "mounted-clear",
        "remove",
        "hide",
    ] {
        let shown = RwSignal::new(true);
        let mounted = shown.clone();
        let hidden = RwSignal::new(false);
        let hide = hidden.clone();
        let last = RwSignal::new(action.starts_with("mounted"));
        let last_row = last.clone();
        let mount_last = last.clone();
        let escaped = Rc::new(Cell::new(false));
        let bubble = escaped.clone();
        let mounts = Rc::new(Cell::new(0));
        let calls = mounts.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut view = smudge_test::Harness::new(200.0, 80.0, 1.0, move || {
            show(
                move || mounted.get(),
                move || {
                    let calls = calls.clone();
                    let last_row = last_row.clone();
                    let write = write.clone();
                    let hide = hide.clone();
                    let mount_last = mount_last.clone();
                    selection_scope_revealing(
                        || Rc::from([0u32, 1]),
                        u32::to_string,
                        move |_| {
                            calls.set(calls.get() + 1);
                            mount_last.set(true);
                            true
                        },
                        None,
                        move || {
                            let last_row = last_row.clone();
                            let write = write.clone();
                            panel()
                                .column()
                                .height(px(80.0))
                                .overflow(Overflow::Scroll)
                                .on_reveal(move |p| write.set(p.y))
                                .child(label("0").selectable(0u32))
                                .child(panel().height(px(300.0)).shrink(0.0))
                                .child(show(move || last_row.get(), || label("1").selectable(1u32)))
                        },
                    )
                    .hidden(move || hide.get())
                },
            )
            .on_key(move |event| {
                if event.key == Key::Escape && event.pressed {
                    bubble.set(true);
                }
                Handled::No
            })
        });
        view.settle();
        view.click(Point { x: 1.0, y: 8.0 });
        view.settle();
        assert!(view.app().focused().is_some());
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                shift: !matches!(action, "offscreen" | "mounted"),
                ..Default::default()
            },
        );
        match action {
            "clear" | "mounted-clear" | "offscreen" | "mounted" => view.press_key(Key::Escape),
            "remove" => shown.set(false),
            _ => hidden.set(true),
        }
        view.settle();
        assert_eq!(
            escaped.get(),
            matches!(action, "offscreen" | "mounted"),
            "{action}"
        );
        assert_eq!(mounts.get(), usize::from(action == "offscreen"), "{action}");
        if matches!(action, "offscreen" | "mounted") {
            assert!(offset.get() > 220.0, "{action}");
            continue;
        }
        hidden.set(false);
        shown.set(true);
        last.set(true);
        view.settle();
        assert_eq!(offset.get(), 0.0, "{action}");
    }
}
