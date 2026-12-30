//! Whole-frame behavior of the tree view, driven through the headless
//! harness: picking and folding by press and by keys, the depth-first row
//! order, the rows a ten thousand node tree keeps mounted, the branches a
//! closed node never asks for, what a screen reader hears, and the one Tab
//! stop the tree takes.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use smudge_core::geometry::{Point, Size};
use smudge_core::input::{InputEvent, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::widget::panel;
use smudge_core::window;
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_input};

use smudge_widgets::tree_view;

/// The signals a tree's build stashed for the test to drive and read.
#[derive(Default)]
struct Handles {
    expanded: Option<RwSignal<HashSet<u64>>>,
    selected: Option<RwSignal<Option<u64>>>,
}

/// Where a build leaves the tree's signals.
type Stash = Rc<RefCell<Handles>>;

/// One node of the test tree.
#[derive(Clone)]
struct Node {
    id: u64,
    name: &'static str,
    children: Vec<Node>,
}

/// A small tree: two roots, one of them two deep.
fn model() -> Rc<[Node]> {
    Rc::from(vec![
        Node {
            id: 1,
            name: "Alpha",
            children: vec![
                Node {
                    id: 11,
                    name: "Alpha one",
                    children: vec![Node {
                        id: 111,
                        name: "Leaf",
                        children: Vec::new(),
                    }],
                },
                Node {
                    id: 12,
                    name: "Alpha two",
                    children: Vec::new(),
                },
            ],
        },
        Node {
            id: 2,
            name: "Beta",
            children: vec![Node {
                id: 21,
                name: "Beta one",
                children: Vec::new(),
            }],
        },
    ])
}

/// A window of 300 by 220 showing the tree of `model`, 200 pixels tall,
/// with its signals stashed and every ask for children counted in `asks`.
fn window(stash: &Stash, asks: Rc<Cell<u32>>, model: Rc<[Node]>) -> Harness {
    TextSystem::bundled_only().install();
    let stash = Rc::clone(stash);
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        let model = Rc::clone(&model);
        let asks = Rc::clone(&asks);
        let view = tree_view(
            move || Rc::clone(&model),
            move |node| {
                asks.set(asks.get() + 1);
                Rc::from(node.children.as_slice())
            },
            |node| node.id,
            24.0,
            |node, _depth| label(node.name),
        )
        .height(px(200.0));
        let mut handles = stash.borrow_mut();
        handles.expanded = Some(view.expanded());
        handles.selected = Some(view.selected());
        panel().align_items(Align::Start).child(view)
    });
    harness.frame();
    // The rows mount a frame after the viewport is known, so the window
    // settles before the test looks at it.
    harness.settle();
    harness
}

/// The expanded and selected signals the window's build stashed.
fn handles(stash: &Stash) -> Handles {
    stash.borrow().clone_shallow()
}

impl Handles {
    fn clone_shallow(&self) -> Handles {
        Handles {
            expanded: self.expanded.clone(),
            selected: self.selected.clone(),
        }
    }
}

/// The projected nodes with the tree item role, in paint order.
fn tree_items(harness: &mut Harness) -> Vec<SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::TreeItem)
        .collect()
}

/// The first name or value on `node` or its projected descendants, from the
/// flat projection `nodes`.
fn text_of(nodes: &[SemanticsNode], node: &SemanticsNode) -> Option<String> {
    node.label
        .clone()
        .or_else(|| node.value.clone())
        .or_else(|| {
            node.children.iter().find_map(|child| {
                nodes
                    .iter()
                    .find(|candidate| candidate.id == *child)
                    .and_then(|child| text_of(nodes, child))
            })
        })
}

/// The row names in the order the rows are painted.
fn row_names(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| node.role == Role::TreeItem)
        .map(|item| {
            text_of(&nodes, item).unwrap_or_else(|| panic!("the row of {:?} has a name", item.id))
        })
        .collect()
}

/// The tree item whose row is named `name`.
fn item_named(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| node.role == Role::TreeItem)
        .find(|item| text_of(&nodes, item).as_deref() == Some(name))
        .cloned()
        .unwrap_or_else(|| panic!("the window shows a row named {name:?}"))
}

