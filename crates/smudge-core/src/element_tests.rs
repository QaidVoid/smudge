use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::element::{Element, IntoElement, UpdateQueue, mount, show};
use crate::geometry::Color;
use crate::paint::PaintOp;
use crate::reactive::{self, Owner, WriteSignal, prelude::*};
use crate::style::Length;
use crate::theme::ColorValue;
use crate::tree::{Dirty, WidgetId, WidgetTree};
use crate::widget::{PaintCx, Widget, panel};

/// Mounts `element` as the root of a fresh tree.
fn mount_root(element: impl IntoElement) -> (WidgetTree, UpdateQueue, WidgetId) {
    reactive::init();
    let mut tree = WidgetTree::new();
    let queue = UpdateQueue::default();
    let root = mount(element.into_any(), &mut tree, &queue, None);
    (tree, queue, root)
}

/// Runs the reactive tasks and applies the updates they queue, as a frame does.
fn settle(tree: &mut WidgetTree, queue: &UpdateQueue) {
    for _ in 0..16 {
        reactive::flush();
        if !queue.apply(tree, false) {
            return;
        }
    }
    panic!("the queue did not settle within sixteen rounds");
}

#[test]
fn a_static_background_lands_in_the_paint_properties() {
    let (tree, _queue, root) =
        mount_root(panel().width(Length::px(120.0)).background(Color::WHITE));

    let style = tree.style(root).expect("the root is live");
    assert_eq!(style.layout.width, Length::px(120.0));
    assert_eq!(style.paint.background, Some(Color::WHITE.into()));
    assert_eq!(
        tree.dirty(root),
        Some(Dirty::Layout),
        "a new node has never been laid out"
    );
    assert!(tree.layout_is_dirty());
}

#[test]
fn a_binding_reads_its_value_when_the_node_mounts() {
    let (color, _set_color) = signal_local(Color::BLACK);
    let (mut tree, queue, root) = mount_root(panel().background(move || color.get().into()));

    queue.apply(&mut tree, false);

    assert_eq!(
        tree.style(root).expect("the root is live").paint.background,
        Some(Color::BLACK.into()),
        "the first run is queued at mount, before any flush"
    );
}

#[test]
fn a_background_binding_marks_the_node_for_paint_only() {
    let (on, set_on) = signal_local(false);
    let (mut tree, queue, root) = mount_root(panel().background(move || {
        if on.get() {
            Color::BLACK.into()
        } else {
            Color::WHITE.into()
        }
    }));
    settle(&mut tree, &queue);
    tree.clear_dirty();

    set_on.set(true);
    settle(&mut tree, &queue);

    assert_eq!(
        tree.style(root).expect("the root is live").paint.background,
        Some(Color::BLACK.into())
    );
    assert_eq!(tree.dirty(root), Some(Dirty::Paint));
    assert!(!tree.layout_is_dirty(), "a paint change never needs layout");
}

#[test]
fn a_width_binding_marks_the_node_for_layout() {
    let (width, set_width) = signal_local(Length::px(20.0));
    let (mut tree, queue, root) = mount_root(panel().width(move || width.get()));
    settle(&mut tree, &queue);
    tree.clear_dirty();

    set_width.set(Length::px(40.0));
    settle(&mut tree, &queue);

    assert_eq!(
        tree.style(root).expect("the root is live").layout.width,
        Length::px(40.0)
    );
    assert_eq!(tree.dirty(root), Some(Dirty::Layout));
    assert!(tree.layout_is_dirty());
}

#[test]
fn a_binding_change_waits_for_the_queue_to_drain() {
    let (on, set_on) = signal_local(false);
    let (mut tree, queue, root) = mount_root(panel().background(move || {
        if on.get() {
            Color::BLACK.into()
        } else {
            Color::WHITE.into()
        }
    }));
    settle(&mut tree, &queue);

    set_on.set(true);
    reactive::flush();

    assert_eq!(
        tree.style(root).expect("the root is live").paint.background,
        Some(Color::WHITE.into()),
        "the effect queued the change and left the tree alone"
    );

    queue.apply(&mut tree, false);

    assert_eq!(
        tree.style(root).expect("the root is live").paint.background,
        Some(Color::BLACK.into())
    );
}

