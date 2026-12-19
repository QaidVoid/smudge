//! Behavior tests for keyed dynamic children.
//!
//! Every test drives the same frame pipeline a window does, through the
//! harness, and checks what the surface shows against a harness that mounts
//! the expected list plainly.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use proptest::strategy::Strategy as _;
use smudge_core::animation::Spring;
use smudge_core::element::{Element, for_each};
use smudge_core::geometry::{Color, PixelRect, Point};
use smudge_core::reactive::{WriteSignal, prelude::*};
use smudge_core::style::{Direction, Edges, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

/// The size of one row, in logical pixels.
const ROW: (f32, f32) = (40.0, 10.0);

/// The color the row of `key` paints.
fn row_color(key: u64) -> Color {
    match key {
        1 => Color::rgb(200, 30, 30),
        2 => Color::rgb(30, 200, 30),
        3 => Color::rgb(30, 30, 200),
        _ => Color::rgb(200, 200, 30),
    }
}

/// The element one row mounts for its key: a focusable, colored panel.
fn row(key: u64) -> Element<Panel> {
    panel()
        .width(px(ROW.0))
        .height(px(ROW.1))
        .background(row_color(key))
        .focusable()
}

/// A keyed list of rows under a root panel, with the write half of the list
/// signal and the count of row builds.
fn list_app(initial: Vec<u64>) -> (Harness, WriteSignal<Vec<u64>>, Rc<Cell<u32>>) {
    let (items, set_items) = signal_local(initial);
    let builds = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&builds);
    let harness = Harness::new(100.0, 80.0, 1.0, move || {
        panel().child(
            for_each(
                move || items.get(),
                |item| *item,
                move |key| {
                    counted.set(counted.get() + 1);
                    row(key)
                },
            )
            .direction(Direction::Column),
        )
    });
    (harness, set_items, builds)
}

/// The center of the row at `index`, in logical pixels.
fn row_center(index: usize) -> Point {
    Point {
        x: ROW.0 / 2.0,
        y: index as f32 * ROW.1 + ROW.1 / 2.0,
    }
}

/// Clicks the row at `index` and returns the id of the node it focused.
fn focused_row(harness: &mut Harness, index: usize) -> smudge_core::tree::WidgetId {
    harness.click(row_center(index));
    harness
        .app()
        .focused()
        .expect("the clicked row took the focus")
}

#[test]
fn appending_an_item_mounts_one_node_and_paints_only_it() {
    let (mut harness, set_items, builds) = list_app(vec![1, 2]);
    harness.frame();

    set_items.set(vec![1, 2, 3]);
    let frame = harness.frame();

    assert_eq!(
        frame.damage,
        vec![PixelRect {
            x: 0,
            y: 20,
            width: 40,
            height: 10,
        }],
        "the new row is the only thing the frame repaints"
    );
    let mut nodes = 0;
    harness.app().visit_nodes(|_, _, _| nodes += 1);
    assert_eq!(nodes, 5, "the root, the slot and three rows are mounted");
    assert_eq!(builds.get(), 3, "each key built its row once");
    harness.assert_matches_full_repaint();
}

#[test]
fn removing_the_middle_item_removes_only_that_node() {
    let (mut harness, set_items, builds) = list_app(vec![1, 2, 3]);
    harness.frame();

    let one = focused_row(&mut harness, 0);
    let two = focused_row(&mut harness, 1);
    let three = focused_row(&mut harness, 2);
    assert_ne!(one, two);
    assert_ne!(two, three);
    assert_eq!(builds.get(), 3);

    // Put the focus back on the row that is about to be removed.
    assert_eq!(focused_row(&mut harness, 1), two);

    set_items.set(vec![1, 3]);
    harness.frame();
    assert!(
        harness.app().focused().is_none(),
        "removing the focused row clears the focus"
    );

    // The surviving rows answer at their new positions with their old ids.
    assert_eq!(focused_row(&mut harness, 0), one);
    assert_eq!(focused_row(&mut harness, 1), three);
    assert_eq!(builds.get(), 3, "the rows that survived were not rebuilt");

    harness.assert_matches_full_repaint();
}

#[test]
fn reversing_the_list_keeps_all_ids_and_reorders_the_rows() {
    let (mut harness, set_items, builds) = list_app(vec![1, 2, 3]);
    harness.frame();

    let one = focused_row(&mut harness, 0);
    let two = focused_row(&mut harness, 1);
    let three = focused_row(&mut harness, 2);

    set_items.set(vec![3, 2, 1]);
    let frame = harness.frame();
    assert_eq!(
        frame.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        }],
        "the rows restack, so the whole list repaints"
    );

    // The rows answer at their new positions with their old ids.
    assert_eq!(focused_row(&mut harness, 0), three);
    assert_eq!(focused_row(&mut harness, 1), two);
    assert_eq!(focused_row(&mut harness, 2), one);
    assert_eq!(builds.get(), 3, "no row was rebuilt");

    let mut expected = Harness::new(100.0, 80.0, 1.0, || {
        panel().child(
            panel()
                .direction(Direction::Column)
                .child(row(3))
                .child(row(2))
                .child(row(1)),
        )
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "duplicate key")]
fn duplicate_keys_trip_the_debug_assertion() {
    let (mut harness, _set_items, _builds) = list_app(vec![1, 1]);
    harness.frame();
}