/// The name of the row that holds the keyboard focus.
fn focused_row(harness: &mut Harness) -> Option<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .find(|node| node.role == Role::TreeItem && node.focused)
        .and_then(|item| text_of(&nodes, item))
}

/// The middle of `node`.
fn middle(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) / 2.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

/// Wheels the tree by `down` logical pixels, scrolling down when positive.
fn wheel(harness: &mut Harness, down: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: down },
    });
}

/// Clears the focus, as a press on the empty part of the window does.
fn clear_focus(harness: &mut Harness) {
    harness.click(Point { x: 290.0, y: 210.0 });
    harness.frame();
}

#[test]
fn a_press_picks_a_row_and_the_arrows_fold_the_tree() {
    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = window(&stash, Rc::new(Cell::new(0)), model());
    assert_eq!(row_names(&mut harness), vec!["Alpha", "Beta"]);

    let alpha = item_named(&mut harness, "Alpha");
    harness.click(middle(&alpha));
    harness.frame();
    let handles = handles(&stash);
    assert_eq!(
        handles.selected.unwrap().get(),
        Some(1),
        "a press picks the row"
    );
    assert_eq!(item_named(&mut harness, "Alpha").selected, Some(true));

    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(
        row_names(&mut harness),
        vec!["Alpha", "Alpha one", "Alpha two", "Beta"],
        "Right opens the picked row"
    );
    assert!(
        handles
            .expanded
            .as_ref()
            .unwrap()
            .with(|set| set.contains(&1))
    );

    // Right on an open row moves to its first child.
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Alpha one"),
        "Right on an open row moves to its first child"
    );

    // Left on a closed row moves back to its parent.
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Alpha"),
        "Left on a closed leaf moves to its parent"
    );

    // Left on an open row closes it.
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(
        row_names(&mut harness),
        vec!["Alpha", "Beta"],
        "Left closes"
    );
    assert!(
        !handles
            .expanded
            .as_ref()
            .unwrap()
            .with(|set| set.contains(&1))
    );
}

#[test]
fn the_rows_come_out_in_depth_first_order() {
    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = window(&stash, Rc::new(Cell::new(0)), model());
    let handles = handles(&stash);

    handles.expanded.as_ref().unwrap().update(|set| {
        set.insert(1);
        set.insert(2);
    });
    harness.settle();

    assert_eq!(
        row_names(&mut harness),
        vec!["Alpha", "Alpha one", "Alpha two", "Beta", "Beta one"],
        "a parent comes before its children, depth first"
    );
}

#[test]
fn a_closed_branch_never_asks_for_its_children() {
    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let asks = Rc::new(Cell::new(0));
    let mut harness = window(&stash, Rc::clone(&asks), model());
    let handles = handles(&stash);
    assert_eq!(asks.get(), 0, "a closed tree asks for no children");

    handles.expanded.as_ref().unwrap().update(|set| {
        set.insert(1);
    });
    harness.settle();
    assert_eq!(asks.get(), 1, "opening Alpha asks for Alpha's children");

    handles.expanded.as_ref().unwrap().update(|set| {
        set.insert(2);
    });
    harness.settle();
    assert_eq!(
        asks.get(),
        3,
        "the walk asks every open branch again, Alpha's and Beta's"
    );

    handles.expanded.as_ref().unwrap().update(|set| {
        set.remove(&1);
    });
    harness.settle();
    assert_eq!(
        asks.get(),
        4,
        "closing Alpha asks for Beta's children only, never Alpha's"
    );

    let beta = item_named(&mut harness, "Beta");
    harness.click(middle(&beta));
    harness.frame();
    assert_eq!(
        asks.get(),
        4,
        "a pick re-flattens nothing, so it asks for no children"
    );
}