#[test]
fn children_are_mounted_in_the_order_they_were_added() {
    let (tree, _queue, root) =
        mount_root(panel().child(panel().background(Color::WHITE)).children([
            panel().background(Color::BLACK),
            panel().background(Color::TRANSPARENT),
        ]));

    let children = tree.children(root).expect("the root is live");
    assert_eq!(children.len(), 3);
    let backgrounds: Vec<Option<ColorValue>> = children
        .iter()
        .map(|child| {
            tree.style(*child)
                .expect("every mounted child is live")
                .paint
                .background
        })
        .collect();
    assert_eq!(
        backgrounds,
        vec![
            Some(Color::WHITE.into()),
            Some(Color::BLACK.into()),
            Some(Color::TRANSPARENT.into())
        ]
    );
    tree.debug_assert_consistent();
}

#[test]
fn a_widget_binding_updates_the_widget_and_marks_it() {
    /// A widget with one property of its own.
    struct Dot(u8);

    /// The key of the dot's property.
    struct DotKey;

    impl Widget for Dot {
        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    let (value, set_value) = signal_local(1u8);
    let (mut tree, queue, root) = mount_root(Element::new(Dot(0)).bind(
        DotKey,
        move || value.get(),
        |dot, value| {
            dot.0 = value;
            Dirty::Paint
        },
    ));
    settle(&mut tree, &queue);

    assert_eq!(
        tree.widget_mut::<Dot>(root).map(|dot| dot.0),
        Some(1),
        "the first run applies the bound value"
    );

    tree.clear_dirty();
    set_value.set(2);
    settle(&mut tree, &queue);

    assert_eq!(tree.widget_mut::<Dot>(root).map(|dot| dot.0), Some(2));
    assert_eq!(tree.dirty(root), Some(Dirty::Paint));
    assert!(!tree.layout_is_dirty());
}

#[test]
fn show_mounts_its_child_while_the_signal_is_true() {
    let (on, set_on) = signal_local(false);
    let (color, set_color) = signal_local(Color::WHITE);
    let runs = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&runs);

    let (mut tree, queue, slot) = mount_root(show(
        move || on.get(),
        move || {
            let counter = Rc::clone(&counter);
            let color = color.clone();
            panel().background(move || {
                counter.set(counter.get() + 1);
                color.get().into()
            })
        },
    ));
    settle(&mut tree, &queue);

    assert_eq!(tree.node_count(), 1, "nothing is mounted yet");
    assert_eq!(runs.get(), 0);

    set_on.set(true);
    settle(&mut tree, &queue);

    assert_eq!(tree.node_count(), 2, "the child is mounted");
    assert_eq!(
        tree.children(slot).expect("the slot is live").len(),
        1,
        "the child is mounted under the slot"
    );
    assert_eq!(runs.get(), 1, "the child's binding ran once");
    tree.debug_assert_consistent();

    set_color.set(Color::BLACK);
    settle(&mut tree, &queue);
    assert_eq!(runs.get(), 2, "the child's binding follows its signal");

    set_on.set(false);
    settle(&mut tree, &queue);

    assert_eq!(tree.node_count(), 1, "the child is removed");
    assert_eq!(
        tree.children(slot).expect("the slot is live").len(),
        0,
        "the slot no longer lists the child"
    );
    tree.debug_assert_consistent();

    set_color.set(Color::WHITE);
    settle(&mut tree, &queue);
    assert_eq!(runs.get(), 2, "the removed child's binding stopped");
}

#[test]
fn show_keeps_the_signals_its_child_created_while_the_child_stays_mounted() {
    let (visible, _set_visible) = signal_local(true);
    let (unrelated, set_unrelated) = signal_local(0u32);
    let builds = Rc::new(Cell::new(0u32));
    let first_writer: Rc<RefCell<Option<WriteSignal<Color>>>> = Rc::new(RefCell::new(None));
    let counter = Rc::clone(&builds);
    let stash = Rc::clone(&first_writer);

    let (mut tree, queue, slot) = mount_root(show(
        move || {
            unrelated.get();
            visible.get()
        },
        move || {
            counter.set(counter.get() + 1);
            let (color, set_color) = signal_local(Color::BLACK);
            stash.borrow_mut().get_or_insert(set_color);
            panel().background(move || color.get().into())
        },
    ));
    settle(&mut tree, &queue);
    let child = tree.children(slot).expect("the slot is live")[0];

    set_unrelated.set(1);
    settle(&mut tree, &queue);
    assert_eq!(
        tree.children(slot).expect("the slot is live"),
        &[child],
        "a check that leaves the child mounted keeps the same child"
    );
    assert_eq!(
        builds.get(),
        1,
        "the child is built once while it stays mounted"
    );

    let set_color = first_writer
        .borrow()
        .as_ref()
        .expect("the child was built")
        .clone();
    set_color.set(Color::WHITE);
    settle(&mut tree, &queue);
    assert_eq!(
        tree.style(child)
            .expect("the child is live")
            .paint
            .background,
        Some(Color::WHITE.into()),
        "the signal the child created still drives its binding"
    );
}

