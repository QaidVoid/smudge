//! Drives a keyed virtual list with random input and edits, compares each
//! frame with a full repaint of the same content, and waits for the last one.

use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, Shadow, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{ListScroll, ScrollExt, scroll, virtual_list_keyed_with_scroll};

/// How many keys have a height of their own.
const KEYS: u64 = 600;

/// The most frames that one change takes until the app rests.
const FRAMES: usize = 6;

/// The scales the window can have.
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.625];

#[derive(Clone, Debug)]
enum Action {
    Wheel(f32),
    /// A wheel step in physical pixels.
    Pixels(i16),
    /// A new size and scale of the window.
    Window(Size, f32),
    Seek(f32),
    Append(u64),
    Insert(prop::sample::Index),
    Remove(prop::sample::Index),
    Rotate(usize),
    Resize(prop::sample::Index, f32),
    Header(f32),
    Viewport(f32),
    Hover(f32),
    Press(f32),
    Tab,
    ScrollAround(f32),
    ToggleHidden,
    ToggleFollow,
}

fn action() -> impl Strategy<Value = Action> {
    use Action::*;
    prop_oneof![
        6 => (-180i16..220).prop_map(|by| Wheel(by.into())),
        3 => (-1800i16..2200).prop_map(|by| Wheel(f32::from(by) / 10.0)),
        3 => (-180i16..220).prop_map(Pixels),
        1 => (-1500i16..2500).prop_map(|by| Wheel(by.into())),
        1 => (150.0f32..350.0, 200.0f32..350.0, prop::sample::select(SCALES.to_vec()))
            .prop_map(|(width, height, scale)| Window(Size::new(width, height), scale)),
        1 => prop::sample::select(vec![0.0f32, 0.33, 1.0]).prop_map(Seek),
        2 => (1u64..16).prop_map(Append),
        1 => any::<prop::sample::Index>().prop_map(Insert),
        1 => any::<prop::sample::Index>().prop_map(Remove),
        1 => (1usize..10).prop_map(Rotate),
        2 => (any::<prop::sample::Index>(), 20.0f32..110.0).prop_map(|(at, to)| Resize(at, to)),
        1 => (0.0f32..40.0).prop_map(Header),
        1 => (150.0f32..300.0).prop_map(Viewport),
        2 => (0.0f32..300.0).prop_map(Hover),
        1 => (0.0f32..300.0).prop_map(Press),
        1 => Just(Tab),
        1 => (0.0f32..60.0).prop_map(ScrollAround),
        1 => Just(ToggleHidden),
        1 => Just(ToggleFollow),
    ]
}

/// The state the actions change.
#[derive(Clone)]
struct Knobs {
    scale: RwSignal<f32>,
    items: RwSignal<Vec<u64>>,
    heights: Rc<[RwSignal<f32>]>,
    header: RwSignal<f32>,
    viewport: RwSignal<f32>,
    around: RwSignal<f32>,
    hidden: RwSignal<bool>,
    following: RwSignal<bool>,
    index: ListScroll,
}

/// A row whose shadow, clip, rounded border, text and corner mark reach over
/// or up to its edges.
fn row(key: u64, height: RwSignal<f32>) -> Element<Panel> {
    let corner = Edges {
        top: px(3.0),
        right: px(4.0),
        bottom: Length::Auto,
        left: Length::Auto,
    };
    let mark = panel().absolute().inset(corner).corner_radius(4.5);
    panel()
        .column()
        .height(move || px(height.get()))
        .border(1.0)
        .border_color(Color::rgb(51, 76, 204))
        .corner_radius(if key.is_multiple_of(3) { 6.0 } else { 0.0 })
        .shadows(Rc::<[Shadow]>::from([Shadow {
            offset: Point { x: 0.0, y: 2.0 },
            blur: if key.is_multiple_of(5) { 8.0 } else { 0.0 },
            spread: 0.0,
            color: Color::rgba(0, 0, 0, 140).into(),
        }]))
        .background(Color::rgb(230, 242 - (key % 5) as u8 * 25, 204))
        .clip(key.is_multiple_of(2))
        .focusable()
        .hover(|style| style.background(Color::rgb(255, 127, 51)))
        .focused(|style| style.border(2.0))
        .on_press(|| {})
        .child(label(format!("Row {key}")))
        .child(
            mark.width(px(9.0))
                .height(px(9.0))
                .background(Color::rgb(178, 0, 25)),
        )
}

/// The list between a header and a footer, in a scroll view when `nested`.
fn list(knobs: &Knobs, nested: bool) -> Element<Panel> {
    let Knobs {
        items,
        heights,
        header,
        viewport,
        around,
        hidden,
        following,
        index,
        ..
    } = knobs.clone();
    let rows = virtual_list_keyed_with_scroll(
        move || Rc::from(items.get()),
        |key: &u64| *key,
        40.0,
        move |key| row(*key, heights[*key as usize].clone()),
        None,
        &index,
    )
    .height(move || px(viewport.get()))
    .shrink(0.0)
    .follow_end(following)
    .hidden(move || hidden.get());
    let column = panel()
        .column()
        .child(
            panel()
                .shrink(0.0)
                .height(move || px(header.get()))
                .background(Color::rgb(127, 229, 127)),
        )
        .child(rows)
        .child(
            panel()
                .shrink(0.0)
                .height(px(120.0))
                .background(Color::rgb(127, 127, 229)),
        );
    let root = panel().column();
    if nested {
        root.child(scroll(column).height(px(300.0)).offset(around))
    } else {
        root.child(column)
    }
}

