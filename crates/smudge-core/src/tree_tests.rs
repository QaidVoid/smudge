use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::geometry::{Color, Rect, Size};
use crate::paint::PaintOp;
use crate::reactive::{self, Owner, RenderEffect, prelude::*};
use crate::style::{Edges, Length, Position, Style, WritingDirection};
use crate::tree::{Dirty, PaintedBounds, WidgetId, WidgetTree};
use crate::widget::{PaintCx, Widget};

/// A widget with no behavior, for filling tree nodes.
struct Empty;

impl Widget for Empty {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// A widget with state, for checking that the tree hands back the widget it
/// stores.
struct Counter(u32);

impl Widget for Counter {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// Clears a node's dirty state, as a frame does once it has laid out and
/// painted the node.
fn clean(tree: &mut WidgetTree, id: WidgetId) {
    tree.nodes[id].dirty = Dirty::Clean;
    tree.paint_queue.clear();
    tree.layout_dirty = false;
}

#[test]
fn removing_an_absolute_child_keeps_its_parent_in_the_layout_tree() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut spacer = Style::default();
    spacer.layout.width = Length::px(15.0);
    let _spacer = tree.insert(Some(root), Box::new(Empty), spacer);
    let holder = tree.insert(Some(root), Box::new(Empty), Style::default());
    let mut absolute = Style::default();
    absolute.layout.position = Position::Absolute;
    absolute.layout.inset = Edges {
        top: Length::px(2.0),
        right: Length::Auto,
        bottom: Length::Auto,
        left: Length::px(3.0),
    }
    .into();
    let child = tree.insert(Some(holder), Box::new(Empty), absolute);

    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    assert!(tree.layout(viewport));
    assert_eq!(
        tree.rect(holder).map(|rect| rect.x0),
        Some(15.0),
        "the empty holder sits after the spacer in the row"
    );

    tree.remove(child);
    assert!(tree.layout(viewport));
    tree.debug_assert_consistent();
    assert_eq!(
        tree.rect(holder).map(|rect| rect.x0),
        Some(15.0),
        "the holder's layout node stays reachable, so the pass still \
         positions it"
    );
}

#[test]
fn removing_an_absolute_child_keeps_its_parent_right_aligned() {
    let mut tree = WidgetTree::new();
    tree.set_writing_direction(WritingDirection::RightToLeft);
    let parent = tree.insert(None, Box::new(Empty), Style::default());
    let mut flow_style = Style::default();
    flow_style.layout.width = Length::px(20.0);
    let flow = tree.insert(Some(parent), Box::new(Empty), flow_style);
    let mut absolute_style = Style::default();
    absolute_style.layout.position = Position::Absolute;
    absolute_style.layout.width = Length::px(10.0);
    absolute_style
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(4.0);
    let absolute = tree.insert(Some(parent), Box::new(Empty), absolute_style);
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };

    assert!(tree.layout(viewport));
    let original = tree.rect(flow).unwrap();
    assert_eq!(original.x0, 80.0);
    tree.remove(absolute);
    assert!(tree.layout(viewport));
    assert_eq!(tree.rect(flow).unwrap(), original);
    tree.debug_assert_consistent();
}

#[test]
fn an_absolute_child_moves_into_its_new_containing_block() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut holder = Style::default();
    holder.layout.width = Length::px(20.0);
    let first = tree.insert(Some(root), Box::new(Empty), holder.clone());
    let second = tree.insert(Some(root), Box::new(Empty), holder);
    let mut absolute = Style::default();
    absolute.layout.position = Position::Absolute;
    absolute
        .layout
        .inset
        .make_physical(crate::style::WritingDirection::LeftToRight)
        .left = Length::px(3.0);
    absolute.layout.width = Length::px(4.0);
    let child = tree.insert(Some(first), Box::new(Empty), absolute);

    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    assert!(tree.layout(viewport));
    assert_eq!(tree.rect(child).map(|rect| rect.x0), Some(3.0));

    tree.move_subtree(child, second, 0);
    assert!(tree.layout(viewport));
    assert_eq!(tree.rect(child).map(|rect| rect.x0), Some(23.0));
    tree.remove(child);
    assert!(tree.layout(viewport));
    assert_eq!(tree.rect(second).map(|rect| rect.x0), Some(20.0));
    tree.debug_assert_consistent();
}