/// The element one layer of an overlapping pair mounts for its key: an
/// absolutely positioned colored panel over the whole stack.
fn layer(key: u64) -> Element<Panel> {
    panel()
        .absolute()
        .inset(Edges::all(px(0.0)))
        .width(px(40.0))
        .height(px(20.0))
        .background(row_color(key))
}

#[test]
fn reordering_overlapping_children_swaps_which_one_is_on_top() {
    let (items, set_items) = signal_local(vec![1u64, 2]);
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        panel().child(for_each(move || items.get(), |item| *item, layer))
    });
    harness.frame();

    // Row two is the last child, so it covers row one.
    let mut stacked = Harness::new(100.0, 80.0, 1.0, || {
        panel().child(panel().child(layer(1)).child(layer(2)))
    });
    stacked.frame();
    harness.assert_matches(&stacked);

    set_items.set(vec![2, 1]);
    let frame = harness.frame();
    assert_eq!(
        frame.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 40,
            height: 20,
        }],
        "the overlap repaints although no rectangle changed"
    );

    // Row one paints last now, and the screen shows it.
    let mut swapped = Harness::new(100.0, 80.0, 1.0, || {
        panel().child(panel().child(layer(2)).child(layer(1)))
    });
    swapped.frame();
    harness.assert_matches(&swapped);
}

#[test]
fn context_a_slot_s_build_provides_reaches_the_rows_it_mounts_later() {
    use smudge_core::element::show;
    use smudge_core::reactive::{provide_context, use_context};

    let inside = Rc::new(Cell::new(None));
    let outside = Rc::new(Cell::new(None));
    let (row_saw, sibling_saw) = (Rc::clone(&inside), Rc::clone(&outside));
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let row_saw = Rc::clone(&row_saw);
        let sibling_saw = Rc::clone(&sibling_saw);
        panel()
            .child(show(
                || true,
                move || {
                    provide_context(7u32);
                    let row_saw = Rc::clone(&row_saw);
                    for_each(
                        || vec![1u32],
                        |key| *key,
                        move |_| {
                            row_saw.set(use_context::<u32>());
                            panel()
                        },
                    )
                },
            ))
            .child(show(
                || true,
                move || {
                    sibling_saw.set(Some(use_context::<u32>()));
                    panel()
                },
            ))
    });
    harness.frame();

    assert_eq!(
        inside.get(),
        Some(7),
        "the row built later found the context"
    );
    assert_eq!(outside.get(), Some(None), "the sibling slot did not");
}

thread_local! {
    /// The hashes of [`CountedKey`] values since the last reset.
    static KEY_HASHES: Cell<u64> = const { Cell::new(0) };
    /// The clones of [`CountedKey`] values since the last reset.
    static KEY_CLONES: Cell<u64> = const { Cell::new(0) };
}

/// A key that counts how often it is hashed and cloned.
#[derive(Debug, PartialEq, Eq)]
struct CountedKey(u64);

impl Clone for CountedKey {
    fn clone(&self) -> Self {
        KEY_CLONES.with(|count| count.set(count.get() + 1));
        Self(self.0)
    }
}

impl std::hash::Hash for CountedKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        KEY_HASHES.with(|count| count.set(count.get() + 1));
        self.0.hash(state);
    }
}

#[test]
fn remount_before_the_first_frame_skips_hashing_discarded_row_keys() {
    let mut harness = Harness::new(100.0, 80.0, 1.0, || {
        for_each(|| vec![1, 2], |item| CountedKey(*item), |_| panel())
    });

    KEY_HASHES.set(0);
    harness.app().remount(panel);
    assert_eq!(KEY_HASHES.get(), 0);
}

#[test]
fn appending_to_a_long_list_hashes_and_clones_only_the_new_key() {
    let (items, set_items) = signal_local((0..2000u64).collect::<Vec<_>>());
    let builds = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&builds);
    let mut harness = Harness::new(100.0, 80.0, 1.0, move || {
        panel().child(for_each(
            move || items.get(),
            |item| CountedKey(*item),
            move |_| {
                counted.set(counted.get() + 1);
                panel().width(px(1.0)).height(px(1.0))
            },
        ))
    });
    harness.frame();
    builds.set(0);
    KEY_HASHES.with(|count| count.set(0));
    KEY_CLONES.with(|count| count.set(0));

    set_items.update(|items| items.push(2000));
    harness.frame();

    assert_eq!(builds.get(), 1, "only the appended row is built");
    let hashes = KEY_HASHES.with(Cell::get);
    let clones = KEY_CLONES.with(Cell::get);
    assert!(hashes <= 4, "an append hashed {hashes} keys");
    assert!(clones <= 2, "an append cloned {clones} keys");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_key_appended_back_while_its_row_fades_revives_that_row() {
    let (items, set_items) = signal_local(vec![0u64, 1]);
    let builds = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&builds);
    let mut harness = Harness::new(40.0, 200.0, 1.0, move || {
        panel().child(
            for_each(
                move || items.get(),
                |item| *item,
                move |key| {
                    counted.set(counted.get() + 1);
                    band(key).exit(Spring::SMOOTH)
                },
            )
            .direction(Direction::Column),
        )
    });
    harness.frame();

    set_items.set(vec![0]);
    harness.advance(Duration::from_millis(16));
    set_items.set(vec![0, 1]);
    harness.advance(Duration::from_millis(16));

    assert_eq!(
        builds.get(),
        2,
        "the fading row came back instead of a new one"
    );
    let mut nodes = 0;
    harness.app().visit_nodes(|_, _, _| nodes += 1);
    assert_eq!(nodes, 4, "the root, the slot and two rows are mounted");
}