#[test]
fn the_projection_reports_place_and_state() {
    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = window(&stash, Rc::new(Cell::new(0)), model());
    let handles = handles(&stash);
    handles.expanded.as_ref().unwrap().update(|set| {
        set.insert(1);
    });
    harness.settle();

    let expected = [
        ("Alpha", 1, 0, 2, Some(true)),
        ("Alpha one", 2, 0, 2, Some(false)),
        ("Alpha two", 2, 1, 2, Some(false)),
        ("Beta", 1, 1, 2, Some(false)),
    ];
    let items = tree_items(&mut harness);
    for (item, (name, level, position, set_size, expanded)) in items.iter().zip(expected) {
        let name_shown = text_of(&harness.app().semantics_nodes(), item);
        assert_eq!(name_shown.as_deref(), Some(name), "the row order holds");
        assert_eq!(item.level, Some(level), "{name} sits at level {level}");
        assert_eq!(item.position, Some(position), "{name} sits at {position}");
        assert_eq!(
            item.set_size,
            Some(set_size),
            "{name} has {set_size} siblings"
        );
        assert_eq!(item.expanded, expanded, "{name} reports its fold state");
    }

    let tree = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Tree)
        .expect("the window shows a tree");
    assert_eq!(
        tree.set_size,
        Some(4),
        "the tree reports the rows the whole tree shows, folded ones included"
    );

    let alpha = item_named(&mut harness, "Alpha");
    harness.click(middle(&alpha));
    harness.frame();
    assert_eq!(item_named(&mut harness, "Alpha").selected, Some(true));
    assert_eq!(
        item_named(&mut harness, "Beta").selected,
        Some(false),
        "the unpicked rows report unpicked"
    );
    assert_eq!(handles.selected.unwrap().get(), Some(1));
}

#[test]
fn the_tree_takes_one_tab_stop() {
    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = window(&stash, Rc::new(Cell::new(0)), model());

    harness.press_key(Key::Tab);
    harness.frame();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Alpha"),
        "Tab enters the tree at its first row"
    );

    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Beta"),
        "Down moves along the mounted rows"
    );

    harness.press_key(Key::Home);
    harness.settle();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Alpha"),
        "Home goes back to the first row"
    );

    // With a pick, Tab re-enters at the picked row.
    let beta = item_named(&mut harness, "Beta");
    harness.click(middle(&beta));
    harness.frame();
    clear_focus(&mut harness);
    assert_eq!(focused_row(&mut harness), None);
    harness.press_key(Key::Tab);
    harness.frame();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Beta"),
        "Tab re-enters at the picked row"
    );
}

/// Ten thousand nodes: five thousand roots, one child each, every row 20
/// pixels tall.
fn big_model() -> Rc<[Node]> {
    Rc::from(
        (0..5_000u64)
            .map(|index| Node {
                id: index,
                name: "",
                children: vec![Node {
                    id: 5_000 + index,
                    name: "",
                    children: Vec::new(),
                }],
            })
            .collect::<Vec<_>>(),
    )
}

/// A window of 300 by 220 showing the ten thousand node tree, whose rows
/// are 20 pixels tall, in a 200 pixel viewport.
fn big_window(stash: &Stash) -> Harness {
    TextSystem::bundled_only().install();
    let stash = Rc::clone(stash);
    let model = big_model();
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        let model = Rc::clone(&model);
        let view = tree_view(
            move || Rc::clone(&model),
            |node| Rc::from(node.children.as_slice()),
            |node| node.id,
            24.0,
            |node, _depth| {
                panel()
                    .height(px(24.0))
                    .child(label(format!("Node {}", node.id)))
            },
        )
        .height(px(240.0));
        stash.borrow_mut().expanded = Some(view.expanded());
        panel().child(view)
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn ten_thousand_nodes_keep_a_window_of_rows_mounted() {
    // Every row is 24 pixels tall and the viewport is 240, so ten rows are
    // visible and the row that begins at the viewport's bottom edge makes
    // eleven; the overscan adds four on each side: nineteen at most.
    const MOUNTED_BOUND: usize = 19;

    let stash: Stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = big_window(&stash);

    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the top mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert_eq!(names.first().map(String::as_str), Some("Node 0"));

    // The tree reports the five thousand rows it shows, folded children
    // included in neither count nor mount.
    let tree = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Tree)
        .expect("the window shows a tree");
    assert_eq!(
        tree.set_size,
        Some(5_000),
        "the tree reports the rows it shows"
    );

    wheel(&mut harness, 60_000.0);
    harness.settle();
    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the middle mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert_eq!(
        names.first().map(String::as_str),
        Some("Node 2496"),
        "the overscan reaches four rows above the viewport"
    );
    assert!(
        names.iter().any(|name| name == "Node 2500"),
        "the middle of the tree is on screen"
    );

    wheel(&mut harness, 1_000_000.0);
    harness.settle();
    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the bottom mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert_eq!(
        names.last().map(String::as_str),
        Some("Node 4999"),
        "the end of the tree is on screen"
    );
}