#[test]
fn moving_within_a_parent_uses_the_final_child_index() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut style = Style::default();
    style.layout.width = Length::px(10.0);
    let first = tree.insert(Some(root), Box::new(Empty), style.clone());
    let second = tree.insert(Some(root), Box::new(Empty), style.clone());
    let third = tree.insert(Some(root), Box::new(Empty), style);
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    tree.layout(viewport);

    tree.move_subtree(first, root, 2);
    tree.layout(viewport);
    assert_eq!(tree.rect(second).map(|rect| rect.x0), Some(0.0));
    assert_eq!(tree.rect(third).map(|rect| rect.x0), Some(10.0));
    assert_eq!(tree.rect(first).map(|rect| rect.x0), Some(20.0));

    tree.move_subtree(first, root, 0);
    tree.layout(viewport);
    assert_eq!(tree.rect(first).map(|rect| rect.x0), Some(0.0));
    assert_eq!(tree.rect(second).map(|rect| rect.x0), Some(10.0));
    assert_eq!(tree.rect(third).map(|rect| rect.x0), Some(20.0));
    tree.debug_assert_consistent();
}

#[test]
fn invalid_moves_leave_the_layout_unchanged() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut style = Style::default();
    style.layout.width = Length::px(10.0);
    let first = tree.insert(Some(root), Box::new(Empty), style.clone());
    let second = tree.insert(Some(root), Box::new(Empty), style.clone());
    let stale = tree.insert(Some(root), Box::new(Empty), style);
    tree.remove(stale);
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    tree.layout(viewport);
    let before = [root, first, second].map(|id| tree.rect(id));

    for (child, parent, index) in [
        (root, first, 0),
        (first, first, 0),
        (first, root, 2),
        (first, stale, 0),
        (stale, root, 0),
        (first, root, 0),
    ] {
        tree.move_subtree(child, parent, index);
        tree.layout(viewport);
        assert_eq!([root, first, second].map(|id| tree.rect(id)), before);
        tree.debug_assert_consistent();
    }
}

#[test]
fn removing_a_subtree_removes_every_descendant() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let middle = tree.insert(Some(root), Box::new(Empty), Style::default());
    let leaf = tree.insert(Some(middle), Box::new(Empty), Style::default());
    tree.debug_assert_consistent();

    tree.remove(middle);

    assert!(tree.style(middle).is_none(), "the removed node is gone");
    assert!(tree.style(leaf).is_none(), "its descendant is gone too");
    assert!(tree.style(root).is_some(), "the parent survives");
    assert!(
        tree.nodes[root].children.is_empty(),
        "the parent no longer lists the subtree"
    );
    tree.debug_assert_consistent();

    tree.remove(middle);
    assert!(
        tree.style(root).is_some(),
        "removing a stale id does nothing"
    );
}

#[test]
fn removing_a_node_runs_its_owner_cleanup() {
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Empty), Style::default());

    let cleaned = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cleaned);
    tree.owner(id).expect("the node is live").with(|| {
        Owner::on_cleanup(move || flag.store(true, Ordering::Relaxed));
    });
    assert!(!cleaned.load(Ordering::Relaxed));

    tree.remove(id);

    assert!(
        cleaned.load(Ordering::Relaxed),
        "removal cleans the node's owner up"
    );
}

#[test]
fn removing_a_node_stops_its_effects() {
    reactive::init();
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Empty), Style::default());

    let (value, set_value) = signal_local(0u32);
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);
    tree.owner(id).expect("the node is live").with(|| {
        RenderEffect::new(move || {
            value.get();
            counter.set(counter.get() + 1);
        });
    });
    assert_eq!(runs.get(), 1, "a render effect runs when it is created");

    set_value.set(1);
    reactive::flush();
    assert_eq!(
        runs.get(),
        2,
        "a write reaches the effect at the next flush"
    );

    tree.remove(id);
    set_value.set(2);
    reactive::flush();
    assert_eq!(
        runs.get(),
        2,
        "removal cleans the owner up, which stops the effect"
    );
}

#[test]
fn removing_a_painted_node_damages_its_painted_bounds() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let child = tree.insert(Some(root), Box::new(Empty), Style::default());

    let bounds = Rect::new(4.0, 8.0, 24.0, 18.0);
    let clip = Rect::new(0.0, 0.0, 40.0, 30.0);
    let painted = PaintedBounds {
        bounds,
        inner: Rect::default(),
        inside: bounds,
        plane: 0,
        clip,
        shift: crate::paint::Shift::default(),
        canvas: super::picture::Canvas::WINDOW,
    };
    tree.nodes[child].painted = Some(painted);

    tree.remove(child);

    assert_eq!(
        tree.pending_damage,
        vec![(painted, 0)],
        "the area the node painted last frame needs a repaint"
    );
}

