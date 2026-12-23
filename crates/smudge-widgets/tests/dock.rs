//! Dock workspaces, retained content, tab interaction, split resizing and
//! panel dragging.

use smudge_core::theme::ColorScheme;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{Politeness, Role, SemanticsNode};
use smudge_core::style::{Direction, WritingDirection, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::TextScale;
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::{FrameReport, Harness};
use smudge_text::{TextSystem, label};
use smudge_widgets::dock::{Branch, DockExt, DockLayout, DockNode, DockPanel, Zone, dock};

type Counts = Rc<RefCell<HashMap<String, usize>>>;

/// The height of a dock's tab strips, in logical pixels.
const STRIP: f32 = 36.0;

#[derive(Clone, Default)]
struct Builds {
    factories: Counts,
    content: Counts,
    cleanup: Counts,
}

impl Builds {
    fn panel(&self, key: &str) -> DockPanel {
        self.panel_titled(key, key)
    }

    /// Builds the panel for `key` under another title, for a dock that
    /// shares the key with another one.
    fn panel_titled(&self, key: &str, title: &str) -> DockPanel {
        *self
            .factories
            .borrow_mut()
            .entry(key.to_owned())
            .or_default() += 1;
        let key = key.to_owned();
        let title = title.to_owned();
        let content = Rc::clone(&self.content);
        let cleanup = Rc::clone(&self.cleanup);
        let value = RwSignal::new(0_u32);
        DockPanel::new(title, move || {
            *content.borrow_mut().entry(key.clone()).or_default() += 1;
            let cleaned = key.clone();
            Owner::on_cleanup(move || {
                *cleanup.borrow_mut().entry(cleaned).or_default() += 1;
            });
            let pressed = value.clone();
            panel()
                .background(ColorToken::SURFACE)
                .role(Role::Button)
                .accessible_label(format!("Content {key}"))
                .accessible_value(move || value.get().to_string())
                .focusable()
                .on_press(move || pressed.update(|value| *value += 1))
                .child(label(format!("{key} content")).padding(px(12.0)))
        })
    }

    fn assert_once(&self, keys: &[&str]) {
        for key in keys {
            assert_eq!(self.factories.borrow().get(*key), Some(&1), "factory {key}");
            assert_eq!(self.content.borrow().get(*key), Some(&1), "content {key}");
        }
        assert_eq!(self.factories.borrow().len(), keys.len());
        assert_eq!(self.content.borrow().len(), keys.len());
    }
}

fn group(keys: &[&str], active: &str) -> DockNode {
    DockNode::Group {
        panels: keys.iter().map(|key| (*key).to_owned()).collect(),
        active: active.to_owned(),
    }
}

fn layout(keys: &[&str], active: &str) -> DockLayout {
    DockLayout::new(group(keys, active)).expect("the group has unique keys")
}

fn nested_layout() -> DockLayout {
    DockLayout::new(DockNode::Split {
        direction: Direction::Row,
        inline_order: false,
        ratio: 0.3,
        first: Box::new(group(&["Files"], "Files")),
        second: Box::new(DockNode::Split {
            direction: Direction::Column,
            inline_order: false,
            ratio: 0.6,
            first: Box::new(group(&["Editor", "Search"], "Editor")),
            second: Box::new(group(&["Log"], "Log")),
        }),
    })
    .expect("the nested layout has unique keys")
}

fn window(layout: RwSignal<DockLayout>, builds: Builds) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        dock(layout, move |key| builds.panel(key))
            .width(pct(100.0))
            .height(pct(100.0))
            .background(ColorToken::SURFACE)
    });
    harness.settle();
    harness
}

/// A window of `width` by `height` holding two groups side by side, whose
/// spans the zone bands clamp differently.
fn banded(width: f32, height: f32) -> (Harness, RwSignal<DockLayout>) {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(split_layout());
    let edits = model.clone();
    let mut harness = Harness::new(width, height, 1.0, move || {
        dock(edits, |key| DockPanel::new(key.to_owned(), panel))
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.settle();
    (harness, model)
}

fn split_layout() -> DockLayout {
    DockLayout::new(DockNode::Split {
        direction: Direction::Row,
        inline_order: false,
        ratio: 0.5,
        first: Box::new(group(&["One"], "One")),
        second: Box::new(group(&["Two"], "Two")),
    })
    .expect("the panel keys are unique")
}

fn named(harness: &mut Harness, role: Role, name: &str) -> SemanticsNode {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role && node.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the dock shows {role:?} named {name:?}"))
}

fn shows(harness: &mut Harness, role: Role, name: &str) -> bool {
    harness
        .app()
        .semantics_nodes()
        .iter()
        .any(|node| node.role == role && node.label.as_deref() == Some(name))
}

fn middle(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) * 0.5,
        y: (node.bounds.y0 + node.bounds.y1) * 0.5,
    }
}

fn press_tab(harness: &mut Harness, name: &str) {
    let tab = named(harness, Role::Tab, name);
    harness.click(Point {
        x: tab.bounds.x0 + 8.0,
        y: middle(&tab).y,
    });
    harness.settle();
}

fn first_ratio(layout: &RwSignal<DockLayout>) -> f32 {
    layout.read(|layout| match layout.root() {
        Some(DockNode::Split { ratio, .. }) => *ratio,
        _ => panic!("the layout has a root split"),
    })
}

#[test]
fn nested_splits_show_each_groups_active_panel_and_build_every_key() {
    let builds = Builds::default();
    let mut harness = window(RwSignal::new(nested_layout()), builds.clone());
    let nodes = harness.app().semantics_nodes();
    assert_eq!(
        nodes
            .iter()
            .filter(|node| node.role == Role::TabList)
            .count(),
        3
    );
    assert_eq!(
        nodes
            .iter()
            .filter(|node| node.role == Role::Splitter)
            .count(),
        2
    );
    for key in ["Files", "Editor", "Log"] {
        let content = named(&mut harness, Role::TabPanel, key);
        assert!(content.bounds.width() > 0.0 && content.bounds.height() > 0.0);
    }
    assert!(!shows(&mut harness, Role::TabPanel, "Search"));
    builds.assert_once(&["Files", "Editor", "Search", "Log"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn panel_titles_name_tabs_groups_and_close_requests_still_use_keys() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["files", "editor"], "files"));
    let edits = model.clone();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&requests);
    let mut harness = Harness::new(480.0, 180.0, 1.0, move || {
        dock(edits, |key| {
            DockPanel::new(
                if key == "files" {
                    "Project files"
                } else {
                    "Source editor"
                },
                panel,
            )
        })
        .on_close(move |key| {
            log.borrow_mut().push(key.to_owned());
            true
        })
        .width(pct(100.0))
        .height(pct(100.0))
    });
    harness.settle();
    assert!(shows(&mut harness, Role::Tab, "Project files"));
    assert!(shows(&mut harness, Role::Tab, "Source editor"));
    assert!(shows(&mut harness, Role::Group, "Project files"));
    assert!(shows(&mut harness, Role::TabPanel, "Project files"));
    assert!(shows(&mut harness, Role::Button, "Close Project files"));
    assert!(!shows(&mut harness, Role::Tab, "files"));
    assert!(!shows(&mut harness, Role::Tab, "editor"));
    press_tab(&mut harness, "Source editor");
    assert!(shows(&mut harness, Role::Group, "Source editor"));
    assert!(shows(&mut harness, Role::TabPanel, "Source editor"));
    let close = named(&mut harness, Role::Button, "Close Source editor");
    harness.click(middle(&close));
    harness.settle();
    assert_eq!(*requests.borrow(), ["editor"]);
    assert_eq!(model.get(), layout(&["files"], "files"));
    assert!(shows(&mut harness, Role::Group, "Project files"));
    harness.assert_matches_full_repaint();
}