#[test]
fn rtl_tree_arrows_enter_and_leave_a_branch() {
    let stash = Rc::new(RefCell::new(Handles::default()));
    let mut harness = window(&stash, Rc::new(Cell::new(0)), model());
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    harness.press_key(Key::Tab);
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Alpha"));
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(item_named(&mut harness, "Alpha").expanded, Some(true));
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Alpha one"));
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Alpha"));
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Alpha", "Beta"]);
}

#[test]
fn a_prebuilt_tree_mounts_its_rows_and_unfolds() {
    TextSystem::bundled_only().install();
    let roots = RwSignal::new(model());
    let asks = Rc::new(Cell::new(0));
    let captured = Rc::new(());
    let retained = Rc::downgrade(&captured);
    let view = tree_view(
        {
            let roots = roots.clone();
            move || roots.get()
        },
        {
            let asks = Rc::clone(&asks);
            move |node: &Node| {
                asks.set(asks.get() + 1);
                Rc::from(node.children.as_slice())
            }
        },
        |node| node.id,
        24.0,
        move |node, _| {
            let _ = &captured;
            label(node.name)
        },
    )
    .height(px(200.0));
    let expanded = view.expanded();
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || view);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Alpha", "Beta"]);
    assert_eq!(asks.get(), 0);

    expanded.set(HashSet::from([1]));
    harness.settle();
    assert_eq!(
        row_names(&mut harness),
        ["Alpha", "Alpha one", "Alpha two", "Beta"]
    );
    assert_eq!(asks.get(), 1);

    expanded.set(HashSet::new());
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Alpha", "Beta"]);

    roots.set(Rc::from(&model()[1..]));
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Beta"]);

    drop(harness);
    assert!(retained.upgrade().is_none());
}

#[test]
fn a_prebuilt_tree_reads_its_roots_inside_the_app_that_mounts_it() {
    TextSystem::bundled_only().install();
    let captured = Rc::new(());
    let retained = Rc::downgrade(&captured);
    let view = tree_view(
        move || {
            let _ = &captured;
            Rc::from(&model()[..window::scale() as usize - 1])
        },
        |node: &Node| Rc::from(node.children.as_slice()),
        |node| node.id,
        24.0,
        |node, _| label(node.name),
    )
    .height(px(200.0));
    let mut harness = Harness::new(300.0, 220.0, 2.0, move || view);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Alpha"]);
    harness.app().set_viewport(Size::new(300.0, 220.0), 3.0);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Alpha", "Beta"]);

    drop(harness);
    assert!(retained.upgrade().is_none());
}

/// Two trees over [`model`] under a text field, with the first two rows of
/// each open, and the signals the tests drive.
struct BesideInput {
    harness: Harness,
    typed: RwSignal<String>,
    expanded: [RwSignal<HashSet<u64>>; 2],
}

fn trees_beside_an_input() -> BesideInput {
    TextSystem::bundled_only().install();
    let typed = RwSignal::new(String::new());
    let trees = [0, 1].map(|_| {
        let roots = model();
        tree_view(
            move || Rc::clone(&roots),
            |node: &Node| Rc::from(node.children.as_slice()),
            |node| node.id,
            24.0,
            |node, _| label(node.name),
        )
        .height(px(160.0))
        .width(px(300.0))
    });
    let expanded = [0, 1].map(|index: usize| trees[index].expanded());
    for open in &expanded {
        open.set(HashSet::from([1, 11]));
    }
    let input = typed.clone();
    let mut harness = Harness::new(300.0, 360.0, 1.0, move || {
        panel()
            .column()
            .child(text_input(input).height(px(40.0)).width(px(300.0)))
            .children(trees)
    });
    harness.settle();
    BesideInput {
        harness,
        typed,
        expanded,
    }
}