#[test]
fn an_unchanged_paint_value_leaves_the_node_clean() {
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Empty), Style::default());
    clean(&mut tree, id);

    tree.apply_paint(id, |_| {});

    assert_eq!(tree.nodes[id].dirty, Dirty::Clean);
    assert!(!tree.layout_dirty, "a paint change never needs layout");
    assert!(tree.paint_queue.is_empty(), "a clean node is not queued");

    tree.apply_paint(id, |paint| paint.background = Some(Color::BLACK.into()));

    assert_eq!(tree.nodes[id].dirty, Dirty::Paint);
    assert!(!tree.layout_dirty);
    assert_eq!(tree.paint_queue, vec![id]);
    assert_eq!(
        tree.style(id).expect("the node is live").paint.background,
        Some(Color::BLACK.into())
    );
}

#[test]
fn a_changed_layout_value_marks_the_node_for_layout() {
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Empty), Style::default());
    clean(&mut tree, id);

    tree.apply_layout(id, |_| {});

    assert_eq!(tree.nodes[id].dirty, Dirty::Clean);
    assert!(!tree.layout_dirty);

    tree.apply_layout(id, |layout| layout.width = Length::px(40.0));

    assert_eq!(tree.nodes[id].dirty, Dirty::Layout);
    assert!(tree.layout_dirty, "the next frame must lay the tree out");
    assert_eq!(tree.paint_queue, vec![id]);
    tree.debug_assert_consistent();
}

#[test]
fn mark_never_lowers_a_dirty_flag() {
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Empty), Style::default());

    tree.mark(id, Dirty::Layout);
    tree.mark(id, Dirty::Paint);

    assert_eq!(tree.nodes[id].dirty, Dirty::Layout);
    assert_eq!(
        tree.paint_queue,
        vec![id],
        "a node is queued once, when it leaves the clean state"
    );
}

#[test]
fn widget_mut_returns_the_widget_only_as_its_own_type() {
    let mut tree = WidgetTree::new();
    let id = tree.insert(None, Box::new(Counter(1)), Style::default());

    tree.widget_mut::<Counter>(id)
        .expect("the stored widget is a counter")
        .0 = 2;

    assert_eq!(
        tree.widget_mut::<Counter>(id).map(|counter| counter.0),
        Some(2),
        "the change reached the stored widget"
    );
    assert!(
        tree.widget_mut::<Empty>(id).is_none(),
        "asking for another widget type finds nothing"
    );
}

#[test]
fn set_children_reorders_the_children_in_both_trees() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let first = tree.insert(Some(root), Box::new(Empty), Style::default());
    let second = tree.insert(Some(root), Box::new(Empty), Style::default());
    clean(&mut tree, root);

    tree.set_children(root, vec![second, first]);

    assert_eq!(tree.nodes[root].children, vec![second, first]);
    assert_eq!(tree.nodes[root].dirty, Dirty::Layout);
    tree.debug_assert_consistent();
}

/// A widget that reports the role and value its fields name, to check what
/// the projection reads from a widget.
struct Described {
    role: crate::semantics::Role,
    value: &'static str,
}

impl Widget for Described {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<crate::semantics::Semantics> {
        Some(crate::semantics::Semantics {
            value: Some(self.value.to_owned()),
            ..crate::semantics::Semantics::new(self.role)
        })
    }
}

/// Mounts a described root with a described child and drains the changes the
/// mounts queued.
fn described_pair() -> (WidgetTree, WidgetId, WidgetId) {
    let mut tree = WidgetTree::new();
    let root = tree.insert(
        None,
        Box::new(Described {
            role: crate::semantics::Role::Group,
            value: "root",
        }),
        Style::default(),
    );
    let child = tree.insert(
        Some(root),
        Box::new(Described {
            role: crate::semantics::Role::Button,
            value: "child",
        }),
        Style::default(),
    );
    tree.take_a11y_changes();
    (tree, root, child)
}

fn deliver_full_a11y_tree(tree: &mut WidgetTree) {
    let nodes = tree.semantics_nodes();
    let (_, tops) = tree.pending_a11y_changes();
    tree.finish_a11y_changes(tops, true, Some(&nodes));
}

#[test]
fn a_marked_node_is_taken_once_and_only_once() {
    let (mut tree, _root, child) = described_pair();
    deliver_full_a11y_tree(&mut tree);
    tree.nodes[child].dirty = Dirty::Clean;

    tree.mark(child, Dirty::Paint);
    tree.mark(child, Dirty::Paint);
    assert!(tree.has_a11y_changes());

    let changes = tree.take_a11y_changes();
    assert_eq!(changes.changed, vec![child]);
    assert!(!changes.reset);
    assert!(!tree.has_a11y_changes(), "a take drains the changes");
}