#[test]
fn tab_presses_and_arrows_activate_without_rebuilding_or_visiting_close_buttons() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let original = named(&mut harness, Role::Tab, "One").id;
    press_tab(&mut harness, "Two");
    assert!(
        named(&mut harness, Role::Tab, "Two")
            .selected
            .unwrap_or(false)
    );
    assert!(shows(&mut harness, Role::TabPanel, "Two"));
    assert!(!shows(&mut harness, Role::TabPanel, "One"));

    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Three").focused);
    harness.press_key(Key::Home);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "One").focused);
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Three").focused);
    harness.press_key(Key::End);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Three").focused);
    assert_eq!(named(&mut harness, Role::Tab, "One").id, original);
    model.read(|layout| {
        assert!(matches!(layout.root(), Some(DockNode::Group { active, .. }) if active == "Three"));
    });
    builds.assert_once(&["One", "Two", "Three"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn tab_enters_the_strip_once_at_the_active_tab_then_moves_into_its_content() {
    let mut harness = window(
        RwSignal::new(layout(&["One", "Two"], "Two")),
        Builds::default(),
    );
    harness.press_key(Key::Tab);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Two").focused);
    harness.press_key(Key::Tab);
    harness.settle();
    assert!(named(&mut harness, Role::Button, "Content Two").focused);
    harness.press_key_with(
        Key::Tab,
        smudge_core::input::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Two").focused);
}

#[test]
fn moves_reorders_and_layout_replacements_keep_panel_state_and_focus() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let content = named(&mut harness, Role::Button, "Content One");
    harness.click(middle(&content));
    harness.settle();
    assert_eq!(
        named(&mut harness, Role::Button, "Content One")
            .value
            .as_deref(),
        Some("1")
    );

    model.update(|layout| {
        layout
            .move_panel("One", &[], Zone::Right)
            .expect("the root is a group")
    });
    harness.settle();
    let moved = named(&mut harness, Role::Button, "Content One");
    assert_eq!(moved.id, content.id);
    assert!(moved.focused);
    assert_eq!(moved.value.as_deref(), Some("1"));
    model.update(|layout| {
        layout
            .move_tab("Three", 0)
            .expect("the third panel is present");
        layout
            .activate("Three")
            .expect("the third panel is present");
        layout.set_ratio(&[], 0.25).expect("the root is a split");
    });
    harness.settle();
    harness.assert_matches_full_repaint();
    model.update(|layout| {
        layout
            .move_panel("One", &[Branch::First], Zone::Center)
            .expect("the first pane is a group")
    });
    harness.settle();
    assert!(matches!(model.get().root(), Some(DockNode::Group { .. })));
    assert_eq!(
        named(&mut harness, Role::Button, "Content One").id,
        content.id
    );
    assert!(named(&mut harness, Role::Button, "Content One").focused);
    harness.assert_matches_full_repaint();

    model.set(
        DockLayout::new(DockNode::Split {
            direction: Direction::Column,
            inline_order: false,
            ratio: 0.45,
            first: Box::new(group(&["One"], "One")),
            second: Box::new(group(&["Two", "Three"], "Two")),
        })
        .expect("all keys are unique"),
    );
    harness.settle();
    let replaced = named(&mut harness, Role::Button, "Content One");
    assert_eq!(replaced.id, content.id);
    assert!(replaced.focused);
    assert_eq!(replaced.value.as_deref(), Some("1"));
    harness.click(middle(&replaced));
    harness.settle();
    assert_eq!(
        named(&mut harness, Role::Button, "Content One")
            .value
            .as_deref(),
        Some("2")
    );
    builds.assert_once(&["One", "Two", "Three"]);
    assert!(builds.cleanup.borrow().is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_held_divider_drag_and_external_ratio_changes_update_the_same_layout() {
    let model = RwSignal::new(nested_layout());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let divider = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Splitter && node.bounds.height() > node.bounds.width())
        .expect("the root has a vertical divider");
    let start = middle(&divider);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 100.0,
        y: start.y,
    });
    harness.settle();
    let after = first_ratio(&model);
    assert!((after - (0.3 + 100.0 / 480.0)).abs() < 0.002);
    assert_eq!(harness.app().focused(), Some(divider.id));
    harness.move_to(Point {
        x: start.x + 140.0,
        y: start.y,
    });
    harness.settle();
    assert!((first_ratio(&model) - (0.3 + 140.0 / 480.0)).abs() < 0.002);
    harness.button_up(Point {
        x: start.x + 140.0,
        y: start.y,
    });
    model.update(|layout| layout.set_ratio(&[], 0.2).expect("the root is a split"));
    harness.settle();
    let updated = harness
        .app()
        .semantics_node(divider.id)
        .expect("the divider was retained");
    assert!((updated.bounds.x0 - 96.0).abs() < 0.1);
    assert_eq!(first_ratio(&model), 0.2);

    let nested = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Splitter && node.bounds.width() > node.bounds.height())
        .expect("the second pane has a horizontal divider");
    let start = middle(&nested);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x,
        y: start.y - 30.0,
    });
    harness.button_up(Point {
        x: start.x,
        y: start.y - 30.0,
    });
    harness.settle();
    model.read(|layout| {
        let Some(DockNode::Split { second, ratio, .. }) = layout.root() else {
            panic!("the root remains split")
        };
        assert_eq!(*ratio, 0.2);
        assert!(matches!(second.as_ref(), DockNode::Split { ratio, .. } if *ratio < 0.6));
    });
    builds.assert_once(&["Files", "Editor", "Search", "Log"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn close_buttons_respect_veto_and_close_policy_without_activating_an_inactive_tab() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two", "Locked"], "One"));
    let edits = model.clone();
    let allowed = Rc::new(Cell::new(false));
    let can_close = Rc::clone(&allowed);
    let requests = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&requests);
    let builds = Builds::default();
    let count = builds.clone();
    let mut harness = Harness::new(480.0, 180.0, 1.0, move || {
        dock(edits, move |key| count.panel(key).closable(key != "Locked"))
            .on_close(move |key| {
                log.borrow_mut().push(key.to_owned());
                can_close.get()
            })
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.settle();
    let one = named(&mut harness, Role::Button, "Content One");
    harness.click(middle(&one));
    harness.settle();
    assert!(!shows(&mut harness, Role::Button, "Close Locked"));
    let close = named(&mut harness, Role::Button, "Close Two");
    harness.click(middle(&close));
    harness.settle();
    assert!(shows(&mut harness, Role::Tab, "Two"));
    assert!(named(&mut harness, Role::Button, "Content One").focused);
    assert!(
        named(&mut harness, Role::Tab, "One")
            .selected
            .unwrap_or(false)
    );

    allowed.set(true);
    harness.click(middle(&close));
    harness.settle();
    assert!(!shows(&mut harness, Role::Tab, "Two"));
    assert!(named(&mut harness, Role::Button, "Content One").focused);
    assert_eq!(builds.cleanup.borrow().get("Two"), Some(&1));
    assert_eq!(*requests.borrow(), ["Two", "Two"]);
    model.update(|layout| {
        layout
            .close("Locked")
            .expect("application edits can remove nonclosable panels")
    });
    harness.settle();
    assert_eq!(requests.borrow().len(), 2);
    harness.assert_matches_full_repaint();
}

#[test]
fn closing_the_last_panel_disposes_it_and_reopening_builds_fresh_content() {
    let model = RwSignal::new(layout(&["One"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let old = named(&mut harness, Role::Button, "Content One").id;
    let close = named(&mut harness, Role::Button, "Close One");
    harness.click(middle(&close));
    harness.settle();
    assert!(model.get().root().is_none());
    assert!(!shows(&mut harness, Role::Tab, "One"));
    assert_eq!(builds.cleanup.borrow().get("One"), Some(&1));
    harness.assert_matches_full_repaint();
    model.update(|layout| layout.add("One", &[]).expect("the layout is empty"));
    harness.settle();
    assert_ne!(named(&mut harness, Role::Button, "Content One").id, old);
    assert_eq!(builds.factories.borrow().get("One"), Some(&2));
    assert_eq!(builds.content.borrow().get("One"), Some(&2));
    assert_eq!(
        named(&mut harness, Role::Button, "Content One")
            .value
            .as_deref(),
        Some("0")
    );
}

#[test]
fn closing_active_tabs_selects_neighbors_then_collapses_the_group_without_rebuilding() {
    let model = RwSignal::new(
        DockLayout::new(DockNode::Split {
            direction: Direction::Row,
            inline_order: false,
            ratio: 0.5,
            first: Box::new(group(&["One", "Two", "Three"], "Two")),
            second: Box::new(group(&["Four"], "Four")),
        })
        .expect("the panel names are unique"),
    );
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let surviving = named(&mut harness, Role::Button, "Content Four").id;
    for (closed, next) in [("Two", "Three"), ("Three", "One"), ("One", "Four")] {
        let close = named(&mut harness, Role::Button, &format!("Close {closed}"));
        harness.click(middle(&close));
        harness.settle();
        assert!(!shows(&mut harness, Role::Tab, closed));
        assert!(
            named(&mut harness, Role::Tab, next)
                .selected
                .unwrap_or(false)
        );
        assert!(shows(&mut harness, Role::TabPanel, next));
        assert_eq!(builds.cleanup.borrow().get(closed), Some(&1));
        harness.assert_matches_full_repaint();
    }
    assert!(matches!(model.get().root(), Some(DockNode::Group { .. })));
    assert_eq!(
        named(&mut harness, Role::Button, "Content Four").id,
        surviving
    );
    builds.assert_once(&["One", "Two", "Three", "Four"]);
}

#[test]
fn a_dock_created_before_mounting_retains_its_panels_across_group_moves() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let builds = Builds::default();
    let count = builds.clone();
    let workspace = dock(model.clone(), move |key| count.panel(key))
        .width(pct(100.0))
        .height(pct(100.0));
    let mut harness = Harness::new(480.0, 180.0, 1.0, move || workspace);
    harness.settle();
    let content = named(&mut harness, Role::Button, "Content One");
    harness.click(middle(&content));
    harness.settle();
    model.update(|layout| {
        layout
            .move_panel("One", &[], Zone::Right)
            .expect("the root is a group")
    });
    harness.settle();
    let moved = named(&mut harness, Role::Button, "Content One");
    assert_eq!(moved.id, content.id);
    assert!(moved.focused);
    harness.click(middle(&moved));
    harness.settle();
    assert_eq!(
        named(&mut harness, Role::Button, "Content One")
            .value
            .as_deref(),
        Some("2")
    );
    builds.assert_once(&["One", "Two"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn custom_empty_content_mounts_only_while_the_layout_is_empty() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(DockLayout::default());
    let edits = model.clone();
    let empty_builds = Rc::new(Cell::new(0));
    let count = Rc::clone(&empty_builds);
    let mut harness = Harness::new(300.0, 140.0, 1.0, move || {
        dock(edits, |_| DockPanel::new("One", || label("One content")))
            .width(pct(100.0))
            .height(pct(100.0))
            .empty(move || {
                count.set(count.get() + 1);
                panel().role(Role::Group).accessible_label("Open a file")
            })
    });
    harness.settle();
    assert!(shows(&mut harness, Role::Group, "Open a file"));
    assert_eq!(empty_builds.get(), 1);
    model.update(|layout| layout.add("One", &[]).expect("the layout is empty"));
    harness.settle();
    assert!(!shows(&mut harness, Role::Group, "Open a file"));
    model.update(|layout| layout.close("One").expect("the panel is present"));
    harness.settle();
    assert!(shows(&mut harness, Role::Group, "Open a file"));
    assert_eq!(empty_builds.get(), 2);
    harness.assert_matches_full_repaint();
}

fn assert_tab_inside_its_strip(harness: &mut Harness, key: &str) {
    let tab = named(harness, Role::Tab, key);
    let nodes = harness.app().semantics_nodes();
    let mut parent = tab.parent;
    let strip = loop {
        let ancestor = nodes
            .iter()
            .find(|node| Some(node.id) == parent)
            .expect("the tab belongs to a scrollable strip");
        if ancestor.role == Role::ScrollView {
            break ancestor;
        }
        parent = ancestor.parent;
    };
    assert!(
        tab.bounds.x0 >= strip.bounds.x0 - 0.01 && tab.bounds.x1 <= strip.bounds.x1 + 0.01,
        "{key}: {:?}, strip bounds {:?}",
        tab.bounds,
        strip.bounds
    );
}

#[test]
fn initial_and_external_activation_reveal_overflowing_tabs_in_every_group_without_focus() {
    check_overflowing_tabs(WritingDirection::LeftToRight);
}

#[test]
fn initial_and_external_activation_reveal_overflowing_rtl_tabs() {
    check_overflowing_tabs(WritingDirection::RightToLeft);
}

fn check_overflowing_tabs(direction: WritingDirection) {
    TextSystem::bundled_only().install();
    let keys = |prefix: &str| {
        (0..8)
            .map(|at| format!("{prefix} {at}"))
            .collect::<Vec<_>>()
    };
    let model = RwSignal::new(
        DockLayout::new(DockNode::Split {
            direction: Direction::Row,
            inline_order: false,
            ratio: 0.5,
            first: Box::new(DockNode::Group {
                panels: keys("Left"),
                active: "Left 7".into(),
            }),
            second: Box::new(DockNode::Group {
                panels: keys("Right"),
                active: "Right 7".into(),
            }),
        })
        .expect("the panel names are unique"),
    );
    let edits = model.clone();
    let mut harness = Harness::new(400.0, 180.0, 1.0, move || {
        panel()
            .column()
            .child(
                dock(edits, |key| DockPanel::new(key, panel))
                    .width(pct(100.0))
                    .height(px(120.0))
                    .shrink(0.0),
            )
            .child(
                panel()
                    .height(px(40.0))
                    .focusable()
                    .role(Role::Button)
                    .accessible_label("Outside"),
            )
    });
    harness.app().set_writing_direction(direction);
    harness.frame();
    assert_tab_inside_its_strip(&mut harness, "Left 7");
    assert_tab_inside_its_strip(&mut harness, "Right 7");
    let outside = named(&mut harness, Role::Button, "Outside");
    harness.click(middle(&outside));
    harness.settle();
    model.update(|layout| {
        layout.activate("Left 0").expect("the tab exists");
        layout.activate("Right 0").expect("the tab exists");
    });
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "Left 0");
    assert_tab_inside_its_strip(&mut harness, "Right 0");
    assert_eq!(harness.app().focused(), Some(outside.id));
    model.update(|layout| {
        layout.activate("Left 7").expect("the tab exists");
        layout.activate("Right 7").expect("the tab exists");
    });
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "Left 7");
    assert_tab_inside_its_strip(&mut harness, "Right 7");
    harness.app().set_viewport(
        Size {
            width: 320.0,
            height: 180.0,
        },
        1.0,
    );
    harness.frame();
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "Left 7");
    assert_tab_inside_its_strip(&mut harness, "Right 7");
    assert_eq!(harness.app().focused(), Some(outside.id));
    harness.assert_matches_full_repaint();
}

#[test]
fn moving_a_group_and_activating_its_tab_in_one_edit_reveals_the_new_tab() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(
        DockLayout::new(DockNode::Split {
            direction: Direction::Row,
            inline_order: false,
            ratio: 0.5,
            first: Box::new(group(&["Left"], "Left")),
            second: Box::new(group(
                &[
                    "Right 0", "Right 1", "Right 2", "Right 3", "Right 4", "Right 5", "Right 6",
                    "Right 7",
                ],
                "Right 7",
            )),
        })
        .expect("the panel names are unique"),
    );
    let edits = model.clone();
    let mut harness = Harness::new(400.0, 180.0, 1.0, move || {
        dock(edits, |key| DockPanel::new(key, panel))
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.settle();
    for (ratio, active) in [(0.7, "Right 5"), (0.2, "Right 7"), (0.35, "Right 0")] {
        model.update(|layout| {
            layout.set_ratio(&[], ratio).expect("the root is split");
            layout.activate(active).expect("the right tab exists");
        });
        harness.settle();
        assert_tab_inside_its_strip(&mut harness, active);
        assert_eq!(harness.app().focused(), None);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_tab_wider_than_its_strip_reveals_its_leading_edge() {
    let long = "A panel title that is much wider than its narrow tab strip";
    let model = RwSignal::new(layout(&["One", long, "Last"], long));
    TextSystem::bundled_only().install();
    let edits = model.clone();
    let mut harness = Harness::new(160.0, 140.0, 1.0, move || {
        dock(edits, |key| DockPanel::new(key, panel))
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.settle();
    let assert_leading_edge = |harness: &mut Harness| {
        let tab = named(harness, Role::Tab, long);
        let strip = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::ScrollView)
            .expect("the group has a scrollable strip");
        assert!(tab.bounds.width() > strip.bounds.width());
        assert!(
            (tab.bounds.x0 - strip.bounds.x0).abs() < 0.01,
            "tab {:?}, strip {:?}",
            tab.bounds,
            strip.bounds
        );
        assert!(tab.bounds.x1 > strip.bounds.x1);
    };
    assert_leading_edge(&mut harness);
    model.update(|layout| layout.activate("Last").expect("the last tab exists"));
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "Last");
    model.update(|layout| layout.activate(long).expect("the long tab exists"));
    harness.settle();
    assert_leading_edge(&mut harness);
    assert_eq!(harness.app().focused(), None);
    harness.assert_matches_full_repaint();
}

#[test]
fn manually_scrolling_a_strip_does_not_keep_snapping_back_to_the_active_tab() {
    let model = RwSignal::new(layout(&["One", "Two", "Three", "Four", "Five"], "Five"));
    let mut harness = window(model.clone(), Builds::default());
    harness.app().set_viewport(
        Size {
            width: 180.0,
            height: 240.0,
        },
        1.0,
    );
    harness.frame();
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "Five");
    let before = named(&mut harness, Role::Tab, "Five").bounds.x1;
    harness.move_to(Point { x: 50.0, y: 15.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: -60.0, y: 0.0 },
    });
    harness.settle();
    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.frame();
    harness.settle();
    let after = named(&mut harness, Role::Tab, "Five").bounds.x1;
    assert!(after > before + 20.0, "before={before}, after={after}");
    model.update(|layout| layout.activate("One").expect("the first tab exists"));
    harness.settle();
    assert_tab_inside_its_strip(&mut harness, "One");
    harness.assert_matches_full_repaint();
}

fn themed(scheme: ColorScheme) -> Harness {
    let mut harness = window(RwSignal::new(nested_layout()), Builds::default());
    harness.app().set_color_scheme(Some(scheme));
    harness.settle();
    harness
}

#[test]
fn a_nested_workspace_in_the_light_theme() {
    insta::assert_binary_snapshot!(".png", themed(ColorScheme::Light).png());
}

#[test]
fn a_nested_workspace_in_the_dark_theme() {
    insta::assert_binary_snapshot!(".png", themed(ColorScheme::Dark).png());
}

fn hold(harness: &mut Harness, from: Point, to: Point) {
    harness.button_down(from);
    harness.move_to(to);
    harness.frame();
}

fn drag(harness: &mut Harness, from: Point, to: Point) {
    drag_via(harness, from, to, to);
}

fn drag_via(harness: &mut Harness, from: Point, via: Point, to: Point) {
    harness.button_down(from);
    harness.move_to(via);
    harness.frame();
    if to != via {
        harness.move_to(to);
        harness.frame();
    }
    harness.button_up(to);
    harness.frame();
    harness.settle();
}

fn tab_center(harness: &mut Harness, key: &str) -> Point {
    let tab = named(harness, Role::Tab, key).bounds;
    Point {
        x: (tab.x0 + tab.x1) * 0.5,
        y: (tab.y0 + tab.y1) * 0.5,
    }
}

fn tab_edge(harness: &mut Harness, key: &str, from_start: bool) -> Point {
    let tab = named(harness, Role::Tab, key).bounds;
    Point {
        x: if from_start {
            tab.x0 + 8.0
        } else {
            tab.x1 - 8.0
        },
        y: (tab.y0 + tab.y1) * 0.5,
    }
}

fn blend(base: Color, over: Color, opacity: f32) -> [u8; 4] {
    let mix = |over: u8, base: u8| {
        (f32::from(over) * opacity + f32::from(base) * (1.0 - opacity)).round() as u8
    };
    [
        mix(over.r, base.r),
        mix(over.g, base.g),
        mix(over.b, base.b),
        255,
    ]
}

fn assert_shade(harness: &Harness, at: (u32, u32), expected: [u8; 4]) {
    let pixel = harness
        .pixel(at.0, at.1)
        .unwrap_or_else(|| panic!("the window covers {at:?}"));
    for (channel, want) in pixel.iter().zip(expected) {
        assert!(
            (i16::from(*channel) - i16::from(want)).abs() <= 3,
            "the pixel at {at:?} is {pixel:?}, near {expected:?}"
        );
    }
}

/// Asserts that a frame repainted only inside `allowed`, which proves a
/// zone-to-zone move damages the two rectangles and the preview, not the
/// groups around them.
fn assert_damage_within(report: &FrameReport, allowed: Rect) {
    assert!(!report.full, "a zone change repaints no full frame");
    for rect in &report.damage {
        let within = rect.x as f32 >= allowed.x0
            && rect.y as f32 >= allowed.y0
            && rect.x + rect.width <= allowed.x1 as u32
            && rect.y + rect.height <= allowed.y1 as u32;
        assert!(
            within,
            "a zone change repaints {rect:?}, which leaves {allowed:?}"
        );
    }
}

#[test]
fn a_drop_in_each_zone_gives_the_layout_move_panel_gives_and_keeps_panels_mounted() {
    let initial = DockLayout::new(DockNode::Split {
        direction: Direction::Row,
        inline_order: false,
        ratio: 0.5,
        first: Box::new(group(&["One"], "One")),
        second: Box::new(group(&["Two", "Three"], "Two")),
    })
    .expect("the panel keys are unique");
    let model = RwSignal::new(initial.clone());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let original = named(&mut harness, Role::TabPanel, "One").id;
    let bounds = named(&mut harness, Role::Group, "Two").bounds;
    let content = Rect {
        x0: bounds.x0,
        x1: bounds.x1,
        y0: bounds.y0 + STRIP,
        y1: bounds.y1,
    };
    let mid_x = (content.x0 + content.x1) * 0.5;
    let mid_y = (content.y0 + content.y1) * 0.5;
    let from = tab_center(&mut harness, "One");
    let drops = [
        (Zone::Center, Point { x: mid_x, y: mid_y }),
        (
            Zone::Left,
            Point {
                x: content.x0 + 5.0,
                y: mid_y,
            },
        ),
        (
            Zone::Right,
            Point {
                x: content.x1 - 5.0,
                y: mid_y,
            },
        ),
        (
            Zone::Top,
            Point {
                x: mid_x,
                y: content.y0 + 5.0,
            },
        ),
        (
            Zone::Bottom,
            Point {
                x: mid_x,
                y: content.y1 - 5.0,
            },
        ),
        (
            Zone::Center,
            Point {
                x: content.x1 - 20.0,
                y: bounds.y0 + STRIP / 2.0,
            },
        ),
    ];
    for (zone, to) in drops {
        drag(&mut harness, from, to);
        let mut expected = initial.clone();
        expected
            .move_panel("One", &[Branch::Second], zone)
            .expect("the panel and the group exist");
        assert_eq!(model.get(), expected, "a drop at {to:?} lands in {zone:?}");
        model.set(initial.clone());
        harness.settle();
    }
    let from_two = tab_center(&mut harness, "Two");
    let own_center = Point { x: mid_x, y: mid_y };
    drag(&mut harness, from_two, own_center);
    assert_eq!(
        model.get(),
        initial,
        "a drop on the own group's center does nothing"
    );
    assert_eq!(named(&mut harness, Role::TabPanel, "One").id, original);
    builds.assert_once(&["One", "Two", "Three"]);
    assert!(builds.cleanup.borrow().is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_dock_in_a_pinned_row_lights_the_zone_below_its_strip() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(split_layout());
    let edits = model.clone();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        let row = dock(edits, |key| DockPanel::new(key.to_owned(), panel));
        panel()
            .column()
            .pin_child(|| Some((1, 40.0)))
            .child(panel().height(px(700.0)).shrink(0.0))
            .child(row.width(pct(100.0)).height(px(200.0)).shrink(0.0))
    });
    harness.settle();
    let target = named(&mut harness, Role::Group, "Two").bounds;
    assert_eq!(target.y0, 40.0);
    let from = tab_center(&mut harness, "One");
    let to = Point {
        x: (target.x0 + target.x1) * 0.5,
        y: target.y0 + STRIP + 5.0,
    };
    drag(&mut harness, from, to);
    let mut expected = split_layout();
    expected
        .move_panel("One", &[Branch::Second], Zone::Top)
        .expect("the panel and the group exist");
    assert_eq!(model.get(), expected);
}

#[test]
fn small_groups_band_their_edges_with_the_floor_and_the_cap() {
    let (mut cap, cap_model) = banded(192.0, 60.0);
    let target = named(&mut cap, Role::Group, "Two").bounds;
    let from = tab_center(&mut cap, "One");
    drag(
        &mut cap,
        from,
        Point {
            x: target.x0 + 20.0,
            y: target.y0 + STRIP + 12.0,
        },
    );
    let mut expected = split_layout();
    expected
        .move_panel("One", &[Branch::Second], Zone::Center)
        .expect("the panel and the group exist");
    assert_eq!(
        cap_model.get(),
        expected,
        "20 pixels into a 24 pixel span clears the capped band"
    );
    cap.assert_matches_full_repaint();

    let (mut floor, floor_model) = banded(240.0, 136.0);
    let target = named(&mut floor, Role::Group, "Two").bounds;
    let from = tab_center(&mut floor, "One");
    drag(
        &mut floor,
        from,
        Point {
            x: target.x0 + 20.0,
            y: target.y0 + STRIP + 50.0,
        },
    );
    let mut expected = split_layout();
    expected
        .move_panel("One", &[Branch::Second], Zone::Left)
        .expect("the panel and the group exist");
    assert_eq!(
        floor_model.get(),
        expected,
        "20 pixels into a 100 pixel span sits inside the floored band"
    );
    floor.assert_matches_full_repaint();
}

#[test]
fn a_drag_along_a_strips_tabs_reorders_without_rebuilding() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let original = named(&mut harness, Role::TabPanel, "One").id;
    let from_one = tab_center(&mut harness, "One");
    let two_right = tab_edge(&mut harness, "Two", false);
    drag(&mut harness, from_one, two_right);
    assert_eq!(model.get(), layout(&["Two", "One", "Three"], "One"));
    let from_three = tab_center(&mut harness, "Three");
    let two_left = tab_edge(&mut harness, "Two", true);
    drag(&mut harness, from_three, two_left);
    assert_eq!(model.get(), layout(&["Three", "Two", "One"], "Three"));
    let via_content = Point { x: 240.0, y: 120.0 };
    let from_one = tab_center(&mut harness, "One");
    let two_left = tab_edge(&mut harness, "Two", true);
    drag_via(&mut harness, from_one, via_content, two_left);
    assert_eq!(
        model.get(),
        layout(&["Three", "One", "Two"], "One"),
        "a drag that lit a zone over the content still reorders on a tab"
    );
    let from_one = tab_center(&mut harness, "One");
    let one_left = tab_edge(&mut harness, "One", true);
    drag_via(&mut harness, from_one, via_content, one_left);
    assert_eq!(
        model.get(),
        layout(&["Three", "One", "Two"], "One"),
        "a release on the dragged tab itself moves nothing"
    );
    let from_two = tab_center(&mut harness, "Two");
    drag(
        &mut harness,
        from_two,
        Point {
            x: 440.0,
            y: STRIP / 2.0,
        },
    );
    assert_eq!(
        model.get(),
        layout(&["Three", "One", "Two"], "Two"),
        "a release on the strip beside the tabs moves nothing"
    );
    model.update(|layout| layout.activate("One").expect("the tab exists"));
    harness.settle();
    assert_eq!(named(&mut harness, Role::TabPanel, "One").id, original);
    builds.assert_once(&["One", "Two", "Three"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn escape_and_a_release_outside_the_window_leave_the_layout_alone() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two"], "Two"));
    let builds = Builds::default();
    let edits = model.clone();
    let factory = builds.clone();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        panel()
            .row()
            .child(
                dock(edits, move |key| factory.panel(key))
                    .width(px(300.0))
                    .height(pct(100.0)),
            )
            .child(
                panel()
                    .grow(1.0)
                    .focusable()
                    .role(Role::Button)
                    .accessible_label("Outside"),
            )
    });
    harness.settle();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let accent = Theme::light().color(ColorToken::ACCENT);
    let before = model.get();
    let base = [surface.r, surface.g, surface.b, surface.a];
    let probe = (60_u32, 200_u32);
    let from = tab_center(&mut harness, "Two");
    drag(&mut harness, from, Point { x: 500.0, y: 120.0 });
    assert_eq!(
        model.get(),
        before,
        "a release outside the window cannot float a tab"
    );
    hold(&mut harness, from, Point { x: 150.0, y: 120.0 });
    assert_shade(&harness, probe, blend(surface, accent, 0.25));
    harness.move_to(Point { x: 450.0, y: 120.0 });
    harness.frame();
    assert_shade(&harness, probe, base);
    harness.event(InputEvent::pointer_left());
    harness.button_up(Point { x: 450.0, y: 120.0 });
    harness.settle();
    assert_eq!(
        model.get(),
        before,
        "the platform can deliver an outside release with its last in-window position"
    );
    hold(&mut harness, from, Point { x: 150.0, y: 120.0 });
    harness.move_to(Point { x: 450.0, y: 120.0 });
    harness.press_key(Key::Escape);
    harness.frame();
    harness.settle();
    assert_shade(&harness, probe, base);
    harness.button_up(Point { x: 150.0, y: 120.0 });
    harness.frame();
    harness.settle();
    assert_eq!(
        model.get(),
        before,
        "the release after a cancel drops nothing"
    );
    assert_eq!(
        named(&mut harness, Role::Button, "Content Two")
            .value
            .as_deref(),
        Some("0"),
        "the release after a cancel runs no press"
    );
    builds.assert_once(&["One", "Two"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_preview_names_the_panel_by_title_not_key() {
    TextSystem::bundled_only().install();
    let before = layout(&["files", "editor"], "files");
    let model = RwSignal::new(before.clone());
    let edits = model.clone();
    let mut harness = Harness::new(480.0, 180.0, 1.0, move || {
        dock(edits, |key| {
            DockPanel::new(
                if key == "files" {
                    "Project files"
                } else {
                    "Source editor"
                },
                panel,
            )
        })
        .width(pct(100.0))
        .height(pct(100.0))
    });
    harness.settle();
    let from = tab_center(&mut harness, "Project files");
    hold(&mut harness, from, Point { x: 240.0, y: 120.0 });
    let preview = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .map(|node| node.value)
        .unwrap_or_else(|| panic!("the drag shows a preview"));
    assert_eq!(preview.as_deref(), Some("Project files"));
    harness.press_key(Key::Escape);
    harness.frame();
    harness.settle();
    assert_eq!(model.get(), before);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_from_one_dock_never_lands_in_another() {
    TextSystem::bundled_only().install();
    let left = RwSignal::new(layout(&["One", "Two"], "One"));
    let right = RwSignal::new(layout(&["One", "Three"], "Three"));
    let builds = Builds::default();
    let (left_builds, right_builds) = (builds.clone(), builds.clone());
    let (left_model, right_model) = (left.clone(), right.clone());
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        panel()
            .row()
            .child(
                dock(left_model, move |key| left_builds.panel(key))
                    .width(px(240.0))
                    .height(pct(100.0)),
            )
            .child(
                dock(right_model, move |key| {
                    right_builds.panel_titled(key, if key == "One" { "Mirror" } else { key })
                })
                .width(px(240.0))
                .height(pct(100.0)),
            )
    });
    harness.settle();
    let before_right = right.get();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let from = tab_center(&mut harness, "One");
    let to = Point { x: 360.0, y: 120.0 };
    hold(&mut harness, from, to);
    assert_shade(&harness, (450, 200), base);
    harness.button_up(to);
    harness.frame();
    harness.settle();
    let from = tab_edge(&mut harness, "Two", true);
    let over_foreign_tab = tab_edge(&mut harness, "Three", false);
    hold(&mut harness, from, over_foreign_tab);
    assert_shade(&harness, (450, 200), base);
    harness.button_up(over_foreign_tab);
    harness.frame();
    harness.settle();
    assert_eq!(
        left.read(|layout| layout
            .floating()
            .iter()
            .map(|group| group.panel().to_owned())
            .collect::<Vec<_>>()),
        ["One", "Two"],
        "only the source dock floats its own tabs"
    );
    assert_eq!(
        right.get(),
        before_right,
        "the dock beside it refuses the payload"
    );
    for (key, times) in [("One", 2), ("Two", 1), ("Three", 1)] {
        assert_eq!(builds.factories.borrow().get(key), Some(&times), "{key}");
        assert_eq!(builds.content.borrow().get(key), Some(&times), "{key}");
    }
    assert_eq!(builds.factories.borrow().len(), 3);
    assert_eq!(builds.content.borrow().len(), 3);
    assert!(builds.cleanup.borrow().is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_hovering_drag_shows_a_translucent_accent_rectangle_for_each_zone() {
    let initial = DockLayout::new(DockNode::Split {
        direction: Direction::Row,
        inline_order: false,
        ratio: 0.5,
        first: Box::new(group(&["One"], "One")),
        second: Box::new(group(&["Two", "Three"], "Two")),
    })
    .expect("the panel keys are unique");
    let model = RwSignal::new(initial.clone());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    harness.settle();
    let bounds = named(&mut harness, Role::Group, "Two").bounds;
    let content = Rect {
        x0: bounds.x0,
        x1: bounds.x1,
        y0: bounds.y0 + STRIP,
        y1: bounds.y1,
    };
    let mid_x = (content.x0 + content.x1) * 0.5;
    let mid_y = (content.y0 + content.y1) * 0.5;
    let near = Point {
        x: content.x0 + 5.0,
        y: mid_y,
    };
    let far_side = Point {
        x: content.x1 - 5.0,
        y: mid_y,
    };
    let top_edge = Point {
        x: mid_x,
        y: content.y0 + 5.0,
    };
    let bottom_edge = Point {
        x: mid_x,
        y: content.y1 - 5.0,
    };
    let middle = Point { x: mid_x, y: mid_y };
    let surface = Theme::light().color(ColorToken::SURFACE);
    let accent = Theme::light().color(ColorToken::ACCENT);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let lit = blend(surface, accent, 0.25);
    let left_sample = ((content.x0 + 90.0) as u32, (mid_y + 45.0) as u32);
    let right_sample = ((content.x1 - 90.0) as u32, (mid_y + 45.0) as u32);
    let top_sample = (mid_x as u32, (content.y0 + 60.0) as u32);
    let bottom_sample = (mid_x as u32, (content.y1 - 40.0) as u32);
    let aside = harness.pixel(120, 150);
    let from = tab_center(&mut harness, "One");
    let over_tab = tab_center(&mut harness, "Two");

    hold(&mut harness, from, near);
    assert_shade(&harness, left_sample, lit);
    assert_shade(&harness, right_sample, base);
    harness.move_to(far_side);
    let report = harness.frame();
    assert_damage_within(&report, content);
    assert_shade(&harness, left_sample, base);
    assert_shade(&harness, right_sample, lit);
    assert_eq!(harness.pixel(120, 150), aside);
    harness.move_to(over_tab);
    harness.frame();
    assert_shade(&harness, right_sample, base);
    harness.move_to(far_side);
    harness.frame();
    assert_shade(&harness, left_sample, base);
    assert_shade(&harness, right_sample, lit);
    harness.move_to(top_edge);
    let report = harness.frame();
    assert_damage_within(&report, content);
    assert!(
        report.nodes_painted <= 4,
        "a zone change repaints the rectangle and the preview alone, not {} nodes",
        report.nodes_painted
    );
    assert_shade(&harness, top_sample, lit);
    assert_shade(&harness, left_sample, base);
    harness.move_to(bottom_edge);
    harness.frame();
    assert_shade(&harness, bottom_sample, lit);
    assert_shade(&harness, top_sample, base);
    harness.move_to(middle);
    harness.frame();
    assert_shade(&harness, left_sample, lit);
    assert_shade(&harness, right_sample, lit);
    harness.press_key(Key::Escape);
    harness.frame();
    harness.settle();
    assert_shade(&harness, left_sample, base);
    assert_shade(&harness, right_sample, base);
    assert_eq!(model.get(), initial);
    builds.assert_once(&["One", "Two", "Three"]);
    assert!(builds.cleanup.borrow().is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_resized_group_reclassifies_the_zone_under_a_still_pointer() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let edits = model.clone();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        dock(edits, |key| {
            DockPanel::new(key.to_owned(), || panel().background(ColorToken::SURFACE))
        })
        .width(pct(100.0))
        .height(pct(100.0))
    });
    harness.settle();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let accent = Theme::light().color(ColorToken::ACCENT);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let lit = blend(surface, accent, 0.25);
    let before = model.get();
    let from = tab_center(&mut harness, "One");
    hold(&mut harness, from, Point { x: 30.0, y: 138.0 });
    assert_shade(&harness, (60, 80), lit);
    assert_shade(&harness, (300, 80), base);
    harness.app().set_viewport(
        Size {
            width: 150.0,
            height: 240.0,
        },
        1.0,
    );
    harness.settle();
    assert_shade(&harness, (100, 80), lit);
    harness.press_key(Key::Escape);
    harness.frame();
    harness.settle();
    harness.button_up(Point { x: 30.0, y: 138.0 });
    harness.frame();
    harness.settle();
    assert_eq!(model.get(), before);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_whose_panel_is_removed_mid_drag_lights_no_zone_and_drops_nothing() {
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    harness.settle();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let accent = Theme::light().color(ColorToken::ACCENT);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let lit = blend(surface, accent, 0.25);
    let from = tab_center(&mut harness, "One");

    hold(&mut harness, from, Point { x: 30.0, y: 138.0 });
    assert_shade(&harness, (60, 80), lit);
    model.update(|layout| layout.close("One").expect("the tab exists"));
    harness.settle();
    assert_shade(&harness, (60, 80), base);
    harness.move_to(Point { x: 35.0, y: 138.0 });
    harness.frame();
    assert_shade(&harness, (60, 80), base);
    assert_shade(&harness, (300, 80), base);
    harness.button_up(Point { x: 35.0, y: 138.0 });
    harness.frame();
    harness.settle();
    assert_eq!(model.get(), layout(&["Two"], "Two"));
    assert_eq!(
        builds
            .cleanup
            .borrow()
            .get("One")
            .copied()
            .unwrap_or_default(),
        1,
        "removing the panel disposes the content the drag carried"
    );
    let counts = |key: &str| {
        (
            builds.factories.borrow().get(key).copied(),
            builds.content.borrow().get(key).copied(),
            builds.cleanup.borrow().get(key).copied(),
        )
    };
    assert_eq!(counts("One"), (Some(1), Some(1), Some(1)));
    assert_eq!(counts("Two"), (Some(1), Some(1), None));
    assert_eq!(builds.factories.borrow().len(), 2);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_sole_tab_dragged_over_its_own_edge_shows_no_split_and_drops_nothing() {
    let model = RwSignal::new(layout(&["One"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    harness.settle();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let accent = Theme::light().color(ColorToken::ACCENT);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let lit = blend(surface, accent, 0.25);
    let from = tab_center(&mut harness, "One");

    hold(&mut harness, from, Point { x: 30.0, y: 138.0 });
    assert_shade(&harness, (60, 80), base);
    assert_shade(&harness, (300, 80), base);
    harness.button_up(Point { x: 30.0, y: 138.0 });
    harness.frame();
    harness.settle();

    hold(&mut harness, from, Point { x: 240.0, y: 138.0 });
    assert_shade(&harness, (60, 80), lit);
    assert_shade(&harness, (300, 80), lit);
    harness.move_to(Point { x: 30.0, y: 138.0 });
    harness.frame();
    assert_shade(&harness, (60, 80), base);
    assert_shade(&harness, (300, 80), base);
    harness.button_up(Point { x: 30.0, y: 138.0 });
    harness.frame();
    harness.settle();
    assert_eq!(model.get(), layout(&["One"], "One"));
    builds.assert_once(&["One"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_over_a_strips_empty_tail_shows_no_rectangle() {
    let initial = split_layout();
    let model = RwSignal::new(initial.clone());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.frame();
    harness.settle();
    let surface = Theme::light().color(ColorToken::SURFACE);
    let base = [surface.r, surface.g, surface.b, surface.a];
    let from = tab_center(&mut harness, "One");
    let tab = named(&mut harness, Role::Tab, "Two").bounds;
    let tail = Point {
        x: tab.x1 + 40.0,
        y: (tab.y0 + tab.y1) * 0.5,
    };

    hold(&mut harness, from, tail);
    assert_shade(&harness, (300, 80), base);
    assert_shade(&harness, (420, 150), base);
    harness.press_key(Key::Escape);
    harness.frame();
    harness.settle();
    assert_eq!(model.get(), initial);
    builds.assert_once(&["One", "Two"]);
    harness.assert_matches_full_repaint();
}

fn f6(harness: &mut Harness, backwards: bool) {
    harness.press_key_with(
        Key::Function(6),
        Modifiers {
            shift: backwards,
            ..Modifiers::default()
        },
    );
    harness.settle();
}

fn assert_announced(harness: &mut Harness, expected: &[&str]) {
    let changes = harness.app().take_a11y_changes();
    assert_eq!(
        changes
            .announcements
            .iter()
            .map(|a| a.message.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    assert!(
        changes
            .announcements
            .iter()
            .all(|a| a.politeness == Politeness::Polite)
    );
}

#[test]
fn f6_cycles_groups_in_tree_order_and_restores_the_last_available_control() {
    TextSystem::bundled_only().install();
    let layout = RwSignal::new(nested_layout());
    let disabled = RwSignal::new(false);
    let disable = disabled.clone();
    let mut harness =
        Harness::new(480.0, 240.0, 1.0, move || {
            dock(layout, move |key| {
                let disable = disable.clone();
                let files = key == "Files";
                let editor = key == "Editor";
                DockPanel::new(key, move || {
                    let mut content = panel().column();
                    if files || editor {
                        content =
                            content.child(panel().role(Role::Button).focusable().accessible_label(
                                if files { "First file" } else { "Editor field" },
                            ));
                    }
                    if files {
                        content = content.child(
                            panel()
                                .role(Role::Button)
                                .focusable()
                                .accessible_label("Second file")
                                .disabled(move || disable.get()),
                        );
                    }
                    content
                })
            })
            .width(pct(100.0))
            .height(pct(100.0))
        });
    harness.settle();
    press_tab(&mut harness, "Files");
    f6(&mut harness, false);
    assert!(named(&mut harness, Role::Button, "Editor field").focused);
    f6(&mut harness, false);
    assert!(named(&mut harness, Role::Tab, "Log").focused);
    f6(&mut harness, false);
    assert!(named(&mut harness, Role::Button, "First file").focused);
    let second = named(&mut harness, Role::Button, "Second file");
    assert!(harness.app().request_focus(second.id));
    f6(&mut harness, true);
    assert!(named(&mut harness, Role::Tab, "Log").focused);
    f6(&mut harness, true);
    assert!(named(&mut harness, Role::Button, "Editor field").focused);
    f6(&mut harness, true);
    assert!(named(&mut harness, Role::Button, "Second file").focused);
    f6(&mut harness, false);
    disabled.set(true);
    harness.settle();
    f6(&mut harness, true);
    assert!(named(&mut harness, Role::Button, "First file").focused);
    assert_announced(&mut harness, &[]);
}

#[test]
fn panel_and_app_key_handlers_take_priority_over_dock_shortcuts() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(split_layout());
    let layout = model.clone();
    let panel_keys = Rc::new(Cell::new(0));
    let app_keys = Rc::new(Cell::new(0));
    let (panel_log, app_log) = (Rc::clone(&panel_keys), Rc::clone(&app_keys));
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        panel()
            .on_key(move |event| {
                if event.pressed
                    && event.modifiers.control
                    && matches!(&event.key, Key::Character(key) if key == "w")
                {
                    app_log.set(app_log.get() + 1);
                    Handled::Yes
                } else {
                    Handled::No
                }
            })
            .child(
                dock(layout, move |key| {
                    let log = Rc::clone(&panel_log);
                    DockPanel::new(key, move || {
                        panel()
                            .role(Role::Button)
                            .accessible_label("Field")
                            .on_key(move |event| {
                                if event.pressed && event.key == Key::Function(6) {
                                    log.set(log.get() + 1);
                                    Handled::Yes
                                } else {
                                    Handled::No
                                }
                            })
                    })
                })
                .width(pct(100.0))
                .height(pct(100.0)),
            )
    });
    harness.settle();
    let field = named(&mut harness, Role::Button, "Field");
    assert!(harness.app().request_focus(field.id));
    f6(&mut harness, false);
    assert_eq!(panel_keys.get(), 1);
    assert_eq!(harness.app().focused(), Some(field.id));
    ctrl_w(&mut harness);
    assert_eq!(app_keys.get(), 1);
    assert_eq!(model.get(), split_layout());
    assert_announced(&mut harness, &[]);
}

fn ctrl_w(harness: &mut Harness) {
    harness.press_key_with(
        Key::Character("w".to_owned()),
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
}

fn menu_key(harness: &mut Harness, function_key: bool) {
    if function_key {
        harness.press_key_with(
            Key::Function(10),
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        );
    } else {
        harness.press_key(Key::ContextMenu);
    }
    harness.settle();
}

fn choose_menu_item(harness: &mut Harness, name: &str) {
    let action = named(harness, Role::MenuItem, name);
    assert!(harness.app().request_focus(action.id));
    harness.press_key(Key::Enter);
    harness.settle();
}

#[test]
fn tab_menu_splits_on_each_side_and_restores_focus_to_the_moved_tab() {
    let initial = layout(&["One", "Two"], "One");
    let model = RwSignal::new(initial.clone());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let retained_panel = named(&mut harness, Role::TabPanel, "One").id;
    for (name, zone, message) in [
        ("Move left", Zone::Left, "One moved to the left of Two"),
        ("Move right", Zone::Right, "One moved to the right of Two"),
        ("Move above", Zone::Top, "One moved above Two"),
        ("Move below", Zone::Bottom, "One moved below Two"),
    ] {
        press_tab(&mut harness, "One");
        let original_tab = named(&mut harness, Role::Tab, "One").id;
        menu_key(&mut harness, false);
        choose_menu_item(&mut harness, name);
        let mut expected = initial.clone();
        expected
            .move_panel("One", &[], zone)
            .expect("the group has another panel");
        assert_eq!(model.get(), expected);
        let tab = named(&mut harness, Role::Tab, "One");
        assert_ne!(tab.id, original_tab);
        assert!(tab.focused);
        assert_eq!(
            named(&mut harness, Role::TabPanel, "One").id,
            retained_panel
        );
        assert_announced(&mut harness, &[message]);
        assert!(!shows(&mut harness, Role::MenuItem, name));
        harness.assert_matches_full_repaint();
        model.set(initial.clone());
        harness.settle();
    }
    builds.assert_once(&["One", "Two"]);
}

#[test]
fn shift_f10_menu_uses_group_titles_and_focuses_the_tab_after_a_group_collapses() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(split_layout());
    let edits = model.clone();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        dock(edits, |key| {
            DockPanel::new(if key == "One" { "Files" } else { "Editor" }, panel)
        })
        .width(pct(100.0))
        .height(pct(100.0))
    });
    harness.settle();
    press_tab(&mut harness, "Files");
    menu_key(&mut harness, true);
    let item = "Move into group with Editor";
    assert!(shows(&mut harness, Role::MenuItem, item));
    assert!(!shows(&mut harness, Role::MenuItem, "Move left"));
    f6(&mut harness, false);
    ctrl_w(&mut harness);
    assert!(shows(&mut harness, Role::MenuItem, item));
    assert_eq!(model.get(), split_layout());
    assert_announced(&mut harness, &[]);
    harness.press_key(Key::Escape);
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Files").focused);
    menu_key(&mut harness, true);
    choose_menu_item(&mut harness, item);
    assert_eq!(model.get(), layout(&["Two", "One"], "One"));
    assert!(named(&mut harness, Role::Tab, "Files").focused);
    let group = named(&mut harness, Role::Group, "Files");
    let content = named(&mut harness, Role::TabPanel, "Files");
    let tab = named(&mut harness, Role::Tab, "Files");
    let nodes = harness.app().semantics_nodes();
    let strip = nodes
        .iter()
        .find(|node| node.role == Role::TabList)
        .expect("the dock projects a tab list");
    assert!(
        std::iter::successors(strip.parent, |parent| {
            nodes.iter().find(|node| node.id == *parent)?.parent
        })
        .any(|parent| parent == group.id)
    );
    assert_eq!(tab.parent, Some(strip.id));
    assert_eq!(content.parent, Some(group.id));
    assert_announced(&mut harness, &["Files moved into the group with Editor"]);
}

#[test]
fn alt_arrows_reorder_a_focused_tab_once_without_wrapping_at_the_ends() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let mut harness = window(model.clone(), Builds::default());
    press_tab(&mut harness, "One");
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    for (key, expected, messages) in [
        (Key::ArrowLeft, ["One", "Two", "Three"], &[][..]),
        (
            Key::ArrowRight,
            ["Two", "One", "Three"],
            &["One moved to position 2 of 3"][..],
        ),
        (
            Key::ArrowLeft,
            ["One", "Two", "Three"],
            &["One moved to position 1 of 3"][..],
        ),
    ] {
        harness.press_key_with(key, alt);
        harness.settle();
        assert_eq!(model.get(), layout(&expected, "One"));
        assert!(named(&mut harness, Role::Tab, "One").focused);
        assert_announced(&mut harness, messages);
    }
}

#[test]
fn keyboard_close_uses_the_veto_and_announces_only_committed_changes() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two", "Locked"], "One"));
    let edits = model.clone();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&requests);
    let allowed = Rc::new(Cell::new(false));
    let allow = Rc::clone(&allowed);
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        dock(edits, move |key| {
            Builds::default().panel(key).closable(key != "Locked")
        })
        .width(pct(100.0))
        .height(pct(100.0))
        .on_close(move |key| {
            log.borrow_mut().push(key.to_owned());
            allow.get()
        })
    });
    harness.settle();
    let content = named(&mut harness, Role::Button, "Content One");
    assert!(harness.app().request_focus(content.id));
    ctrl_w(&mut harness);
    assert!(named(&mut harness, Role::Button, "Content One").focused);
    assert_eq!(*requests.borrow(), ["One"]);
    assert_announced(&mut harness, &[]);
    allowed.set(true);
    ctrl_w(&mut harness);
    assert_eq!(model.get(), layout(&["Two", "Locked"], "Two"));
    assert!(named(&mut harness, Role::Tab, "Two").focused);
    assert_announced(&mut harness, &["One closed"]);
    menu_key(&mut harness, false);
    choose_menu_item(&mut harness, "Close");
    assert_eq!(model.get(), layout(&["Locked"], "Locked"));
    assert!(named(&mut harness, Role::Tab, "Locked").focused);
    assert_announced(&mut harness, &["Two closed"]);
    ctrl_w(&mut harness);
    assert!(model.get().contains("Locked"));
    assert_eq!(*requests.borrow(), ["One", "One", "Two"]);
    assert_announced(&mut harness, &[]);
}

#[test]
fn pointer_moves_and_closing_the_last_panel_announce_without_duplicate_messages() {
    let model = RwSignal::new(split_layout());
    let mut harness = window(model.clone(), Builds::default());
    let from = tab_center(&mut harness, "One");
    let to = middle(&named(&mut harness, Role::TabPanel, "Two"));
    drag(&mut harness, from, to);
    assert!(named(&mut harness, Role::Tab, "One").focused);
    assert_announced(&mut harness, &["One moved into the group with Two"]);
    ctrl_w(&mut harness);
    assert_announced(&mut harness, &["One closed"]);
    let close = named(&mut harness, Role::Button, "Close Two");
    harness.click(middle(&close));
    harness.settle();
    assert!(model.get().root().is_none());
    assert_announced(&mut harness, &["Two closed"]);
    assert_announced(&mut harness, &[]);
}

#[test]
fn a_menu_move_finds_its_destination_after_another_group_collapses() {
    let model = RwSignal::new(nested_layout());
    let mut harness = window(model.clone(), Builds::default());
    press_tab(&mut harness, "Files");
    menu_key(&mut harness, false);
    assert!(shows(
        &mut harness,
        Role::MenuItem,
        "Move into group with Log"
    ));
    model.update(|layout| {
        layout.close("Editor").expect("Editor is open");
        layout.close("Search").expect("Search is open");
    });
    harness.settle();
    let mut expected = model.get();
    expected
        .move_panel("Files", &[Branch::Second], Zone::Center)
        .expect("Log's group still exists");
    choose_menu_item(&mut harness, "Move into group with Log");
    assert_eq!(model.get(), expected);
    assert!(named(&mut harness, Role::Tab, "Files").focused);
    assert_announced(&mut harness, &["Files moved into the group with Log"]);
}

#[test]
fn ctrl_w_on_a_focused_nonclosable_tab_leaves_the_active_panel_open_and_bubbles() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["Locked", "Editor"], "Locked"));
    let edits = model.clone();
    let fallback_count = Rc::new(Cell::new(0));
    let fallback = Rc::clone(&fallback_count);
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        panel()
            .on_unhandled_key(move |event| {
                if event.modifiers.control
                    && matches!(&event.key, Key::Character(key) if key == "w")
                {
                    fallback.set(fallback.get() + 1);
                    Handled::Yes
                } else {
                    Handled::No
                }
            })
            .child(
                dock(edits, |key| {
                    DockPanel::new(key, panel).closable(key != "Locked")
                })
                .width(pct(100.0))
                .height(pct(100.0)),
            )
    });
    harness.settle();
    press_tab(&mut harness, "Locked");
    model.update(|layout| layout.activate("Editor").expect("Editor is open"));
    harness.settle();
    assert!(named(&mut harness, Role::Tab, "Locked").focused);
    ctrl_w(&mut harness);
    assert_eq!(model.get(), layout(&["Locked", "Editor"], "Editor"));
    assert_eq!(fallback_count.get(), 1);
    assert_announced(&mut harness, &[]);
}