/// Where the text field of [`trees_beside_an_input`] sits.
const INPUT: Point = Point { x: 150.0, y: 20.0 };

/// The rows named `name`, one per tree.
fn items_named(harness: &mut Harness, name: &str) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| {
            node.role == Role::TreeItem && text_of(&nodes, node).as_deref() == Some(name)
        })
        .cloned()
        .collect()
}

#[test]
fn a_remounted_tree_row_leaves_the_focus_in_an_input() {
    let BesideInput {
        mut harness,
        typed,
        expanded,
    } = trees_beside_an_input();
    for tree in [0, 1] {
        let child = middle(&items_named(&mut harness, "Leaf")[tree]);
        harness.click(child);
        harness.settle();
        assert_eq!(focused_row(&mut harness).as_deref(), Some("Leaf"));
    }
    harness.click(INPUT);
    harness.settle();

    for _ in 0..2 {
        for open in &expanded {
            open.set(HashSet::new());
        }
        harness.settle();
        assert!(items_named(&mut harness, "Leaf").is_empty());
        for open in &expanded {
            open.set(HashSet::from([1, 11]));
        }
        harness.settle();
        assert_eq!(items_named(&mut harness, "Leaf").len(), 2);
        assert_eq!(focused_row(&mut harness), None);
        harness.type_text("a");
        harness.settle();
    }
    assert_eq!(typed.get(), "aa");

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Leaf"));
}

#[test]
fn a_remounted_tree_row_does_not_take_the_focus_it_lost() {
    let BesideInput {
        mut harness,
        expanded,
        ..
    } = trees_beside_an_input();
    let child = middle(&items_named(&mut harness, "Leaf")[0]);
    harness.click(child);
    harness.settle();
    expanded[0].set(HashSet::from([1]));
    harness.settle();
    expanded[0].set(HashSet::from([1, 11]));
    harness.settle();
    assert_eq!(focused_row(&mut harness), None);
}

#[test]
fn moving_the_focus_cancels_a_queued_tree_move() {
    let BesideInput {
        mut harness, typed, ..
    } = trees_beside_an_input();
    for tree in [0, 1] {
        let child = middle(&items_named(&mut harness, "Leaf")[tree]);
        harness.click(child);
        harness.settle();
        harness.press_key(Key::ArrowLeft);
        harness.click(INPUT);
        harness.settle();
        assert_eq!(focused_row(&mut harness), None);
        typed.set(String::new());
        harness.settle();
        harness.type_text("a");
        assert_eq!(typed.get(), "a");

        harness.click(child);
        harness.settle();
        harness.press_key(Key::ArrowLeft);
        harness.click(child);
        harness.settle();
        assert_eq!(focused_row(&mut harness).as_deref(), Some("Leaf"));

        harness.press_key(Key::ArrowLeft);
        harness.settle();
        assert_eq!(focused_row(&mut harness).as_deref(), Some("Alpha one"));
    }
}

/// A leaf or a branch of the trees whose shape the tests edit.
fn node(id: u64, name: &'static str, children: Vec<Node>) -> Node {
    Node { id, name, children }
}

/// A tree over `roots` with every branch in `open` unfolded, 160 pixels
/// tall under a text field, and how many rows it built.
fn editable_tree(
    roots: &RwSignal<Rc<[Node]>>,
    open: &[u64],
) -> (Harness, RwSignal<HashSet<u64>>, Rc<Cell<usize>>) {
    TextSystem::bundled_only().install();
    let builds = Rc::new(Cell::new(0));
    let view = tree_view(
        {
            let roots = roots.clone();
            move || roots.get()
        },
        |node| Rc::from(node.children.as_slice()),
        |node| node.id,
        24.0,
        {
            let builds = Rc::clone(&builds);
            move |node, _| {
                builds.set(builds.get() + 1);
                panel()
                    .height(px(24.0))
                    .child(label(format!("{} {}", node.name, node.id)))
            }
        },
    )
    .height(px(160.0))
    .width(px(300.0));
    let expanded = view.expanded();
    expanded.set(open.iter().copied().collect());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel()
            .column()
            .child(
                text_input(RwSignal::new(String::new()))
                    .height(px(40.0))
                    .width(px(300.0)),
            )
            .child(view)
    });
    harness.settle();
    (harness, expanded, builds)
}