#[test]
fn a_role_query_panic_leaves_the_entering_widget_pending() {
    use crate::semantics::Role;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    struct Label {
        visible: bool,
        interrupt: Cell<bool>,
    }
    impl Widget for Label {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn role(&self) -> Option<Role> {
            assert!(!self.interrupt.replace(false), "role query interrupted");
            self.visible.then_some(Role::Label)
        }
    }
    let mut tree = WidgetTree::new();
    let id = tree.insert(
        None,
        Box::new(Label {
            visible: false,
            interrupt: Cell::new(false),
        }),
        Style::default(),
    );
    tree.take_a11y_changes();
    assert!(tree.semantics_roots().is_empty());
    let label = tree.widget_mut::<Label>(id).unwrap();
    label.visible = true;
    label.interrupt.set(true);
    tree.push_a11y(id);
    assert!(catch_unwind(AssertUnwindSafe(|| tree.take_a11y_changes())).is_err());
    assert!(tree.has_a11y_changes());
    let retry = tree.take_a11y_changes();
    assert!(retry.roots_changed);
    assert_eq!(retry.changed, vec![id]);
    assert!(!tree.has_a11y_changes());
}

thread_local! {
    /// Counts every call to `Node::withdrawn` on this thread. Resetting it before
    /// marking the chain excludes setup and includes the accessible root checks.
    pub(super) static PRESENCE_CHECKS: Cell<usize> = const { Cell::new(0) };
    /// Counts ancestors examined when finding a widget's projected parent.
    pub(super) static PROJECTED_PARENT_VISITS: Cell<usize> = const { Cell::new(0) };
}

#[test]
fn repainting_a_roleless_chain_checks_visibility_once_per_node() {
    for depth in [64, 128, 256, 512] {
        let mut tree = WidgetTree::new();
        let mut ids = Vec::new();
        for _ in 0..depth {
            let id = tree.insert(ids.last().copied(), Box::new(Empty), Style::default());
            ids.push(id);
        }
        tree.take_a11y_changes();
        deliver_full_a11y_tree(&mut tree);
        tree.clear_dirty();
        PRESENCE_CHECKS.set(0);
        for id in ids.into_iter().rev() {
            tree.mark(id, Dirty::Paint);
        }
        assert_eq!(tree.take_a11y_changes(), Default::default());
        assert!(PRESENCE_CHECKS.get() <= depth);
    }
}

#[test]
fn repeated_bound_role_changes_visit_the_settled_parent_once() {
    use crate::semantics::Role;

    struct Label(bool);
    impl Widget for Label {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn role(&self) -> Option<Role> {
            self.0.then_some(Role::Label)
        }
    }

    for initially_visible in [false, true] {
        let visits = |toggles, repaint_first| {
            let mut tree = WidgetTree::new();
            let group = tree.insert(None, Box::new(Empty), Style::default());
            tree.set_a11y_role(group, Some(Role::Group));
            let wrapper = tree.insert(Some(group), Box::new(Empty), Style::default());
            let id = tree.insert(
                Some(wrapper),
                Box::new(Label(initially_visible)),
                Style::default(),
            );
            tree.take_a11y_changes();
            deliver_full_a11y_tree(&mut tree);
            if repaint_first {
                tree.mark(id, Dirty::Paint);
            }
            for _ in 0..toggles {
                let before = tree.has_role(id);
                tree.widget_mut::<Label>(id).unwrap().0 = !before;
                tree.mark_bound_widget(id, Dirty::Paint, before);
            }
            PROJECTED_PARENT_VISITS.set(0);
            assert!(tree.take_a11y_changes().changed.contains(&group));
            PROJECTED_PARENT_VISITS.get()
        };
        let once = visits(1, false);
        assert_eq!(once, 2);
        assert_eq!(visits(101, false), once);
        assert_eq!(visits(1, true), once);
    }
}

#[test]
fn a_paint_change_to_an_unprojected_node_emits_nothing() {
    let (mut tree, _root, child) = described_pair();
    let caret = tree.insert(Some(child), Box::new(Empty), Style::default());
    tree.take_a11y_changes();

    tree.mark(caret, Dirty::Paint);
    assert!(tree.has_a11y_changes());
    assert_eq!(
        tree.take_a11y_changes(),
        crate::semantics::A11yChanges::default()
    );

    tree.mark(caret, Dirty::Layout);
    assert_eq!(
        tree.take_a11y_changes().changed,
        vec![child],
        "a layout change can move bounds, so the projected parent is rebuilt"
    );
}