#[test]
fn f6_from_a_split_divider_enters_the_first_or_last_group() {
    let model = RwSignal::new(nested_layout());
    let mut harness = window(model, Builds::default());
    let divider = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Splitter && node.bounds.height() > node.bounds.width())
        .expect("the outer split has a vertical divider");
    assert!(harness.app().request_focus(divider.id));
    f6(&mut harness, false);
    assert!(named(&mut harness, Role::Button, "Content Files").focused);
    assert!(harness.app().request_focus(divider.id));
    f6(&mut harness, true);
    assert!(named(&mut harness, Role::Button, "Content Log").focused);
}

fn floating_rect(model: &RwSignal<DockLayout>, key: &str) -> Rect {
    model.read(|layout| {
        layout
            .floating()
            .iter()
            .find(|group| group.panel() == key)
            .unwrap_or_else(|| panic!("{key} is floating"))
            .rect()
    })
}

fn floating_at(key: &str, rect: Rect) -> DockLayout {
    let mut layout = layout(&[key], key);
    layout.float(key, rect).expect("the panel can float");
    layout
}

#[test]
fn a_tab_floats_on_an_unmatched_release_and_docks_into_the_empty_root_without_rebuilding() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One"], "One"));
    let builds = Builds::default();
    let (edits, factory) = (model.clone(), builds.clone());
    let mut harness = Harness::new(720.0, 420.0, 1.0, move || {
        panel().row().child(
            dock(edits, move |key| factory.panel(key))
                .width(px(350.0))
                .height(pct(100.0)),
        )
    });
    harness.settle();
    let content = named(&mut harness, Role::Button, "Content One");
    harness.click(middle(&content));
    harness.settle();
    let from = tab_edge(&mut harness, "One", true);
    let at = Point { x: 400.0, y: 100.0 };
    drag(&mut harness, from, at);
    assert!(model.read(|layout| layout.root().is_none()));
    let floater = named(&mut harness, Role::Group, "One");
    assert_eq!(floater.bounds, floating_rect(&model, "One"));
    assert!(floater.bounds.contains(at));
    let floated_tab = named(&mut harness, Role::Tab, "One");
    assert_eq!(harness.app().focused(), Some(floated_tab.id));
    assert_eq!(
        named(&mut harness, Role::Button, "Content One").id,
        content.id
    );
    assert_announced(&mut harness, &["One floated"]);
    let from = tab_edge(&mut harness, "One", true);
    drag(&mut harness, from, Point { x: 160.0, y: 180.0 });
    assert_eq!(model.get(), layout(&["One"], "One"));
    assert_announced(&mut harness, &["One docked"]);
    let docked = named(&mut harness, Role::Button, "Content One");
    assert_eq!(docked.id, content.id);
    assert_eq!(docked.value.as_deref(), Some("1"));
    builds.assert_once(&["One"]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_floating_grip_drag_uses_window_motion_across_frames_and_damages_only_its_footprint() {
    let base = Rect::new(40.0, 50.0, 240.0, 170.0);
    let model = RwSignal::new(floating_at("One", base));
    let mut harness = window(model.clone(), Builds::default());
    let from = Point { x: 57.0, y: 72.0 };
    harness.button_down(from);
    for x in [110.0, 150.0, 210.0] {
        let previous = floating_rect(&model, "One");
        harness.move_to(Point { x, y: 82.0 });
        let report = harness.frame();
        let expected = base.translated(Point {
            x: x - from.x,
            y: 10.0,
        });
        assert_eq!(floating_rect(&model, "One"), expected);
        assert_damage_within(&report, previous.union(expected));
        harness.assert_matches_full_repaint();
    }
    harness.button_up(Point { x: 210.0, y: 82.0 });
    harness.settle();
    assert!(model.read(|layout| layout.root().is_none()));
}

#[test]
fn a_floating_corner_resizes_both_axes_and_respects_the_minimum_size() {
    let base = Rect::new(80.0, 60.0, 300.0, 190.0);
    let model = RwSignal::new(floating_at("One", base));
    let mut harness = window(model.clone(), Builds::default());
    let corner = Point { x: 297.0, y: 187.0 };
    let to = Point { x: 332.0, y: 207.0 };
    harness.button_down(corner);
    harness.move_to(to);
    let report = harness.frame();
    let larger = Rect::new(80.0, 60.0, 335.0, 210.0);
    assert_eq!(floating_rect(&model, "One"), larger);
    assert_damage_within(&report, larger);
    harness.assert_matches_full_repaint();
    let inside = Point { x: 85.0, y: 65.0 };
    harness.move_to(inside);
    harness.frame();
    harness.button_up(inside);
    harness.settle();
    assert_eq!(
        floating_rect(&model, "One"),
        Rect::new(80.0, 60.0, 240.0, 156.0)
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn shrinking_the_viewport_keeps_the_floating_grip_reachable() {
    let base = Rect::new(300.0, 100.0, 500.0, 240.0);
    let model = RwSignal::new(floating_at("One", base));
    let mut harness = window(model.clone(), Builds::default());
    harness.app().set_viewport(
        Size {
            width: 160.0,
            height: 90.0,
        },
        1.0,
    );
    harness.frame();
    harness.settle();
    let area = named(&mut harness, Role::Group, "One").bounds;
    assert_eq!(area, Rect::new(128.0, 58.0, 328.0, 198.0));
    let grip = Point { x: 145.0, y: 78.0 };
    drag(&mut harness, grip, Point { x: 65.0, y: 38.0 });
    let moved = Rect::new(48.0, 18.0, 248.0, 158.0);
    assert_eq!(floating_rect(&model, "One"), moved);
    assert_eq!(named(&mut harness, Role::Group, "One").bounds, moved);
}

#[test]
fn floating_menu_arrows_move_and_resize_enter_keeps_and_escape_reverts() {
    let original = Rect::new(50.0, 50.0, 310.0, 220.0);
    let model = RwSignal::new(floating_at("One", original));
    let mut harness = window(model.clone(), Builds::default());
    press_tab(&mut harness, "One");
    menu_key(&mut harness, true);
    choose_menu_item(&mut harness, "Move floating panel");
    let tab = named(&mut harness, Role::Tab, "One");
    assert_eq!(harness.app().focused(), Some(tab.id));
    harness.press_key(Key::ArrowRight);
    harness.press_key(Key::ArrowUp);
    harness.settle();
    let moved = original.translated(Point { x: 8.0, y: -8.0 });
    assert_eq!(floating_rect(&model, "One"), moved);
    harness.press_key(Key::Enter);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert_eq!(floating_rect(&model, "One"), moved);
    menu_key(&mut harness, false);
    choose_menu_item(&mut harness, "Resize floating panel");
    harness.press_key(Key::ArrowLeft);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(
        floating_rect(&model, "One"),
        Rect::new(moved.x0, moved.y0, moved.x1 - 8.0, moved.y1 + 8.0)
    );
    harness.press_key(Key::Escape);
    harness.settle();
    assert_eq!(floating_rect(&model, "One"), moved);
    harness.press_key(Key::Escape);
    harness.settle();
    assert_eq!(named(&mut harness, Role::Tab, "One").id, tab.id);
}

#[test]
fn keyboard_can_float_redock_and_cycle_between_a_float_and_the_tree() {
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    press_tab(&mut harness, "One");
    menu_key(&mut harness, true);
    choose_menu_item(&mut harness, "Float");
    assert_eq!(model.read(|layout| layout.floating().len()), 1);
    let tab = named(&mut harness, Role::Tab, "One");
    assert_eq!(harness.app().focused(), Some(tab.id));
    f6(&mut harness, true);
    let two = named(&mut harness, Role::Button, "Content Two");
    assert_eq!(harness.app().focused(), Some(two.id));
    f6(&mut harness, false);
    let one = named(&mut harness, Role::Button, "Content One");
    assert_eq!(harness.app().focused(), Some(one.id));
    press_tab(&mut harness, "One");
    menu_key(&mut harness, false);
    choose_menu_item(&mut harness, "Move into group with Two");
    assert_eq!(model.get(), layout(&["Two", "One"], "One"));
    assert_eq!(named(&mut harness, Role::Button, "Content One").id, one.id);
    builds.assert_once(&["One", "Two"]);
}

#[test]
fn keyboard_moving_away_from_a_clamped_edge_moves_on_the_next_key() {
    let base = Rect::new(448.0, 40.0, 648.0, 170.0);
    let model = RwSignal::new(floating_at("One", base));
    let mut harness = window(model, Builds::default());
    let tab = named(&mut harness, Role::Tab, "One");
    assert!(harness.app().request_focus(tab.id));
    menu_key(&mut harness, true);
    choose_menu_item(&mut harness, "Move floating panel");
    for _ in 0..3 {
        harness.press_key(Key::ArrowRight);
        harness.settle();
    }
    assert_eq!(named(&mut harness, Role::Group, "One").bounds, base);
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(
        named(&mut harness, Role::Group, "One").bounds,
        base.translated(Point { x: -8.0, y: 0.0 })
    );
}

#[cfg(feature = "serde")]
#[test]
fn a_restored_float_is_reachable_in_a_smaller_window_on_first_paint()
-> Result<(), serde_json::Error> {
    let saved_rect = Rect::new(800.0, 500.0, 1000.0, 640.0);
    let saved = serde_json::to_string(&floating_at("One", saved_rect))?;
    let mut restored: DockLayout = serde_json::from_str(&saved)?;
    restored.reconcile(&["One"], &[]);
    let model = RwSignal::new(restored);
    let mut harness = window(model.clone(), Builds::default());
    let area = named(&mut harness, Role::Group, "One").bounds;
    assert_eq!(area, Rect::new(448.0, 208.0, 648.0, 348.0));
    assert_eq!(floating_rect(&model, "One"), saved_rect);
    Ok(())
}

#[test]
fn rtl_edge_drops_place_the_group_on_the_highlighted_physical_side() {
    use WritingDirection::RightToLeft;

    for left in [true, false] {
        let mut harness = window(RwSignal::new(split_layout()), Builds::default());
        harness.app().set_writing_direction(RightToLeft);
        harness.app().set_color_scheme(Some(ColorScheme::Light));
        harness.frame();
        harness.settle();
        let from = tab_center(&mut harness, "One");
        let target = named(&mut harness, Role::Group, "Two").bounds;
        let y = (target.y0 + STRIP + target.y1) * 0.5;
        let x = if left {
            target.x0 + 8.0
        } else {
            target.x1 - 8.0
        };
        let to = Point { x, y };
        let left_sample = ((target.x0 + 50.0) as u32, (y + 40.0) as u32);
        let right_sample = ((target.x1 - 50.0) as u32, (y + 40.0) as u32);
        let surface = Theme::light().color(ColorToken::SURFACE);
        let lit = blend(surface, Theme::light().color(ColorToken::ACCENT), 0.25);
        let base = [surface.r, surface.g, surface.b, surface.a];

        hold(&mut harness, from, to);
        assert_shade(&harness, left_sample, if left { lit } else { base });
        assert_shade(&harness, right_sample, if left { base } else { lit });
        harness.button_up(to);
        harness.frame();
        harness.settle();
        let added = named(&mut harness, Role::Group, "One").bounds;
        let anchor = named(&mut harness, Role::Group, "Two").bounds;
        if left {
            assert!(
                added.x1 <= anchor.x0,
                "left edge drop: {added:?} vs {anchor:?}"
            );
        } else {
            assert!(
                anchor.x1 <= added.x0,
                "right edge drop: {added:?} vs {anchor:?}"
            );
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn an_rtl_tab_reorders_to_the_side_it_is_dropped_on() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let mut harness = window(model.clone(), Builds::default());
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    harness.settle();
    let tab_id = named(&mut harness, Role::Tab, "One").id;
    let from = tab_center(&mut harness, "One");
    let to = tab_edge(&mut harness, "Two", true);
    drag(&mut harness, from, to);
    assert_eq!(model.get(), layout(&["Two", "One", "Three"], "One"));
    let one = named(&mut harness, Role::Tab, "One");
    let two = named(&mut harness, Role::Tab, "Two");
    assert_eq!(one.id, tab_id);
    assert!(one.bounds.x1 <= two.bounds.x0);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_physical_dock_split_mirrors_the_panel_rows_without_rebuilding_them() {
    use WritingDirection::{LeftToRight, RightToLeft};

    TextSystem::bundled_only().install();
    let override_direction = RwSignal::new(LeftToRight);
    let bound = override_direction.clone();
    let model = RwSignal::new(split_layout());
    let layout = model.clone();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        panel()
            .column()
            .writing_direction(move || bound.get())
            .child(
                dock(layout, |key| {
                    let name = format!("Item {key}");
                    DockPanel::new(key, move || {
                        panel().row().child(
                            panel()
                                .width(px(24.0))
                                .height(px(16.0))
                                .role(Role::Group)
                                .accessible_label(name),
                        )
                    })
                })
                .grow(1.0),
            )
    });
    harness.frame();
    harness.settle();
    let left = named(&mut harness, Role::Group, "One");
    let right = named(&mut harness, Role::Group, "Two");
    let item = named(&mut harness, Role::Group, "Item One");
    assert!(left.bounds.x1 <= right.bounds.x0);
    assert_eq!(item.bounds.x0, left.bounds.x0);

    override_direction.set(RightToLeft);
    harness.frame();
    harness.settle();
    let same_left = named(&mut harness, Role::Group, "One");
    let same_right = named(&mut harness, Role::Group, "Two");
    let moved_item = named(&mut harness, Role::Group, "Item One");
    assert_eq!(
        (same_left.id, same_right.id, moved_item.id),
        (left.id, right.id, item.id)
    );
    assert_eq!(
        (same_left.bounds, same_right.bounds),
        (left.bounds, right.bounds)
    );
    assert_eq!(moved_item.bounds.x1, left.bounds.x1);
    assert_eq!(model.get(), split_layout());
    harness.assert_matches_full_repaint();
}

#[test]
fn rtl_alt_arrow_reorders_a_tab_toward_the_pressed_arrow() {
    let model = RwSignal::new(layout(&["One", "Two", "Three"], "One"));
    let mut harness = window(model.clone(), Builds::default());
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    press_tab(&mut harness, "One");
    let before = named(&mut harness, Role::Tab, "One").bounds.x0;
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let one = named(&mut harness, Role::Tab, "One");
    assert!(one.focused);
    assert!(one.bounds.x0 < before);
    assert_eq!(model.get(), layout(&["Two", "One", "Three"], "One"));
    assert_announced(&mut harness, &["One moved to position 2 of 3"]);
}

fn assert_selected_tab_revealed_on_this_frame(harness: &mut Harness, key: &str) {
    assert_tab_inside_its_strip(harness, key);
    let tab = named(harness, Role::Tab, key);
    assert_eq!(tab.selected, Some(true), "the tab is selected");
    let x = ((tab.bounds.x0 + tab.bounds.x1) * 0.5) as u32;
    let bottom = tab.bounds.y1 as u32;
    let accent = Theme::light().color(ColorToken::ACCENT);
    assert!(
        (bottom.saturating_sub(2)..bottom)
            .any(|y| { harness.pixel(x, y) == Some([accent.r, accent.g, accent.b, accent.a]) }),
        "the selected tab's accent is visible on this frame"
    );
}

fn first_frame_tab_reveal(direction: WritingDirection, open: bool) {
    TextSystem::bundled_only().install();
    let labels = [
        "Tab zero",
        "Tab one",
        "Tab two",
        "Tab three",
        "Tab four",
        "Tab five",
    ];
    let model = RwSignal::new(layout(&labels, labels[0]));
    let edits = model.clone();
    let mut harness = Harness::new(170.0, 120.0, 1.0, move || {
        dock(edits, |key| DockPanel::new(key, panel))
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.app().set_writing_direction(direction);
    harness.settle();
    let target = if open { "New tab" } else { labels[5] };
    model.update(|layout| {
        if open {
            layout.add(target, &[]).expect("the root is a group");
        } else {
            layout.activate(target).expect("the tab exists");
        }
    });
    harness.frame();
    assert_selected_tab_revealed_on_this_frame(&mut harness, target);
    assert_eq!(
        harness.app().focused(),
        None,
        "revealing the tab does not take focus"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn the_first_frame_reveals_an_external_selection_in_ltr() {
    first_frame_tab_reveal(WritingDirection::LeftToRight, false);
}

#[test]
fn the_first_frame_reveals_an_external_selection_in_rtl() {
    first_frame_tab_reveal(WritingDirection::RightToLeft, false);
}

#[test]
fn the_first_frame_reveals_a_newly_opened_tab() {
    first_frame_tab_reveal(WritingDirection::LeftToRight, true);
}

#[test]
fn delete_on_a_tab_respects_veto_and_focuses_the_next_tab_after_close() {
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let edits = model.clone();
    let allow = Rc::new(Cell::new(false));
    let allowed = Rc::clone(&allow);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let builds = Builds::default();
    let mut harness = Harness::new(480.0, 240.0, 1.0, move || {
        dock(edits, move |key| builds.panel(key))
            .width(pct(100.0))
            .height(pct(100.0))
            .on_close(move |key| {
                log.borrow_mut().push(key.to_owned());
                allowed.get()
            })
    });
    harness.settle();
    press_tab(&mut harness, "One");
    harness.press_key(Key::Delete);
    harness.frame();
    assert_eq!(
        *calls.borrow(),
        ["One"],
        "Delete asks the same close handler"
    );
    assert!(model.get().contains("One"), "the veto keeps the tab");
    assert!(named(&mut harness, Role::Tab, "One").focused);

    allow.set(true);
    harness.press_key(Key::Delete);
    harness.settle();
    assert_eq!(model.get(), layout(&["Two"], "Two"));
    assert!(named(&mut harness, Role::Tab, "Two").focused);
    assert_announced(&mut harness, &["One closed"]);

    let content = named(&mut harness, Role::Button, "Content Two");
    assert!(harness.app().request_focus(content.id));
    harness.press_key(Key::Delete);
    harness.frame();
    assert!(
        model.get().contains("Two"),
        "Delete in panel content is not a close shortcut"
    );
    assert_eq!(*calls.borrow(), ["One", "One"]);
}

#[test]
fn a_tab_reveal_does_not_scroll_the_outer_page() {
    use smudge_widgets::{ScrollExt, scroll};

    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(
        &["First", "Second", "Third", "Fourth", "Fifth", "Sixth"],
        "First",
    ));
    let page_offset = RwSignal::new(0.0);
    let edits = model.clone();
    let page = page_offset.clone();
    let mut harness = Harness::new(170.0, 120.0, 1.0, move || {
        scroll(
            panel()
                .column()
                .child(panel().height(px(100.0)).shrink(0.0))
                .child(
                    dock(edits, |key| DockPanel::new(key, panel))
                        .height(px(120.0))
                        .shrink(0.0),
                ),
        )
        .offset(page)
    });
    harness.settle();
    let initial = named(&mut harness, Role::Tab, "First").bounds;
    assert!(
        initial.y0 < 120.0 && initial.y1 > 120.0,
        "the tab strip straddles the page edge"
    );
    model.update(|layout| layout.activate("Sixth").expect("the tab exists"));
    harness.frame();
    assert_tab_inside_its_strip(&mut harness, "Sixth");
    assert_eq!(
        page_offset.get(),
        0.0,
        "revealing the tab cannot move the page around the dock"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn hiding_and_showing_a_dock_preserves_its_manually_scrolled_strip() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two", "Three", "Four", "Five"], "Five"));
    let hidden = RwSignal::new(false);
    let hide = hidden.clone();
    let mut harness = Harness::new(180.0, 160.0, 1.0, move || {
        dock(model, |key| DockPanel::new(key, panel))
            .width(pct(100.0))
            .height(pct(100.0))
            .hidden(move || hide.get())
    });
    harness.settle();
    let inside = named(&mut harness, Role::Tab, "Five").bounds;
    harness.move_to(Point { x: 50.0, y: 15.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: -60.0, y: 0.0 },
    });
    harness.settle();
    let scrolled = named(&mut harness, Role::Tab, "Five").bounds;
    assert!(scrolled.x1 > inside.x1 + 20.0);
    hidden.set(true);
    harness.settle();
    hidden.set(false);
    harness.settle();
    assert_eq!(
        named(&mut harness, Role::Tab, "Five").bounds,
        scrolled,
        "showing the same geometry must preserve the manual offset"
    );
}

#[test]
fn a_tab_selected_while_hidden_is_revealed_when_the_strip_returns() {
    TextSystem::bundled_only().install();
    let model = RwSignal::new(layout(&["One", "Two", "Three", "Four", "Five"], "One"));
    let edits = model.clone();
    let hidden = RwSignal::new(false);
    let hide = hidden.clone();
    let mut harness = Harness::new(180.0, 160.0, 1.0, move || {
        dock(edits, |key| DockPanel::new(key, panel))
            .width(pct(100.0))
            .height(pct(100.0))
            .hidden(move || hide.get())
    });
    harness.settle();
    hidden.set(true);
    harness.frame();
    model.update(|layout| layout.activate("Five").expect("the tab exists"));
    harness.settle();
    assert!(
        !harness.app().needs_frame(),
        "a pending hidden reveal does not pace frames"
    );
    hidden.set(false);
    harness.frame();
    assert_selected_tab_revealed_on_this_frame(&mut harness, "Five");
}

#[test]
fn logical_dock_split_follows_start_without_rebuilding_panes_or_rewriting_shares() {
    let mut initial = layout(&["One", "Two"], "One");
    initial
        .move_panel("Two", &[], Zone::Start)
        .expect("split at inline start");
    initial
        .set_ratio(&[], 0.36)
        .expect("set the start pane width");
    assert!(matches!(
        initial.root(),
        Some(DockNode::Split {
            direction: Direction::Row,
            inline_order: true,
            ..
        })
    ));

    let model = RwSignal::new(initial.clone());
    let builds = Builds::default();
    let mut harness = window(model.clone(), builds.clone());
    let start = named(&mut harness, Role::Group, "Two");
    let end = named(&mut harness, Role::Group, "One");
    assert!(start.bounds.x1 <= end.bounds.x0);

    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    let mirrored_start = named(&mut harness, Role::Group, "Two");
    let mirrored_end = named(&mut harness, Role::Group, "One");
    assert!(mirrored_end.bounds.x1 <= mirrored_start.bounds.x0);
    assert_eq!((mirrored_start.id, mirrored_end.id), (start.id, end.id));
    assert_eq!(mirrored_start.bounds.width(), start.bounds.width());
    assert_eq!(model.get(), initial);
    builds.assert_once(&["One", "Two"]);
    harness.assert_matches_full_repaint();
}

#[cfg(feature = "serde")]
#[test]
fn logical_and_legacy_physical_rows_restore_their_original_order_kind()
-> Result<(), serde_json::Error> {
    let physical = split_layout();
    let json = serde_json::to_string(&physical)?;
    assert!(
        !json.contains("InlineRow"),
        "old physical saves keep their shape"
    );
    assert_eq!(serde_json::from_str::<DockLayout>(&json)?, physical);

    let mut logical = layout(&["One", "Two"], "One");
    logical
        .move_panel("Two", &[], Zone::End)
        .expect("split at inline end");
    let json = serde_json::to_string(&logical)?;
    assert!(json.contains("\"direction\":\"InlineRow\""));
    assert_eq!(serde_json::from_str::<DockLayout>(&json)?, logical);
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn a_four_field_positional_legacy_split_keeps_its_wire_order() -> Result<(), serde_json::Error> {
    let node: DockNode = serde_json::from_str(
        r#"{"Split":["Row",0.3,{"Group":[["One"],"One"]},{"Group":[["Two"],"Two"]}]}"#,
    )?;
    let DockNode::Split {
        direction,
        inline_order,
        ratio,
        ..
    } = node
    else {
        panic!("legacy split was not restored");
    };
    assert_eq!(direction, Direction::Row);
    assert!(!inline_order);
    assert_eq!(ratio, 0.3);
    Ok(())
}

#[test]
fn dock_styles_follow_the_selected_tab_and_its_retained_panel() {
    let (mut harness, model) = banded(480.0, 240.0);
    model.set(layout(&["One", "Two"], "One"));
    let sheet = Stylesheet::parse(
        "tabs.css",
        "
        dock { border: 3px solid #113355; }
        dock-strip { background: #224466; }
        dock-tab { border-color: #335577; }
        dock-tab:selected { border-color: #446688; }
        dock-tab > label { color: #ff00ff; }
        dock-close { background: #557799; }
        dock-panel { background: #6688aa; }
    ",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    assert_shade(&harness, (1, 100), [0x11, 0x33, 0x55, 255]);
    assert_shade(&harness, (400, 16), [0x22, 0x44, 0x66, 255]);
    for selected in ["One", "Two"] {
        if selected == "Two" {
            press_tab(&mut harness, selected);
        }
        for key in ["One", "Two"] {
            let tab = named(&mut harness, Role::Tab, key).bounds;
            let close = named(&mut harness, Role::Button, &format!("Close {key}")).bounds;
            let border = if key == selected {
                [0x44, 0x66, 0x88, 255]
            } else {
                [0x33, 0x55, 0x77, 255]
            };
            assert_shade(&harness, (tab.x0 as u32 + 4, tab.y1 as u32 - 1), border);
            assert_shade(
                &harness,
                (close.x0 as u32 + 1, close.y0 as u32 + 1),
                [0x55, 0x77, 0x99, 255],
            );
            assert!(
                (tab.y0 as u32..tab.y1 as u32).any(|y| {
                    (tab.x0 as u32..close.x0 as u32).any(|x| {
                        harness
                            .pixel(x, y)
                            .is_some_and(|[r, g, b, _]| r.min(b).saturating_sub(g) > 100)
                    })
                }),
                "the title of {key} uses the app's ink"
            );
        }
        let panel = named(&mut harness, Role::TabPanel, selected);
        let at = middle(&panel);
        assert_shade(
            &harness,
            (at.x as u32, at.y as u32),
            [0x66, 0x88, 0xaa, 255],
        );
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn dock_drag_feedback_and_floating_chrome_take_their_own_app_colors() {
    let (mut harness, model) = banded(480.0, 240.0);
    let sheet = Stylesheet::parse(
        "drag.css",
        "
        dock-drag-preview { background: #112299; }
        dock-drop-zone { background: #224488; opacity: 1; }
        dock-floating { border: 4px solid #336677; }
        dock-grip { background: #448866; }
    ",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    let from = tab_center(&mut harness, "One");
    hold(&mut harness, from, Point { x: 330.0, y: 120.0 });
    harness.settle();
    let title = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label && node.value.as_deref() == Some("One"))
        .expect("the preview shows its title");
    assert_shade(
        &harness,
        (title.bounds.x0 as u32 - 4, middle(&title).y as u32),
        [0x11, 0x22, 0x99, 255],
    );
    assert_shade(&harness, (420, 170), [0x22, 0x44, 0x88, 255]);
    harness.assert_matches_full_repaint();
    harness.press_key(Key::Escape);
    harness.button_up(Point { x: 330.0, y: 120.0 });
    harness.settle();
    model.set(floating_at("One", Rect::new(70.0, 45.0, 298.0, 215.0)));
    harness.settle();
    let frame = named(&mut harness, Role::Group, "One").bounds;
    let (x, y) = (frame.x0 as u32, frame.y0 as u32);
    assert_shade(&harness, (x + 2, y + 60), [0x33, 0x66, 0x77, 255]);
    assert_shade(&harness, (x + 11, y + 11), [0x44, 0x88, 0x66, 255]);
    harness.assert_matches_full_repaint();
}

fn tall_strip(direction: WritingDirection) -> (Harness, RwSignal<DockLayout>) {
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let mut harness = window(model.clone(), Builds::default());
    harness.app().set_writing_direction(direction);
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    let sheet = Stylesheet::parse(
        "dock.css",
        "
        dock-strip { min-height: 60px; background: #113355; }
        dock-drop-zone { background: #aaccee; opacity: 1; }
    ",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.frame();
    assert_eq!(named(&mut harness, Role::TabPanel, "One").bounds.y0, 60.0);
    (harness, model)
}

#[test]
fn a_drop_on_the_empty_tail_of_a_taller_strip_does_not_split_the_group() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let (mut harness, model) = tall_strip(direction);
        let initial = model.get();
        let from = tab_center(&mut harness, "One");
        let tail = Point { x: 240.0, y: 50.0 };
        assert_shade(&harness, (240, 50), [0x11, 0x33, 0x55, 255]);
        hold(&mut harness, from, tail);
        assert_shade(&harness, (200, 100), [255, 255, 255, 255]);
        harness.button_up(tail);
        harness.settle();
        assert_eq!(model.get(), initial);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn the_preview_and_drop_follow_the_panel_edge_when_the_strip_grows_during_a_drag() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let (mut harness, model) = tall_strip(direction);
        let mut expected = model.get();
        let from = tab_center(&mut harness, "One");
        let at = Point { x: 240.0, y: 100.0 };
        hold(&mut harness, from, at);
        assert_shade(&harness, (200, 50), [0x11, 0x33, 0x55, 255]);
        assert_shade(&harness, (200, 60), [0xaa, 0xcc, 0xee, 255]);
        assert_shade(&harness, (200, 180), [0xaa, 0xcc, 0xee, 255]);
        let sheet = Stylesheet::parse(
            "taller.css",
            "dock-strip { min-height: 72px; margin-bottom: 12px; }",
        );
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        harness.app().add_stylesheet(sheet);
        harness.frame();
        assert_shade(&harness, (200, 71), [204, 204, 204, 255]);
        assert_shade(&harness, (200, 78), [255, 255, 255, 255]);
        assert_shade(&harness, (200, 84), [0xaa, 0xcc, 0xee, 255]);
        assert_shade(&harness, (200, 180), [255, 255, 255, 255]);
        harness.assert_matches_full_repaint();
        harness.button_up(at);
        harness.settle();
        expected
            .move_panel("One", &[], Zone::Top)
            .expect("both panels exist");
        assert_eq!(model.get(), expected);
        assert!(!harness.app().needs_frame());
        assert!(!harness.frame().layout_ran);
    }
}

#[test]
fn a_floating_window_lets_go_of_a_finger_that_was_taken_away() {
    let base = Rect::new(40.0, 50.0, 240.0, 170.0);
    let model = RwSignal::new(floating_at("One", base));
    let mut harness = window(model.clone(), Builds::default());
    harness.touch_down(1, Point { x: 57.0, y: 72.0 });
    harness.touch_cancel(1);
    harness.move_to(Point { x: 60.0, y: 72.0 });
    harness.move_to(Point { x: 80.0, y: 72.0 });
    assert_eq!(floating_rect(&model, "One"), base);
}

#[test]
fn a_held_tab_of_an_overflowing_strip_is_dragged_or_opens_its_menu() {
    TextSystem::bundled_only().install();
    let keys: Vec<String> = (0..8).map(|at| format!("Panel {at}")).collect();
    let names: Vec<&str> = keys.iter().map(String::as_str).collect();
    let model = RwSignal::new(layout(&names, "Panel 0"));
    let edits = model.clone();
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        panel().column().child(
            dock(edits, |key| DockPanel::new(key, panel))
                .width(pct(100.0))
                .height(px(200.0))
                .shrink(0.0),
        )
    });
    harness.settle();
    let tab = tab_edge(&mut harness, "Panel 1", true);

    harness.touch_down(1, tab);
    harness.advance(Duration::from_millis(500));
    harness.settle();
    assert!(!shows(&mut harness, Role::MenuItem, "Move left"));
    harness.touch_up(1, tab);
    harness.settle();
    assert!(shows(&mut harness, Role::MenuItem, "Move left"));
    harness.press_key(Key::Escape);
    harness.settle();

    let tab = tab_edge(&mut harness, "Panel 1", true);
    let outside = Point { x: 150.0, y: 270.0 };
    harness.touch_down(1, tab);
    harness.advance(Duration::from_millis(500));
    harness.touch_move(1, outside);
    harness.frame();
    harness.touch_up(1, outside);
    harness.settle();
    assert!(!shows(&mut harness, Role::MenuItem, "Move left"));
    floating_rect(&model, "Panel 1");
}

#[test]
fn the_tabs_grow_with_the_text_the_person_wants() {
    let model = RwSignal::new(layout(&["One", "Two"], "One"));
    let mut harness = window(model, Builds::default());
    for (times, height) in [(2.0, 72.0), (0.5, 36.0), (1.0, 36.0)] {
        let scale = TextScale::sampled(TextScale::SAMPLED.map(|size| times * size));
        harness.app().set_text_scale(scale);
        harness.settle();
        let tab = named(&mut harness, Role::Tab, "One").bounds;
        let strip = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::TabList)
            .expect("the group has tabs")
            .bounds;
        assert!(strip.height() >= height - 1.0, "{times}: {strip:?}");
        assert_eq!(tab.height(), strip.height(), "{times}");
        assert!(strip.height() <= height, "{times}: {strip:?}");
    }
}