#[test]
fn show_disposes_the_scope_its_child_was_built_in() {
    let (visible, set_visible) = signal_local(true);
    let disposed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&disposed);

    let (mut tree, queue, slot) = mount_root(show(
        move || visible.get(),
        move || {
            let flag = Arc::clone(&flag);
            Owner::on_cleanup(move || flag.store(true, Ordering::Relaxed));
            panel()
        },
    ));
    settle(&mut tree, &queue);

    assert_eq!(
        tree.children(slot).expect("the slot is live").len(),
        1,
        "the child is mounted"
    );
    assert!(
        !disposed.load(Ordering::Relaxed),
        "the scope the child was built in stays alive while it is mounted"
    );

    set_visible.set(false);
    settle(&mut tree, &queue);

    assert!(
        disposed.load(Ordering::Relaxed),
        "removing the child disposes the scope it was built in"
    );
}

#[test]
fn style_children_restyles_the_children_added_before_it() {
    let element = panel()
        .child(panel().background(Color::WHITE))
        .child(panel().background(Color::BLACK))
        .style_children(|_, patch| patch.background(Color::rgb(128, 128, 128)));

    assert_eq!(
        element.children.len(),
        2,
        "both children are still on the element"
    );
    for child in &element.children {
        assert_eq!(
            child.style.paint.background,
            Some(Color::rgb(128, 128, 128).into()),
            "the style reaches a child the element already had"
        );
    }
}

#[test]
fn style_children_styles_the_children_added_after_it() {
    let element = panel()
        .style_children(|_, patch| patch.background(Color::rgb(128, 128, 128)))
        .child(panel().child(panel().background(Color::WHITE)));

    let [child, ..] = element.children.as_slice() else {
        panic!("the element holds the child that was added");
    };
    assert_eq!(
        child.style.paint.background,
        Some(Color::rgb(128, 128, 128).into()),
        "the style reaches a child added after it was set"
    );
    let [grandchild, ..] = child.children.as_slice() else {
        panic!("the child holds its own child");
    };
    assert_eq!(
        grandchild.style.paint.background,
        Some(Color::WHITE.into()),
        "the style stops at the direct children"
    );
}

#[test]
fn style_children_styles_the_children_added_through_children() {
    let gray = Color::rgb(128, 128, 128);
    let element = panel()
        .style_children(move |_, patch| patch.background(gray))
        .children([panel(), panel()]);

    assert_eq!(element.children.len(), 2);
    for child in &element.children {
        assert_eq!(
            child.style.paint.background,
            Some(gray.into()),
            "the style reaches every child of the batch"
        );
    }
}