#[test]
fn removing_a_child_after_its_roleless_parent_is_marked_updates_the_group() {
    use crate::semantics::Role;

    let mut tree = WidgetTree::new();
    let group = tree.insert(None, Box::new(Empty), Style::default());
    let wrapper = tree.insert(Some(group), Box::new(Empty), Style::default());
    let child = tree.insert(Some(wrapper), Box::new(Empty), Style::default());
    tree.set_a11y_role(group, Some(Role::Group));
    tree.set_a11y_role(child, Some(Role::Label));
    deliver_full_a11y_tree(&mut tree);
    tree.clear_dirty();
    assert_eq!(tree.semantics_node(group).unwrap().children, [child]);

    tree.mark(wrapper, Dirty::Paint);
    tree.remove(child);
    let changes = tree.take_a11y_changes();
    assert!(!changes.reset);
    assert_eq!(changes.changed, [group]);
    assert!(tree.semantics_node(group).unwrap().children.is_empty());
}

#[test]
fn a_stale_id_drops_out_of_the_changes() {
    let (mut tree, root, child) = described_pair();
    tree.remove(child);
    tree.mark(root, Dirty::Paint);

    let changes = tree.take_a11y_changes();
    assert_eq!(changes.changed, vec![root], "the removed child is gone");
}

#[test]
fn a_hidden_node_leaves_the_changes_to_its_parent() {
    let (mut tree, root, child) = described_pair();
    tree.apply_layout(child, |layout| layout.hidden = true);

    let changes = tree.take_a11y_changes();
    assert!(
        changes.changed.contains(&root),
        "the parent is rebuilt so its child list loses the hidden node"
    );
    assert!(
        !changes.changed.contains(&child),
        "a hidden node is never rebuilt"
    );
}

fn overflow_accessibility_queue(tree: &mut WidgetTree, root: WidgetId) {
    for _ in 0..=super::A11Y_DIRTY_CAP {
        tree.insert(Some(root), Box::new(Empty), Style::default());
    }
}

#[test]
fn exactly_4096_distinct_marks_stay_incremental_and_one_more_resets() {
    let (mut tree, root, _) = described_pair();
    let children: Vec<_> = (0..4097)
        .map(|_| {
            tree.insert(
                Some(root),
                Box::new(Described {
                    role: crate::semantics::Role::Label,
                    value: "child",
                }),
                Style::default(),
            )
        })
        .collect();
    tree.take_a11y_changes();
    deliver_full_a11y_tree(&mut tree);
    tree.clear_dirty();
    for &id in &children[..4096] {
        tree.mark(id, Dirty::Paint);
    }
    let changes = tree.take_a11y_changes();
    assert!(!changes.reset);
    assert_eq!(changes.changed, children[..4096]);
    for value in 0..32 {
        tree.set_a11y_label(children[0], Some(value.to_string()));
        let changes = tree.take_a11y_changes();
        assert!(!changes.reset);
        assert_eq!(changes.changed, [children[0]]);
    }
    tree.clear_dirty();
    for id in children {
        tree.mark(id, Dirty::Paint);
    }
    let changes = tree.take_a11y_changes();
    assert!(changes.reset);
    assert!(changes.changed.is_empty());
    assert!(!tree.has_a11y_changes());
}

#[test]
fn a_reset_keeps_newer_announcements_when_an_older_batch_arrives_last() {
    use crate::semantics::{Announcer, Politeness};

    reactive::init();
    let (mut tree, root, child) = described_pair();
    let early = Announcer::new();
    let late = Announcer::new();
    let polite = Politeness::Polite;
    for value in 1..=34 {
        let announcer = if value < 3 { &early } else { &late };
        announcer.announce(value.to_string(), polite);
    }
    tree.announce(child, late.take());
    overflow_accessibility_queue(&mut tree, root);
    tree.announce(root, early.take());

    let changes = tree.take_a11y_changes();
    assert!(changes.reset);
    assert_eq!(
        changes
            .announcements
            .into_iter()
            .map(|a| a.message)
            .collect::<Vec<_>>(),
        (3..=34).map(|n| n.to_string()).collect::<Vec<_>>(),
    );
    assert!(!tree.has_a11y_changes());
    assert!(tree.take_a11y_changes().announcements.is_empty());
}