/// Runs frames until the app rests, before and after its animations, and
/// compares each with a full repaint.
fn settle(harness: &mut Harness) {
    for animated in [false, true] {
        if animated {
            harness.advance(Duration::from_millis(700));
            harness.assert_matches_full_repaint();
        }
        let mut frames = 0;
        while harness.woken() || harness.app().needs_frame() {
            assert!(frames < FRAMES, "the app still asks for frames");
            harness.frame();
            harness.assert_matches_full_repaint();
            frames += 1;
        }
    }
}

/// Checks that the rows in view touch, and that each is filled by its content.
fn check_rows(harness: &mut Harness) {
    let mut rows = Vec::<(Rect, Option<Rect>)>::new();
    let mut inside = None;
    harness.app().visit_nodes(|depth, name, rect| {
        if name.ends_with("MeasureRow") {
            inside = Some(depth + 1);
            rows.push((rect, None));
        } else if inside == Some(depth)
            && let Some((_, filled)) = rows.last_mut()
        {
            *filled = filled.or(Some(rect));
        }
    });
    rows.sort_by(|(one, _), (other, _)| one.y0.total_cmp(&other.y0));
    let same = |one: f32, other: f32| (one - other).abs() < 0.01;
    for &(row, filled) in &rows {
        let filled = filled.expect("a row has content");
        assert!(
            same(row.y0, filled.y0) && same(row.y1, filled.y1),
            "{filled:?} fills {row:?}"
        );
    }
    let shown = rows.iter().map(|(row, _)| row);
    let shown: Vec<_> = shown.filter(|row| row.y1 > 0.0 && row.y0 < 200.0).collect();
    for pair in shown.windows(2) {
        assert!(same(pair[0].y1, pair[1].y0), "{pair:?} touch");
    }
}

fn apply(action: Action, knobs: &Knobs, next: &mut u64, harness: &mut Harness) {
    let mut fresh = |wanted: u64| {
        let from = *next;
        *next = (from + wanted).min(KEYS);
        from..*next
    };
    let at = |y: f32| Point { x: 100.0, y };
    match action {
        Action::Wheel(down) => harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: down },
        }),
        Action::Pixels(down) => harness.event(InputEvent::Wheel {
            delta: Point {
                x: 0.0,
                y: f32::from(down) / knobs.scale.get(),
            },
        }),
        Action::Window(size, scale) => {
            knobs.scale.set(scale);
            harness.app().set_viewport(size, scale);
        }
        Action::Seek(share) => knobs.index.seek_fraction(share),
        Action::Append(count) => {
            for key in fresh(count) {
                knobs.items.update(|items| items.push(key));
                settle(harness);
            }
        }
        Action::Insert(place) => {
            let keys = fresh(1);
            knobs.items.update(|items| {
                let place = place.index(items.len() + 1);
                items.splice(place..place, keys);
            });
        }
        Action::Remove(place) => knobs.items.update(|items| {
            items.remove(place.index(items.len()));
        }),
        Action::Rotate(by) => knobs.items.update(|items| items.rotate_left(by)),
        Action::Resize(place, height) => {
            let first = place.index(knobs.heights.len() - 6);
            for signal in &knobs.heights[first..first + 6] {
                signal.set(height);
            }
        }
        Action::Header(height) => knobs.header.set(height),
        Action::Viewport(height) => knobs.viewport.set(height),
        Action::Hover(y) => harness.move_to(at(y)),
        Action::Press(y) => harness.click(at(y)),
        Action::Tab => harness.press_key(Key::Tab),
        Action::ScrollAround(offset) => knobs.around.set(offset),
        Action::ToggleHidden => knobs.hidden.update(|hidden| *hidden = !*hidden),
        Action::ToggleFollow => knobs.following.update(|following| *following = !*following),
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 12,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/virtual_list_pictures.txt"
        )))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_changing_list_draws_like_a_full_repaint_and_comes_to_rest(
        whole in any::<bool>(),
        nested in any::<bool>(),
        following in any::<bool>(),
        scale in prop::sample::select(SCALES.to_vec()),
        actions in prop::collection::vec(action(), 10..30),
    ) {
        TextSystem::bundled_only().install();
        let height = |key: u64| {
            let part = if whole { 0.0 } else { (key % 4) as f32 * 0.3 };
            RwSignal::new(24.0 + (key * 37 % 61) as f32 + part)
        };
        let mut next = 200;
        let knobs = Knobs {
            scale: RwSignal::new(scale),
            items: RwSignal::new((0..next).collect()),
            heights: (0..KEYS).map(height).collect(),
            header: RwSignal::new(10.0),
            viewport: RwSignal::new(260.0),
            around: RwSignal::new(0.0),
            hidden: RwSignal::new(false),
            following: RwSignal::new(following),
            index: ListScroll::new(),
        };
        let built = knobs.clone();
        let mut harness = Harness::new(320.0, 300.0, scale, move || list(&built, nested));
        settle(&mut harness);
        for action in actions {
            let action = match action {
                Action::Resize(place, height) if whole => Action::Resize(place, height.round()),
                action => action,
            };
            apply(action, &knobs, &mut next, &mut harness);
            settle(&mut harness);
            check_rows(&mut harness);
        }
    }
}