#[test]
fn direct_child_patches_see_the_preceding_inline_style_once() {
    use crate::style::StyleField;

    let visits = Rc::new(RefCell::new(Vec::new()));
    let first = Rc::clone(&visits);
    let second = Rc::clone(&visits);
    let third = Rc::clone(&visits);
    let child = |id| panel().background(Color::rgb(id, 0, 0));
    let root = panel()
        .child(child(1))
        .style_children(move |style, patch| {
            first.borrow_mut().push((1, style.paint.background));
            assert_eq!(style.layout.width, Length::Auto);
            patch.width(Length::px(12.0)).height(Length::px(18.0))
        })
        .child(child(2))
        .style_children(move |style, patch| {
            second.borrow_mut().push((2, style.paint.background));
            assert_eq!(style.layout.width, Length::px(12.0));
            patch.width(Length::px(24.0)).corner_radius(4.0)
        })
        .children([child(3), child(4)])
        .style_children(move |style, patch| {
            third.borrow_mut().push((3, style.paint.background));
            assert_eq!(style.layout.width, Length::px(24.0));
            patch.height(Length::px(36.0))
        })
        .child(child(5));

    let (tree, _queue, root) = mount_root(root);
    let children = tree.children(root).expect("root is mounted");
    assert_eq!(children.len(), 5);
    let visits = visits.borrow();
    assert_eq!(visits.len(), 15);
    for (index, &child) in children.iter().enumerate() {
        let background = Some(Color::rgb((index + 1) as u8, 0, 0).into());
        let order: Vec<_> = visits
            .iter()
            .filter_map(|&(patch, color)| (color == background).then_some(patch))
            .collect();
        assert_eq!(order, [1, 2, 3]);
        let style = tree.style(child).expect("child is mounted");
        let fields = tree
            .inline_fields(child)
            .expect("the child has inline fields");
        assert_eq!(style.paint.background, background);
        assert_eq!(style.layout.width, Length::px(24.0));
        assert_eq!(style.layout.height, Length::px(36.0));
        for field in [
            StyleField::Background,
            StyleField::Width,
            StyleField::Height,
            StyleField::CornerRadius,
        ] {
            assert!(fields.contains(field), "missing {field:?}");
        }
    }
}

#[test]
fn composed_child_patches_allow_bindings_and_stop_at_slot_boundaries() {
    use crate::style::StyleField;

    let (height, set_height) = signal_local(Length::px(26.0));
    let (visible, set_visible) = signal_local(false);
    let root = panel()
        .style_children(|_, patch| patch.width(Length::px(30.0)).height(Length::px(17.0)))
        .style_children(|_, patch| patch.height(Length::px(19.0)))
        .child(
            panel()
                .height(move || height.get())
                .child(panel().width(Length::px(8.0)).height(Length::px(9.0))),
        )
        .child(show(
            move || visible.get(),
            || panel().width(Length::px(10.0)).height(Length::px(11.0)),
        ));
    let (mut tree, queue, root) = mount_root(root);
    settle(&mut tree, &queue);

    let children = tree.children(root).expect("root").to_vec();
    let [bound, slot] = children.as_slice() else {
        panic!("only the bound child and the slot are direct children");
    };
    let style = |tree: &WidgetTree, node| {
        let layout = &tree.style(node).expect("mounted node").layout;
        (layout.width, layout.height)
    };
    assert_eq!(style(&tree, *bound), (Length::px(30.0), Length::px(26.0)));
    assert_eq!(style(&tree, *slot), (Length::px(30.0), Length::px(19.0)));
    let inside = tree.children(*bound).expect("bound child")[0];
    assert_eq!(style(&tree, inside), (Length::px(8.0), Length::px(9.0)));

    set_height.set(Length::px(27.0));
    set_visible.set(true);
    settle(&mut tree, &queue);
    let showing = tree.children(*slot).expect("mounted slot")[0];
    assert_eq!(style(&tree, *bound), (Length::px(30.0), Length::px(27.0)));
    assert!(
        tree.inline_fields(*bound)
            .expect("bound style")
            .contains(StyleField::Width)
    );
    assert_eq!(style(&tree, showing), (Length::px(10.0), Length::px(11.0)));
}