#[test]
fn the_projection_walks_through_unprojected_nodes() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let group = tree.insert(
        Some(root),
        Box::new(Described {
            role: crate::semantics::Role::Group,
            value: "group",
        }),
        Style::default(),
    );
    let leaf = tree.insert(
        Some(group),
        Box::new(Described {
            role: crate::semantics::Role::Button,
            value: "leaf",
        }),
        Style::default(),
    );

    let nodes = tree.semantics_nodes();
    assert_eq!(
        nodes.iter().map(|node| node.id).collect::<Vec<_>>(),
        vec![group, leaf],
        "the unprojected root is left out"
    );
    assert_eq!(nodes[0].parent, None);
    assert_eq!(nodes[0].children, vec![leaf]);
    assert_eq!(nodes[1].parent, Some(group));
    assert_eq!(nodes[1].value.as_deref(), Some("leaf"));

    let single = tree.semantics_node(leaf).expect("the leaf projects");
    assert_eq!(single.parent, Some(group));
    assert!(tree.semantics_node(root).is_none(), "the root has no role");
}

#[test]
fn a_hidden_subtree_drops_out_of_the_projection() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let group = tree.insert(
        Some(root),
        Box::new(Described {
            role: crate::semantics::Role::Group,
            value: "group",
        }),
        Style::default(),
    );
    let leaf = tree.insert(
        Some(group),
        Box::new(Described {
            role: crate::semantics::Role::Button,
            value: "leaf",
        }),
        Style::default(),
    );
    tree.apply_layout(group, |layout| layout.hidden = true);

    assert!(tree.semantics_nodes().is_empty());
    assert!(tree.semantics_node(group).is_none());
    assert!(tree.semantics_node(leaf).is_none(), "an ancestor is hidden");
}

#[test]
fn the_projection_reports_the_interaction_bits_and_a_press_handler() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(
        None,
        Box::new(Described {
            role: crate::semantics::Role::Button,
            value: "root",
        }),
        Style::default(),
    );
    tree.set_focusable(root, true);
    let handlers = super::interaction::Handlers {
        on_press: Some(Box::new(|| {})),
        ..Default::default()
    };
    tree.set_handlers(root, handlers);

    let node = tree.semantics_node(root).expect("the root projects");
    assert!(node.focusable);
    assert!(node.pressable);
    assert!(!node.disabled);
    assert!(!node.focused);

    tree.set_disabled(root, true);
    let node = tree.semantics_node(root).expect("the root projects");
    assert!(node.disabled);

    tree.set_disabled(root, false);
    tree.set_focus(Some(root));
    let node = tree.semantics_node(root).expect("the root projects");
    assert!(node.focused);
}

#[test]
fn an_element_role_overrides_the_widget_role_but_not_its_value() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(
        None,
        Box::new(Described {
            role: crate::semantics::Role::Button,
            value: "root",
        }),
        Style::default(),
    );
    tree.set_a11y_role(root, Some(crate::semantics::Role::List));
    tree.set_a11y_label(root, Some(String::from("named")));

    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.role, crate::semantics::Role::List);
    assert_eq!(node.label.as_deref(), Some("named"));
    assert_eq!(node.value.as_deref(), Some("root"));
}

#[test]
fn focus_changes_and_disabling_queue_the_nodes_they_touch() {
    let (mut tree, root, child) = described_pair();
    tree.set_focusable(root, true);
    tree.take_a11y_changes();

    tree.set_focus(Some(root));
    let changes = tree.take_a11y_changes();
    assert_eq!(changes.changed, vec![root]);

    tree.set_focus(Some(child));
    let changes = tree.take_a11y_changes();
    assert_eq!(changes.changed, vec![root, child], "the old and the new");
}

/// A label that counts how often its description is built, and names its
/// role without building it.
struct CountedLabel(Rc<Cell<usize>>);

impl Widget for CountedLabel {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<crate::semantics::Semantics> {
        self.0.set(self.0.get() + 1);
        Some(crate::semantics::Semantics::new(
            crate::semantics::Role::Label,
        ))
    }

    fn role(&self) -> Option<crate::semantics::Role> {
        Some(crate::semantics::Role::Label)
    }
}

#[test]
fn a_change_builds_no_description_until_a_projection_reads_it() {
    let built = Rc::new(Cell::new(0));
    let mut tree = WidgetTree::new();
    let id = tree.insert(
        None,
        Box::new(CountedLabel(built.clone())),
        Style::default(),
    );
    tree.mark(id, Dirty::Paint);
    tree.mark(id, Dirty::Layout);
    tree.take_a11y_changes();
    assert_eq!(
        built.get(),
        0,
        "finding where a change belongs asks for the role alone"
    );
    assert!(tree.is_projected(id));
    assert_eq!(built.get(), 0, "membership does not build a description");
    assert!(tree.semantics_node(id).is_some());
    assert_eq!(built.get(), 1, "a projection builds the description once");
}