fn click_row(harness: &mut Harness, name: &str) {
    let point = middle(&item_named(harness, name));
    harness.click(point);
    harness.settle();
    assert_eq!(focused_row(harness).as_deref(), Some(name));
}

#[test]
fn the_backward_arrow_follows_a_row_to_its_current_parent() {
    let child = || node(3, "Child", Vec::new());
    let roots: RwSignal<Rc<[Node]>> = RwSignal::new(Rc::from([
        node(1, "Branch", vec![child()]),
        node(2, "Branch", Vec::new()),
    ]));
    let (mut harness, _, builds) = editable_tree(&roots, &[1, 2]);
    click_row(&mut harness, "Child 3");
    roots.set(Rc::from([
        node(1, "Branch", Vec::new()),
        node(2, "Branch", vec![child()]),
    ]));
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Branch 1", "Branch 2", "Child 3"]);
    assert_eq!(builds.get(), 3, "every row stays mounted");

    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Branch 2"));
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Branch 1", "Branch 2"]);
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Branch 2"));
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Branch 2"));

    harness.press_key(Key::ArrowRight);
    harness.settle();
    click_row(&mut harness, "Child 3");
    roots.set(Rc::from([
        node(1, "Branch", Vec::new()),
        node(2, "Branch", Vec::new()),
        child(),
    ]));
    harness.settle();
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(
        focused_row(&mut harness).as_deref(),
        Some("Child 3"),
        "a row that became a root has no parent to go to"
    );
}

#[test]
fn the_arrows_reach_a_parent_outside_the_mounted_rows() {
    for (count, direction) in [
        (1_000, WritingDirection::LeftToRight),
        (1_000, WritingDirection::RightToLeft),
        (100_000, WritingDirection::LeftToRight),
    ] {
        let (backward, forward) = match direction {
            WritingDirection::LeftToRight => (Key::ArrowLeft, Key::ArrowRight),
            WritingDirection::RightToLeft => (Key::ArrowRight, Key::ArrowLeft),
        };
        let children = (1..=count).map(|id| node(id, "Child", Vec::new()));
        let roots = RwSignal::new(Rc::from([node(0, "Root", children.collect())]));
        let (mut harness, _, builds) = editable_tree(&roots, &[0]);
        harness.app().set_writing_direction(direction);
        harness.settle();
        let last = format!("Child {count}");
        let to_end = |harness: &mut Harness| {
            harness.move_to(Point { x: 150.0, y: 120.0 });
            wheel(harness, 24.0 * count as f32);
            harness.settle();
            click_row(harness, &last);
            assert!(!row_names(harness).contains(&"Root 0".to_owned()));
        };

        to_end(&mut harness);
        builds.set(0);
        harness.press_key(backward.clone());
        let frames = harness.settle();
        assert!(frames <= 3, "{frames} frames to settle");
        assert_eq!(focused_row(&mut harness).as_deref(), Some("Root 0"));
        let root = item_named(&mut harness, "Root 0").bounds;
        assert!(root.y0 >= 40.0 && root.y1 <= 200.0, "in view at {root:?}");
        assert!(
            builds.get() <= 17,
            "no row in between mounts, {} were built",
            builds.get()
        );
        harness.press_key(forward);
        harness.settle();
        assert_eq!(focused_row(&mut harness).as_deref(), Some("Child 1"));

        to_end(&mut harness);
        harness.press_key(backward);
        harness.click(INPUT);
        harness.settle();
        assert_eq!(focused_row(&mut harness), None);
        assert!(
            row_names(&mut harness).contains(&last),
            "a canceled move does not scroll"
        );
        wheel(&mut harness, 0.0);
        harness.move_to(Point { x: 150.0, y: 120.0 });
        wheel(&mut harness, -24.0 * count as f32);
        harness.settle();
        assert!(row_names(&mut harness).contains(&"Root 0".to_owned()));
        assert_eq!(focused_row(&mut harness), None);
    }
}