#[test]
fn announcements_follow_posts_across_frames_and_stay_with_their_app() {
    use crate::app::{App, AppConfig, RepaintMode};
    use crate::geometry::Size;
    use crate::semantics::{Announcer, Politeness};

    let a = Announcer::new();
    let a_clone = a.clone();
    let b = Announcer::new();
    let other = Announcer::new();
    let (hidden, set_hidden) = signal_local(false);
    let polite = Politeness::Polite;
    let config = || AppConfig {
        viewport: Size::new(80.0, 50.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let take = |app: &mut App| {
        app.take_a11y_changes()
            .announcements
            .into_iter()
            .map(|announcement| announcement.message)
            .collect::<Vec<_>>()
    };

    a_clone.announce("first before mount", polite);
    b.announce("second before mount", polite);
    let mut app = App::new(config(), || {
        panel()
            .child(panel().announcer(&a))
            .child(panel().announcer(&b))
    });
    let mut other_app = App::new(config(), || {
        panel().announcer(&other).hidden(move || hidden.get())
    });
    app.frame();
    other_app.frame();
    assert_eq!(
        take(&mut app),
        ["first before mount", "second before mount"]
    );
    assert!(take(&mut other_app).is_empty());

    a.announce("1", polite);
    other.announce("own app only", polite);
    b.announce("2", polite);
    a_clone.announce("3", polite);
    app.frame();
    other_app.frame();
    assert_eq!(take(&mut app), ["1", "2", "3"]);
    assert_eq!(take(&mut other_app), ["own app only"]);

    set_hidden.set(true);
    other_app.frame();
    other.announce("hidden", polite);
    for value in 1..=34 {
        let announcer = if value % 2 == 0 { &b } else { &a_clone };
        let urgency = if value % 3 == 0 {
            Politeness::Assertive
        } else {
            polite
        };
        announcer.announce(value.to_string(), urgency);
        if value == 17 {
            app.frame();
            other_app.frame();
        }
    }
    b.announce("", polite);
    app.frame();
    assert_eq!(
        take(&mut app),
        (3..=34).map(|n| n.to_string()).collect::<Vec<_>>()
    );
    assert!(take(&mut app).is_empty());
    set_hidden.set(false);
    other_app.frame();
    assert!(take(&mut other_app).is_empty());
}

#[test]
fn a_stalled_app_applies_announcements_between_its_visibility_updates() {
    use crate::app::{App, AppConfig, RepaintMode};
    use crate::geometry::Size;
    use crate::semantics::{Announcer, Politeness};

    let publisher = Announcer::new();
    let always_visible = Announcer::new();
    let (hidden, set_hidden) = signal_local(true);
    let config = || AppConfig {
        viewport: Size::new(80.0, 50.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut stalled = App::new(config(), || {
        panel()
            .child(panel().hidden(move || hidden.get()).announcer(&publisher))
            .child(panel().announcer(&always_visible))
    });
    let mut progressing = App::new(config(), panel);
    stalled.frame();
    progressing.frame();
    stalled.take_a11y_changes();
    progressing.take_a11y_changes();

    publisher.announce("before show", Politeness::Polite);
    progressing.frame();
    set_hidden.set(false);
    progressing.frame();
    publisher.announce("while shown", Politeness::Polite);
    progressing.frame();
    set_hidden.set(true);
    progressing.frame();
    for hidden_post in 1..=32 {
        publisher.announce(hidden_post.to_string(), Politeness::Polite);
        progressing.frame();
    }

    assert!(progressing.take_a11y_changes().announcements.is_empty());
    stalled.frame();
    assert_eq!(
        stalled
            .take_a11y_changes()
            .announcements
            .into_iter()
            .map(|message| message.message)
            .collect::<Vec<_>>(),
        ["while shown"],
    );
    assert!(stalled.take_a11y_changes().announcements.is_empty());

    always_visible.announce("eligible", Politeness::Polite);
    progressing.frame();
    for hidden_post in 1..=40 {
        publisher.announce(hidden_post.to_string(), Politeness::Polite);
        progressing.frame();
    }
    stalled.frame();
    assert_eq!(
        stalled
            .take_a11y_changes()
            .announcements
            .into_iter()
            .map(|message| message.message)
            .collect::<Vec<_>>(),
        ["eligible"],
    );
}

#[test]
fn a_role_reaches_the_node_it_is_set_on() {
    let (tree, _queue, root) = mount_root(panel().role(crate::semantics::Role::Group));

    assert_eq!(tree.semantics_nodes().len(), 1);
    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.role, crate::semantics::Role::Group);
}

#[test]
fn a_static_accessible_label_is_written_when_the_node_mounts() {
    let (tree, _queue, root) = mount_root(
        panel()
            .role(crate::semantics::Role::Group)
            .accessible_label("Files"),
    );

    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.label.as_deref(), Some("Files"));
}

#[test]
fn a_dynamic_accessible_label_follows_its_signal() {
    let (name, set_name) = signal_local(String::from("before"));
    let (mut tree, queue, root) = mount_root(
        panel()
            .role(crate::semantics::Role::Group)
            .accessible_label(move || name.get()),
    );
    settle(&mut tree, &queue);
    assert_eq!(
        tree.semantics_node(root).and_then(|node| node.label),
        Some(String::from("before")),
    );

    set_name.set(String::from("after"));
    settle(&mut tree, &queue);
    assert_eq!(
        tree.semantics_node(root).and_then(|node| node.label),
        Some(String::from("after")),
    );
}

#[test]
fn explicit_settings_take_precedence_over_defaults_in_either_order() {
    use crate::semantics::Role;

    let (tree, _, root) = mount_root(
        panel()
            .role(Role::Group)
            .default_accessible_label("Default name")
            .accessible_label("Own name")
            .accessible_description("")
            .default_accessible_description("Default description")
            .invalid(false)
            .default_invalid(true),
    );
    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.label.as_deref(), Some("Own name"));
    assert_eq!(node.description, None);
    assert!(!node.invalid);

    let (mut tree, queue, root) = mount_root(
        panel()
            .role(Role::Group)
            .accessible_label("")
            .default_accessible_label("Default name")
            .default_accessible_description("Default description")
            .accessible_description("Own description")
            .default_invalid(|| true)
            .invalid(false),
    );
    settle(&mut tree, &queue);
    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.label.as_deref(), Some(""));
    assert_eq!(node.description.as_deref(), Some("Own description"));
    assert!(!node.invalid);
}