/// One change to a keyed list.
#[derive(Clone, Debug)]
enum Edit {
    /// Adds a new key at the end.
    Append,
    /// Adds the same new key twice at the end, a duplicate among new keys.
    AppendTwice,
    /// Adds the key at the given index, wrapped to the list, at the end
    /// again, a duplicate of a shown key.
    AppendShown(usize),
    /// Adds the most recently removed key back at the end.
    Restore,
    /// Adds a new key before the given index, wrapped to the list.
    Insert(usize),
    /// Removes the key at the given index, wrapped to the list.
    Remove(usize),
    /// Moves the key at the first index to the second, both wrapped.
    Move(usize, usize),
}

/// The element a row of the property test mounts: a band colored by its key.
fn band(key: u64) -> Element<Panel> {
    let shade = (key * 37 % 256) as u8;
    panel()
        .width(px(40.0))
        .height(px(4.0))
        .background(Color::rgb(shade, 255 - shade, (key * 91 % 256) as u8))
}

/// A harness that shows `items` as a column of bands, which fade out when
/// `fade` is set.
fn bands(items: impl Fn() -> Vec<u64> + 'static, fade: bool) -> Harness {
    Harness::new(40.0, 200.0, 1.0, move || {
        panel().child(
            for_each(
                items,
                |item| *item,
                move |key| {
                    if fade {
                        band(key).exit(Spring::SMOOTH)
                    } else {
                        band(key)
                    }
                },
            )
            .direction(Direction::Column),
        )
    })
}

/// How often the property test draws an edit that duplicates a key. A debug
/// build asserts that keys are unique, so only a release build draws them.
const DUPLICATES: u32 = if cfg!(debug_assertions) { 0 } else { 1 };

proptest::proptest! {
    #[test]
    fn any_edit_sequence_shows_what_a_fresh_build_shows(
        edits in proptest::collection::vec(
            proptest::prop_oneof![
                3 => proptest::strategy::Just(Edit::Append),
                DUPLICATES => proptest::strategy::Just(Edit::AppendTwice),
                DUPLICATES => (0usize..64).prop_map(Edit::AppendShown),
                1 => proptest::strategy::Just(Edit::Restore),
                1 => (0usize..64).prop_map(Edit::Insert),
                1 => (0usize..64).prop_map(Edit::Remove),
                1 => (0usize..64, 0usize..64).prop_map(|(from, to)| Edit::Move(from, to)),
            ],
            1..24,
        ),
        frames in proptest::collection::vec(proptest::bool::ANY, 24),
        fade in proptest::bool::ANY,
    ) {
        let (items, set_items) = signal_local(Vec::<u64>::new());
        let mut harness = bands(move || items.get(), fade);
        harness.frame();
        let mut list = Vec::new();
        let mut removed = Vec::new();
        let mut next = 0u64;
        for (edit, show) in edits.into_iter().zip(frames) {
            match edit {
                Edit::Append => {
                    list.push(next);
                    next += 1;
                }
                Edit::AppendTwice => {
                    list.extend([next, next]);
                    next += 1;
                }
                Edit::AppendShown(at) if !list.is_empty() => {
                    list.push(list[at % list.len()]);
                }
                Edit::Restore => {
                    if let Some(key) = removed.pop()
                        && !list.contains(&key)
                    {
                        list.push(key);
                    }
                }
                Edit::Insert(at) => {
                    list.insert(at % (list.len() + 1), next);
                    next += 1;
                }
                Edit::Remove(at) if !list.is_empty() => {
                    removed.push(list.remove(at % list.len()));
                }
                Edit::Move(from, to) if !list.is_empty() => {
                    let key = list.remove(from % list.len());
                    list.insert(to % (list.len() + 1), key);
                }
                _ => {}
            }
            if show {
                set_items.set(list.clone());
                harness.advance(Duration::from_millis(16));
            }
        }
        set_items.set(list.clone());
        harness.frame();
        for _ in 0..600 {
            if !harness.app().is_animating() {
                break;
            }
            harness.advance(Duration::from_millis(16));
        }
        let mut fresh = bands(move || list.clone(), false);
        fresh.frame();
        harness.assert_matches(&fresh);
    }
}