#[cfg(feature = "devtools")]
#[test]
fn a_modal_does_not_make_a_labeled_background_button_look_roleless() {
    use crate::app::{App, AppConfig, RepaintMode};
    use crate::element::{Layer, Placement};
    use crate::inspect::A11yWarningKind;
    use crate::reactive::RwSignal;
    use crate::semantics::Role;
    use crate::widget::panel;

    let modal = RwSignal::new(false);
    let open = modal.clone();
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(120.0, 60.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            panel()
                .child(
                    panel()
                        .role(Role::Button)
                        .accessible_label("Behind")
                        .on_press(|| {}),
                )
                .child(
                    panel().overlay_in(Layer::Dialog, open, Placement::Cover, || {
                        panel()
                            .role(Role::Dialog)
                            .child(panel().size(Size::new(10.0, 12.0)).on_press(|| {}))
                    }),
                )
        },
    );
    app.frame();
    assert!(app.accessibility_warnings().is_empty());
    let named = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.label.as_deref() == Some("Behind"))
        .expect("named button")
        .id;

    modal.set(true);
    app.frame();
    assert!(app.semantics_node(named).is_none());
    let warnings = app.accessibility_warnings();
    assert!(
        warnings.iter().all(|warning| warning.id != named),
        "a button behind a modal did not lose its role"
    );
    assert_eq!(
        warnings.len(),
        1,
        "the genuinely roleless control still warns"
    );
    assert_eq!(warnings[0].kind, A11yWarningKind::PressableWithoutRole);

    modal.set(false);
    app.frame();
    assert!(app.semantics_node(named).is_some());
    assert!(app.accessibility_warnings().is_empty());
}

/// The devtools promise to cost nothing with their feature off, so a field
/// they add for tracing must sit behind the feature. This bound catches one
/// that lands outside it, and with the feature on it allows the devtools'
/// own fields and no more. A field the node needs anyway raises it on
/// purpose. Only the tests check it, so a compiler that lays a type out in
/// another way never breaks the build of an app.
#[cfg(target_pointer_width = "64")]
const _: () = {
    let devtools = if cfg!(feature = "devtools") {
        size_of::<Option<&'static std::panic::Location<'static>>>()
    } else {
        0
    };
    assert!(
        size_of::<super::Node>() <= 2264 + devtools,
        "a node of the tree has grown"
    );
};

#[test]
fn the_cascade_keeps_only_winning_live_paint_sources() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mut style = Style::default();
    style.paint.transition = Some(crate::animation::Spring::SMOOTH);
    let id = tree.insert(Some(root), Box::new(Empty), style.clone());
    tree.mount_style_tags(id, None, vec!["mix"], vec![]);
    let slot = tree.reserve_app_stylesheet();
    tree.replace_app_stylesheet(
        slot,
        crate::stylesheet::Stylesheet::parse(
            "mix.css",
            ".mix { background: color-mix(in srgb,currentColor,white); }
         .plain { background: black; }",
        ),
    );
    let snapshot = |tree: &WidgetTree, id| {
        tree.nodes[id]
            .transition
            .as_ref()
            .and_then(|t| t.text_paint.as_ref())
            .map(Rc::downgrade)
    };
    let first = snapshot(&tree, id).expect("the winning mix was retained");
    tree.apply_text(id, |style| style.text.color = Some(Color::BLACK.into()));
    assert!(first.ptr_eq(&snapshot(&tree, id).expect("only the sample changed")));
    tree.change_class(id, "plain", true);
    assert!(snapshot(&tree, id).is_none());
    assert!(first.upgrade().is_none());
    tree.change_class(id, "plain", false);
    let second = snapshot(&tree, id).expect("the mix won again");
    tree.change_class(id, "mix", false);
    assert!(snapshot(&tree, id).is_none());
    assert!(second.upgrade().is_none());
    tree.change_class(id, "mix", true);
    let third = snapshot(&tree, id).expect("the mix was restored");
    tree.remove(id);
    assert!(third.upgrade().is_none());
    let replacement = tree.insert(Some(root), Box::new(Empty), style);
    assert_ne!(id, replacement);
    assert!(snapshot(&tree, replacement).is_none());
}