#[test]
fn widget_names_and_descriptions_take_precedence_over_defaults() {
    use crate::semantics::{Role, Semantics};

    struct Named;
    impl Widget for Named {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}

        fn semantics(&self) -> Option<Semantics> {
            Some(Semantics {
                label: Some("Own name".to_owned()),
                description: Some("Own description".to_owned()),
                ..Semantics::new(Role::Group)
            })
        }
    }

    let (mut tree, queue, root) = mount_root(
        Element::new(Named)
            .default_accessible_label("Default name")
            .default_accessible_description(|| "Default description".to_owned()),
    );
    settle(&mut tree, &queue);
    let node = tree.semantics_node(root).expect("the root projects");
    assert_eq!(node.label.as_deref(), Some("Own name"));
    assert_eq!(node.description.as_deref(), Some("Own description"));
}

#[test]
fn a_fixed_value_after_a_binding_of_the_same_property_wins() {
    let (height, set_height) = signal_local(Length::px(50.0));
    let (color, set_color) = signal_local(Color::BLACK);
    let (mut tree, queue, root) = mount_root(
        panel()
            .min_height(move || height.get())
            .min_height(Length::px(10.0))
            .background(move || color.get().into())
            .background(Color::WHITE),
    );
    settle(&mut tree, &queue);
    set_height.set(Length::px(80.0));
    set_color.set(Color::rgb(1, 2, 3));
    settle(&mut tree, &queue);

    let style = tree.style(root).expect("the root is live");
    assert_eq!(style.layout.min_height, Length::px(10.0));
    assert_eq!(style.paint.background, Some(Color::WHITE.into()));
}

#[test]
fn a_binding_after_a_binding_of_the_same_property_replaces_it() {
    let (first, set_first) = signal_local(Length::px(50.0));
    let (second, _set_second) = signal_local(Length::px(20.0));
    let (mut tree, queue, root) = mount_root(
        panel()
            .width(move || first.get())
            .width(move || second.get()),
    );
    settle(&mut tree, &queue);
    set_first.set(Length::px(90.0));
    settle(&mut tree, &queue);

    assert_eq!(
        tree.style(root).expect("the root is live").layout.width,
        Length::px(20.0)
    );
}

#[test]
fn a_fixed_width_after_a_bound_size_keeps_the_bound_height() {
    let (size, set_size) = signal_local(crate::geometry::Size {
        width: 40.0,
        height: 30.0,
    });
    let (mut tree, queue, root) = mount_root(
        panel()
            .size(move || size.get())
            .width(Length::px(12.0))
            .direction(crate::style::Direction::Column)
            .row(),
    );
    settle(&mut tree, &queue);
    set_size.set(crate::geometry::Size {
        width: 70.0,
        height: 60.0,
    });
    settle(&mut tree, &queue);

    let style = tree.style(root).expect("the root is live");
    assert_eq!(style.layout.width, Length::px(12.0));
    assert_eq!(style.layout.height, Length::px(60.0));
    assert_eq!(style.layout.direction, crate::style::Direction::Row);
}

/// A widget with two properties of its own, for the binding key tests.
#[derive(Default)]
struct Pair {
    first: u8,
    second: u8,
}