#[test]
fn a_tree_move_ends_when_its_destination_goes() {
    let tree = |with_parent: bool| -> Rc<[Node]> {
        let child = node(3, "Child", Vec::new());
        Rc::from([if with_parent {
            node(1, "Root", vec![node(2, "Parent", vec![child])])
        } else {
            node(1, "Root", vec![child])
        }])
    };
    let roots = RwSignal::new(tree(true));
    let (mut harness, expanded, _) = editable_tree(&roots, &[1, 2]);

    click_row(&mut harness, "Child 3");
    harness.press_key(Key::ArrowLeft);
    roots.set(tree(false));
    harness.settle();
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Child 3"));
    roots.set(tree(true));
    harness.settle();
    assert_eq!(row_names(&mut harness).len(), 3);
    assert_eq!(focused_row(&mut harness).as_deref(), Some("Child 3"));

    harness.press_key(Key::ArrowLeft);
    expanded.set(HashSet::from([2]));
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Root 1"]);
    expanded.set(HashSet::from([1, 2]));
    harness.settle();
    assert_eq!(row_names(&mut harness).len(), 3);
    assert_eq!(focused_row(&mut harness), None);
}

#[test]
fn tab_enters_a_scrolled_tree_at_the_first_row_that_shows() {
    let stash = Stash::default();
    let mut harness = big_window(&stash);
    harness.move_to(Point { x: 100.0, y: 100.0 });
    wheel(&mut harness, 20.0 * 50.0);
    harness.settle();
    let top = tree_items(&mut harness)
        .into_iter()
        .filter(|row| row.bounds.y1 > 0.0)
        .map(|row| row.bounds.y0)
        .fold(f32::INFINITY, f32::min);
    harness.press_key(Key::Tab);
    harness.settle();
    let row = tree_items(&mut harness)
        .into_iter()
        .find(|row| row.focused)
        .expect("a row has the focus");
    assert_eq!(row.bounds.y0, top, "the tree does not scroll");
}

#[test]
fn enter_and_a_double_click_open_a_row_and_the_arrows_pick() {
    TextSystem::bundled_only().install();
    let opened = RwSignal::new(Vec::new());
    let picked: Rc<RefCell<Option<RwSignal<Option<u64>>>>> = Rc::default();
    let (opens, stash) = (opened.clone(), Rc::clone(&picked));
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        let opens = opens.clone();
        let view = tree_view(
            model,
            |node| Rc::from(node.children.as_slice()),
            |node| node.id,
            24.0,
            |node, _| label(node.name),
        )
        .on_activate(move |key| opens.update(|all| all.push(*key)))
        .height(px(200.0));
        stash.replace(Some(view.selected()));
        panel().align_items(Align::Start).child(view)
    });
    harness.settle();
    let picked = picked.borrow().clone().expect("the tree was built");

    harness.press_key(Key::Tab);
    for (key, row) in [
        (Key::ArrowDown, 2),
        (Key::ArrowUp, 1),
        (Key::ArrowRight, 1),
        (Key::ArrowRight, 11),
        (Key::ArrowLeft, 1),
    ] {
        harness.press_key(key);
        harness.settle();
        assert_eq!(picked.get(), Some(row));
    }
    harness.press_key(Key::Space);
    assert_eq!(opened.get(), [] as [u64; 0]);
    harness.press_key(Key::Enter);
    assert_eq!(opened.get(), [1]);

    let beta = middle(&item_named(&mut harness, "Beta"));
    harness.click(beta);
    assert_eq!((opened.get(), picked.get()), (vec![1], Some(2)));
    harness.click(beta);
    assert_eq!(opened.get(), [1, 2]);
    harness.press("text:Alpha").expect("a row takes a press");
    assert_eq!((opened.get(), picked.get()), (vec![1, 2], Some(1)));
}