#[test]
fn removing_a_nested_absolute_child_in_a_hidden_block_keeps_layout_sound() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let block = tree.insert(Some(root), Box::new(Empty), Style::default());
    let mut absolute = Style::default();
    absolute.layout.position = Position::Absolute;
    absolute.layout.width = Length::px(10.0);
    absolute.layout.height = Length::px(10.0);
    let outer = tree.insert(Some(block), Box::new(Empty), absolute.clone());
    let inner = tree.insert(Some(outer), Box::new(Empty), absolute);
    let viewport = Size {
        width: 100.0,
        height: 80.0,
    };
    assert!(tree.layout(viewport));

    tree.apply_layout(block, |layout| layout.hidden = true);
    tree.layout(viewport);
    tree.remove(inner);
    tree.layout(viewport);
    tree.debug_assert_consistent();

    tree.apply_layout(block, |layout| layout.hidden = false);
    assert!(tree.layout(viewport));
    assert_eq!(tree.rect(outer).map(|rect| rect.width()), Some(10.0));
}

#[test]
fn overlay_mount_retains_authored_fields_without_recording_cover_dimensions() {
    use crate::element::{IntoElement, Placement, UpdateQueue, mount};
    use crate::style::StyleField;
    use crate::widget::panel;

    reactive::init();
    let open = reactive::RwSignal::new(true);
    let mut tree = WidgetTree::new();
    let queue = UpdateQueue::default();
    mount(
        panel()
            .overlay(open, Placement::Cover, || panel().opacity(1.0))
            .into_any(),
        &mut tree,
        &queue,
        None,
    );
    for _ in 0..8 {
        reactive::flush();
        queue.apply(&mut tree, false);
    }
    let id = tree.overlays[0].root;
    tree.layout(Size {
        width: 250.0,
        height: 120.0,
    });
    let fields = tree.inline_fields(id).unwrap();
    assert!(fields.contains(StyleField::Opacity));
    assert!(!fields.contains(StyleField::Width));
    assert!(!fields.contains(StyleField::Height));
}

#[test]
fn matching_rows_split_and_rejoin_as_ancestors_change_or_move() {
    let mut tree = WidgetTree::new();
    let root = tree.insert(None, Box::new(Empty), Style::default());
    let mount = |tree: &mut WidgetTree, parent, name| {
        let id = tree.insert(Some(parent), Box::new(Empty), Style::default());
        tree.mount_style_tags(id, name, vec![], vec![]);
        id
    };
    let a = mount(&mut tree, root, Some("group"));
    let b = mount(&mut tree, root, Some("group"));
    let c = mount(&mut tree, root, Some("group"));
    tree.mount_style_slot(c, "dialog");
    let wrapper = mount(&mut tree, b, None);
    let first = mount(&mut tree, a, Some("row"));
    let second = mount(&mut tree, b, Some("row"));
    let third = mount(&mut tree, c, Some("row"));
    let slot = tree.reserve_app_stylesheet();
    let sheet = crate::stylesheet::Stylesheet::parse(
        "styles.css",
        ":root > group > row { opacity: 0.8; }
        :root > dialog > row { opacity: 0.7; }
        group:hover row { opacity: 0.6; }
        group:disabled row { opacity: 0.5; }
        group:checked row { opacity: 0.4; }
        group.hot row { opacity: 0.3; }
        row:disabled { opacity: 0.2; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    tree.replace_app_stylesheet(slot, sheet);
    let opacity =
        |tree: &WidgetTree| [first, second, third].map(|id| tree.nodes[id].resolved.paint.opacity);
    assert_eq!(opacity(&tree), [0.8, 0.8, 0.7]);
    tree.set_hover_target(Some(a));
    assert_eq!(opacity(&tree), [0.6, 0.8, 0.7]);
    tree.set_hover_target(None);
    tree.set_disabled(a, true);
    assert_eq!(opacity(&tree), [0.5, 0.8, 0.7]);
    tree.set_disabled(a, false);
    tree.set_disabled(first, true);
    assert_eq!(opacity(&tree), [0.2, 0.8, 0.7]);
    tree.set_disabled(first, false);
    tree.set_a11y_checked(a, Some(crate::semantics::Checked::True));
    assert_eq!(opacity(&tree), [0.4, 0.8, 0.7]);
    tree.set_a11y_checked(a, None);
    tree.change_class(a, "hot", true);
    tree.change_class(a, "hot", true);
    tree.change_class(a, "hot", false);
    assert_eq!(opacity(&tree), [0.3, 0.8, 0.7]);
    tree.change_class(a, "hot", false);
    tree.move_subtree(first, wrapper, 0);
    assert_eq!(opacity(&tree), [1.0, 0.8, 0.7]);
    tree.move_subtree(first, a, 0);
    assert_eq!(opacity(&tree), [0.8, 0.8, 0.7]);
}