impl Widget for Pair {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// The key of a [`Pair`]'s first property.
struct First;

/// The key of a [`Pair`]'s second property.
struct Second;

fn set_first(pair: &mut Pair, value: u8) -> Dirty {
    pair.first = value;
    Dirty::Paint
}

fn set_second(pair: &mut Pair, value: u8) -> Dirty {
    pair.second = value;
    Dirty::Paint
}

#[test]
fn a_fixed_widget_value_after_a_binding_of_the_same_key_wins() {
    let (value, set_value) = signal_local(1u8);
    let second = value.clone();
    let (mut tree, queue, root) = mount_root(
        Element::new(Pair::default())
            .bind(First, move || value.get(), set_first)
            .bind(Second, move || second.get(), set_second)
            .bind(First, crate::element::Value::Static(9), set_first),
    );
    settle(&mut tree, &queue);
    set_value.set(2);
    settle(&mut tree, &queue);

    let pair = tree.widget_mut::<Pair>(root).expect("the root is a pair");
    assert_eq!(pair.first, 9, "the later fixed value replaced the binding");
    assert_eq!(pair.second, 2, "a binding of another key stays");
}

#[test]
fn a_widget_binding_after_a_binding_of_the_same_key_replaces_it() {
    let (early, set_early) = signal_local(1u8);
    let (late, _set_late) = signal_local(5u8);
    let (mut tree, queue, root) = mount_root(
        Element::new(Pair::default())
            .bind(First, move || early.get(), set_first)
            .bind(First, move || late.get(), set_first),
    );
    settle(&mut tree, &queue);
    set_early.set(7);
    settle(&mut tree, &queue);

    assert_eq!(
        tree.widget_mut::<Pair>(root).map(|pair| pair.first),
        Some(5)
    );
}

#[test]
fn explicit_default_values_and_equal_bindings_remain_authored_without_extra_fields() {
    use crate::geometry::Size;
    use crate::style::{PropSet, StyleField};

    let (width, set_width) = signal_local(Length::Auto);
    let (mut tree, _queue, root) = mount_root(panel());
    tree.layout(Size {
        width: 200.0,
        height: 100.0,
    });
    assert_eq!(tree.inline_fields(root), Some(PropSet::default()));

    let mut column = PropSet::default();
    column.insert(StyleField::Direction);
    let (tree, _queue, root) = mount_root(panel().column());
    assert_eq!(tree.inline_fields(root), Some(column));

    let (mut tree, queue, root) = mount_root(
        panel().child(
            panel()
                .row()
                .absolute()
                .width(move || width.get())
                .opacity(1.0),
        ),
    );
    let child = tree.children(root).unwrap()[0];
    let mut expected = PropSet::default();
    for field in [
        StyleField::Direction,
        StyleField::Position,
        StyleField::Width,
        StyleField::Opacity,
    ] {
        expected.insert(field);
    }
    assert_eq!(tree.inline_fields(child), Some(expected));
    settle(&mut tree, &queue);
    set_width.set(Length::px(30.0));
    settle(&mut tree, &queue);
    set_width.set(Length::Auto);
    settle(&mut tree, &queue);
    assert_eq!(tree.inline_fields(child), Some(expected));
    assert_eq!(tree.style(child).unwrap().layout.width, Length::Auto);
}

#[test]
fn child_patches_keep_explicit_fields_and_later_mounted_bindings() {
    use crate::style::StyleField;

    let (height, _) = signal_local(Length::px(26.0));
    let layout = panel()
        .child(panel().height(move || height.get()))
        .style_children(|style, patch| {
            if style.layout.width == Length::Auto {
                patch.width(Length::px(12.0)).height(Length::px(18.0))
            } else {
                patch
            }
        })
        .child(panel().width(Length::px(33.0)));
    let (mut tree, queue, root) = mount_root(layout);
    let existing = tree.children(root).unwrap()[0];
    let later = tree.children(root).unwrap()[1];
    let fields = tree.inline_fields(existing).unwrap();
    assert!(fields.contains(StyleField::Width));
    assert!(fields.contains(StyleField::Height));
    assert!(
        !tree
            .inline_fields(later)
            .unwrap()
            .contains(StyleField::Height)
    );
    settle(&mut tree, &queue);
    assert_eq!(tree.style(existing).unwrap().layout.width, Length::px(12.0));
    assert_eq!(
        tree.style(existing).unwrap().layout.height,
        Length::px(26.0)
    );
    assert_eq!(tree.style(later).unwrap().layout.width, Length::px(33.0));
}
