//! What a screen reader opens and closes, in every widget that says whether it
//! is open.

use std::rc::Rc;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::SemanticsNode;
use smudge_core::tree::WidgetId;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{
    collapsible, color_picker, dropdown, menu, menu_bar, menu_item, submenu, tree_view,
};

/// A window with what `build` makes.
fn window<E: IntoElement>(build: impl FnOnce() -> E + 'static) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 300.0, 1.0, build);
    harness.settle();
    harness
}

/// The nodes that say whether they are open.
fn openers(harness: &mut Harness) -> Vec<SemanticsNode> {
    let mut nodes = harness.app().semantics_nodes();
    nodes.retain(|node| node.expanded.is_some());
    nodes
}

/// Has a reader open or close `id`, and returns whether the app did it and
/// whether it is open then.
fn set(harness: &mut Harness, id: WidgetId, open: bool) -> (bool, Option<bool>) {
    let done = harness.app().set_expanded(id, open);
    harness.settle();
    let node = harness.app().semantics_node(id);
    (done, node.and_then(|node| node.expanded))
}

#[test]
fn a_reader_opens_and_closes_every_widget_that_says_whether_it_is_open() {
    let choices = || ["Small", "Large"].map(String::from).to_vec();
    let items = || vec![menu_item("Quit", || {})];
    type Build = Box<dyn FnOnce() -> AnyElement>;
    let widgets: Vec<(&str, Build)> = vec![
        (
            "a dropdown",
            Box::new(move || dropdown(choices, RwSignal::new(0)).into_any()),
        ),
        ("a menu", Box::new(move || menu("File", items).into_any())),
        (
            "a menu of a bar",
            Box::new(move || menu_bar().menu("File", items).into_any()),
        ),
        (
            "a color picker",
            Box::new(|| color_picker(RwSignal::new(Color::BLACK)).into_any()),
        ),
        (
            "a collapsible",
            Box::new(|| {
                collapsible(RwSignal::new(false), label("More"), || label("Inside")).into_any()
            }),
        ),
    ];
    for (name, build) in widgets {
        let mut harness = window(move || panel().child(build()));
        let id = openers(&mut harness)[0].id;
        for open in [true, false, true] {
            assert_eq!(set(&mut harness, id, !open), (false, Some(!open)), "{name}");
            assert_eq!(set(&mut harness, id, open), (true, Some(open)), "{name}");
        }
    }
}

#[test]
fn a_reader_opens_a_branch_of_a_tree_without_picking_it() {
    let picked = Rc::new(std::cell::RefCell::new(None));
    let kept = Rc::clone(&picked);
    let mut harness = window(move || {
        let children = |node: &u32| {
            if *node == 1 {
                Rc::from([2])
            } else {
                Rc::from([])
            }
        };
        let tree = tree_view(
            || Rc::from([1_u32]),
            children,
            |node| *node,
            20.0,
            |node, _| label(node.to_string()),
        );
        kept.replace(Some(tree.selected()));
        tree
    });
    let branch = openers(&mut harness)[0].id;
    assert_eq!(set(&mut harness, branch, true), (true, Some(true)));
    assert_eq!(openers(&mut harness).len(), 2, "the child shows");
    assert_eq!(set(&mut harness, branch, false), (true, Some(false)));
    assert_eq!(openers(&mut harness).len(), 1);
    let picked = picked.take().expect("the tree is built");
    assert_eq!(picked.get(), None);
}

#[test]
fn a_reader_closes_an_open_submenu() {
    let mut harness = window(|| {
        menu("File", || {
            vec![submenu("Recent", || vec![menu_item("Map", || {})])]
        })
    });
    let file = openers(&mut harness)[0].id;
    assert_eq!(set(&mut harness, file, true), (true, Some(true)));
    let recent = |node: &SemanticsNode| node.label.as_deref() == Some("Recent");
    let recent = openers(&mut harness).into_iter().find(recent);
    let recent = recent.expect("the submenu shows").id;
    assert_eq!(set(&mut harness, recent, true), (true, Some(true)));
    assert_eq!(set(&mut harness, recent, false), (true, Some(false)));
    assert_eq!(set(&mut harness, file, false), (true, Some(false)));
}

#[test]
fn a_reader_opens_a_list_again_right_after_it_closed_it() {
    let choices = || ["Small", "Large"].map(String::from).to_vec();
    let mut harness = window(move || panel().child(dropdown(choices, RwSignal::new(0))));
    let id = openers(&mut harness)[0].id;
    for open in [true, false, true] {
        assert!(harness.app().set_expanded(id, open));
        assert!(!harness.app().set_expanded(id, open), "it is in this state");
    }
    harness.settle();
    let node = harness.app().semantics_node(id).expect("it shows");
    assert_eq!(node.expanded, Some(true));
}
