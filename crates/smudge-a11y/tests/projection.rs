//! Tests of the projection from an app's semantics onto AccessKit updates.

use std::collections::BTreeMap;

use smudge_a11y::Projection;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{Element, IntoElement, Placement, for_each, show};
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::{
    Announcer, Checked, Politeness, Role, ScrollDirection, Semantics, SortDirection, TextAffinity,
    TextOffset, TextRun, TextSelection, ValueRange,
};
use smudge_core::style::{Overflow, px};
use smudge_core::theme::ColorValue;
use smudge_core::widget::{PaintCx, Panel, Widget};

use accesskit::{Action, NodeId, Role as AccessKitRole, Toggled};
use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

/// The node id the projection uses for the window root.
const WINDOW_ROOT: NodeId = NodeId(u64::MAX);

/// A widget whose semantics report the text they were built with as their
/// value, the way a static text does.
struct Text(&'static str);

impl Widget for Text {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            value: Some(self.0.to_owned()),
            ..Semantics::new(Role::Label)
        })
    }
}

/// Builds a headless app at the surface size used by the projection tests.
fn app_with<E: IntoElement>(build: impl FnOnce() -> E) -> App {
    App::new(
        AppConfig {
            viewport: Size {
                width: 200.0,
                height: 100.0,
            },
            scale: 2.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        build,
    )
}

/// Runs a frame and returns the tree update the projection builds.
fn update_after_frame(
    app: &mut App,
    projection: &mut Projection,
    full: bool,
) -> accesskit::TreeUpdate {
    app.frame();
    projection.update(app, 400.0, 200.0, 2.0, full)
}

/// Returns the accesskit node the projection built for the projected node
/// with `role`, failing the test when there is not exactly one.
fn node_with_role(update: &accesskit::TreeUpdate, role: AccessKitRole) -> &accesskit::Node {
    let matches: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == role)
        .collect();
    assert_eq!(matches.len(), 1, "exactly one node has the role {role:?}");
    &matches[0].1
}

/// Returns the accesskit node with `role` and `label`, failing the test when
/// there is not exactly one.
fn node_with_label<'a>(
    update: &'a accesskit::TreeUpdate,
    role: AccessKitRole,
    label: &str,
) -> &'a accesskit::Node {
    let matches: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == role && node.label() == Some(label))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "exactly one node has the role {role:?} named {label:?}"
    );
    &matches[0].1
}

/// Returns the node id the projection assigned to the node with `role`.
fn id_with_role(update: &accesskit::TreeUpdate, role: AccessKitRole) -> NodeId {
    let matches: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == role)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(matches.len(), 1, "exactly one node has the role {role:?}");
    matches[0]
}

#[test]
fn a_full_update_carries_the_window_and_every_projected_node() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("OK")
                    .focusable()
                    .on_press(|| {}),
            )
            .child(Element::new(Text("hello")))
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    let tree = update
        .tree
        .as_ref()
        .expect("a full update carries the tree");
    assert_eq!(tree.root, WINDOW_ROOT);
    assert_eq!(update.tree_id, accesskit::TreeId::ROOT);

    let window = node_with_role(&update, AccessKitRole::Window);
    assert_eq!(
        window.bounds(),
        Some(accesskit::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 400.0,
            y1: 200.0,
        })
    );

    let button = node_with_role(&update, AccessKitRole::Button);
    assert_eq!(button.label().map(str::to_owned), Some("OK".to_owned()));
    assert!(button.supports_action(Action::Click) || button.child_supports_action(Action::Click));
    assert!(button.supports_action(Action::Focus));
    assert!(!button.is_disabled());

    let text = node_with_role(&update, AccessKitRole::Label);
    assert_eq!(
        text.label(),
        None,
        "a static text takes its name from its value"
    );
    assert_eq!(text.value().map(str::to_owned), Some("hello".to_owned()));

    // The window, the group, the button and the text, and nothing else.
    assert_eq!(update.nodes.len(), 4);
}

/// A text field that reports `role` and holds `value`.
struct Field(Role, &'static str);

impl Widget for Field {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            value: Some(self.1.to_owned()),
            ..Semantics::new(self.0)
        })
    }
}

#[test]
fn a_password_field_projects_as_a_password_input_a_reader_keeps_quiet_about() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(Field(Role::PasswordInput, "\u{2022}\u{2022}")))
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);
    let field = node_with_role(&update, AccessKitRole::PasswordInput);
    assert_eq!(field.value(), Some("\u{2022}\u{2022}"));
    let tree = Tree::new(update, true);
    let group = tree
        .state()
        .root()
        .children()
        .next()
        .expect("the window holds the group");
    let password = group.children().next().expect("the group holds the field");
    assert!(password.is_text_input() && password.is_password_input());
}

#[test]
fn a_field_that_hides_its_text_is_a_password_whatever_role_the_app_gives_it() {
    for role in [Role::TextInput, Role::Group, Role::Heading, Role::Link] {
        let mut app =
            app_with(move || Element::new(Field(Role::PasswordInput, "\u{2022}")).role(role));
        let mut projection = Projection::new("Smudge");
        let update = update_after_frame(&mut app, &mut projection, true);
        let field = node_with_role(&update, AccessKitRole::PasswordInput);
        assert_eq!(field.value(), Some("\u{2022}"));
        assert_eq!(field.label(), None, "the text names nothing");
    }
}

#[test]
fn a_multi_line_text_field_projects_as_a_multi_line_input() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(Field(Role::TextInput, "one line")))
            .child(Element::new(Field(
                Role::MultilineTextInput,
                "first\nsecond",
            )))
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);
    let area = node_with_role(&update, AccessKitRole::MultilineTextInput);
    assert_eq!(area.value(), Some("first\nsecond"));
    let field = node_with_role(&update, AccessKitRole::TextInput);
    assert_eq!(field.value(), Some("one line"));

    // The platform adapters read the multi-line state from the role.
    let tree = Tree::new(update, true);
    let group = tree
        .state()
        .root()
        .children()
        .next()
        .expect("the window holds the group");
    let multiline: Vec<_> = group
        .children()
        .map(|node| (node.is_text_input(), node.is_multiline()))
        .collect();
    assert_eq!(multiline, [(true, false), (true, true)]);
}

#[test]
fn bounds_land_where_the_widgets_draw_at_the_app_scale() {
    let mut app = app_with(|| {
        Element::new(Panel).child(
            Element::new(Panel)
                .role(Role::Group)
                .width(px(100.0))
                .height(px(50.0)),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();

    let update = projection.update(&mut app, 400.0, 200.0, 2.0, true);
    let group = node_with_role(&update, AccessKitRole::Group);
    let bounds = group.bounds().expect("a laid-out node has bounds");
    assert_eq!(bounds.x0, 0.0);
    assert_eq!(bounds.y0, 0.0);
    assert_eq!(bounds.x1, 200.0, "100.0 logical at scale 2");
    assert_eq!(bounds.y1, 100.0, "50.0 logical at scale 2");
}

#[test]
fn a_child_of_an_unprojected_node_attaches_to_the_nearest_projected_ancestor() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(Panel).child(Element::new(Text("deep"))))
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    let text_id = id_with_role(&update, AccessKitRole::Label);
    let group_id = id_with_role(&update, AccessKitRole::Group);
    assert_eq!(
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == WINDOW_ROOT)
            .map(|(_, node)| node.children().to_vec()),
        Some(vec![group_id]),
    );
    assert_eq!(
        node_with_role(&update, AccessKitRole::Group).children(),
        &[text_id],
        "the unprojected panel between them is skipped"
    );
}

#[test]
fn focus_reports_the_focused_node_and_falls_back_to_the_window() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("OK")
                    .focusable()
                    .on_press(|| {}),
            )
            .child(Element::new(Text("plain")))
    });
    let mut projection = Projection::new("Smudge");
    app.frame();

    let update = projection.update(&mut app, 400.0, 200.0, 2.0, true);
    assert_eq!(update.focus, WINDOW_ROOT, "nothing is focused yet");

    let button_id = app
        .semantics_nodes()
        .iter()
        .find(|node| node.role == Role::Button)
        .map(|node| node.id)
        .expect("the button projects");
    assert!(app.request_focus(button_id));
    app.frame();
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    assert_eq!(update.focus, NodeId(button_id.as_u64()));
}

#[test]
fn a_filtering_field_names_the_option_its_keys_act_on() {
    let mut app = app_with(|| {
        let cities = || vec!["Oslo".to_owned(), "Paris".to_owned()];
        smudge_widgets::combobox(cities, RwSignal::new(None))
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let field = node_with_role(&update, AccessKitRole::EditableComboBox);
    assert_eq!(field.is_expanded(), Some(false));
    assert_eq!(field.active_descendant(), None);

    let press = |app: &mut App, key| {
        app.handle_event(InputEvent::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        app.frame();
        app.frame();
    };
    press(&mut app, Key::Tab);
    press(&mut app, Key::ArrowDown);
    press(&mut app, Key::ArrowDown);
    let update = projection.update(&mut app, 400.0, 200.0, 1.0, true);
    let field = node_with_role(&update, AccessKitRole::EditableComboBox);
    assert_eq!(field.is_expanded(), Some(true));
    let named = update
        .nodes
        .iter()
        .find(|(id, _)| Some(*id) == field.active_descendant());
    let (_, option) = named.expect("the active option is in the tree");
    assert_eq!(option.label(), Some("Paris"));
    assert_eq!(option.role(), AccessKitRole::ListBoxOption);

    press(&mut app, Key::Escape);
    let update = projection.update(&mut app, 400.0, 200.0, 1.0, true);
    let field = node_with_role(&update, AccessKitRole::EditableComboBox);
    assert_eq!(field.is_expanded(), Some(false));
    assert_eq!(field.active_descendant(), None);
}

#[test]
fn an_incremental_update_carries_only_the_changed_node() {
    let name = RwSignal::new(String::from("before"));
    let mut app = app_with(|| {
        let name = name.clone();
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label(move || name.get())
                .focusable()
                .on_press(|| {}),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let before = projection.update(&mut app, 400.0, 200.0, 2.0, true);

    name.set(String::from("after"));
    let update = update_after_frame(&mut app, &mut projection, false);

    assert!(
        update.tree.is_none(),
        "an incremental update carries no tree"
    );
    let button = node_with_role(&update, AccessKitRole::Button);
    assert_eq!(button.label().map(str::to_owned), Some("after".to_owned()));
    let button_id = app
        .semantics_nodes()
        .iter()
        .find(|node| node.role == Role::Button)
        .map(|node| NodeId(node.id.as_u64()));
    assert_eq!(
        update.nodes.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![button_id.expect("the button projects")],
        "only the renamed button is in the update",
    );
    let _ = before;
}

#[test]
fn a_press_through_the_projection_runs_the_handler() {
    let pressed = RwSignal::new(0u32);
    let mut app = app_with(|| {
        let pressed = pressed.clone();
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label("OK")
                .on_press(move || pressed.update(|count| *count += 1)),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let _ = projection.update(&mut app, 400.0, 200.0, 2.0, true);

    let button_id = app
        .semantics_nodes()
        .iter()
        .find(|node| node.role == Role::Button)
        .map(|node| node.id)
        .expect("the button projects");
    assert!(app.press(button_id));
    assert_eq!(pressed.get(), 1);
}

#[test]
fn a_disabled_button_reports_disabled_and_presses_nothing() {
    let pressed = RwSignal::new(0u32);
    let mut app = app_with(|| {
        let pressed = pressed.clone();
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label("OK")
                .disabled(true)
                .on_press(move || pressed.update(|count| *count += 1)),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, true);

    let button = node_with_role(&update, AccessKitRole::Button);
    assert!(button.is_disabled());
    assert!(
        button.supports_action(Action::Click),
        "the action stays offered"
    );
    assert!(!button.supports_action(Action::Focus));

    let button_id = app
        .semantics_nodes()
        .iter()
        .find(|node| node.role == Role::Button)
        .map(|node| node.id)
        .expect("the button projects");
    assert!(!app.press(button_id));
    assert_eq!(pressed.get(), 0);
}

#[test]
fn a_hidden_node_leaves_the_projection_and_returns_when_shown() {
    let shown = RwSignal::new(true);
    let mut app = app_with(|| {
        let shown = shown.clone();
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label("OK")
                .hidden(move || !shown.get())
                .focusable()
                .on_press(|| {}),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, true);
    assert!(
        node_with_role(&update, AccessKitRole::Button)
            .bounds()
            .is_some(),
        "the visible button projects"
    );

    shown.set(false);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert!(
        !update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == AccessKitRole::Button),
        "the hidden button is not rebuilt"
    );

    shown.set(true);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == AccessKitRole::Button),
        "the shown button is rebuilt"
    );
}

#[test]
fn a_repaint_that_changes_nothing_projected_sends_no_node() {
    let shade = RwSignal::new(Color::WHITE);
    let mut app = app_with(|| {
        let shade = shade.clone();
        Element::new(Panel).role(Role::Group).child(
            Element::new(Text("value"))
                .width(px(40.0))
                .height(px(20.0))
                .background(move || ColorValue::from(shade.get())),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let _ = projection.update(&mut app, 400.0, 200.0, 2.0, true);

    shade.set(Color::BLACK);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert!(
        update.nodes.is_empty(),
        "a node whose projection did not change is not sent again: {:?}",
        update.nodes
    );
}

#[test]
fn an_update_with_no_changes_carries_no_nodes() {
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label("OK")
                .on_press(|| {}),
        )
    });
    let mut projection = Projection::new("Smudge");
    app.frame();
    let _ = projection.update(&mut app, 400.0, 200.0, 2.0, true);
    assert!(!app.has_a11y_changes(), "a settled app has no changes");

    app.frame();
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    assert!(update.tree.is_none());
    assert!(update.nodes.is_empty(), "a quiet frame rebuilds nothing");
}

#[test]
fn an_app_with_no_semantics_projects_only_the_window() {
    let mut app = app_with(|| Element::new(Panel));
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    assert_eq!(update.nodes.len(), 1);
    assert_eq!(update.nodes[0].0, WINDOW_ROOT);
    assert_eq!(update.nodes[0].1.role(), AccessKitRole::Window);
}

#[test]
fn the_initial_tree_names_each_role_under_its_parent() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("Save")
                    .focusable()
                    .on_press(|| {})
                    .child(Element::new(Text("Save"))),
            )
            .child(
                Element::new(Panel)
                    .role(Role::List)
                    .child(Element::new(Panel).child(Element::new(Text("first"))))
                    .child(Element::new(Text("second"))),
            )
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    let tree = Tree::new(update, true);
    let mut outline = String::new();
    write_outline(tree.state().root(), 0, &mut outline);
    insta::assert_snapshot!(outline);
}

/// Appends one line per node below `node`, indented by depth, with the role,
/// the label and the value.
fn write_outline(node: NodeRef<'_>, depth: usize, out: &mut String) {
    let data = node.data();
    out.push_str(&"  ".repeat(depth));
    out.push_str(&format!("{:?}", data.role()));
    if let Some(label) = data.label() {
        out.push_str(&format!(" label={label:?}"));
    }
    if let Some(value) = data.value() {
        out.push_str(&format!(" value={value:?}"));
    }
    out.push('\n');
    for child in node.children() {
        write_outline(child, depth + 1, out);
    }
}

/// A change handler that ignores the changes, for a tree that is only read.
struct Ignore;

impl TreeChangeHandler for Ignore {
    fn node_added(&mut self, _node: &NodeRef) {}
    fn node_updated(&mut self, _old: &NodeRef, _new: &NodeRef) {}
    fn focus_moved(&mut self, _old: Option<&NodeRef>, _new: Option<&NodeRef>) {}
    fn node_removed(&mut self, _node: &NodeRef) {}
}

/// Every node reachable from the root of `tree`, by id, and the focus.
fn reachable(tree: &Tree) -> (BTreeMap<NodeId, accesskit::Node>, NodeId) {
    fn walk(node: NodeRef<'_>, out: &mut BTreeMap<NodeId, accesskit::Node>) {
        out.insert(node.locate().0, node.data().clone());
        for child in node.children() {
            walk(child, out);
        }
    }
    let mut nodes = BTreeMap::new();
    walk(tree.state().root(), &mut nodes);
    (nodes, tree.state().focus_in_tree().locate().0)
}

/// The static texts a list row can show.
const ROW_TEXTS: [&str; 6] = ["zero", "one", "two", "three", "four", "five"];

/// One change to the app the property test drives.
#[derive(Clone, Debug)]
enum Edit {
    /// Shows or hides the text that a slot in the root holds.
    ToggleShown,
    /// Hides or shows the plain panel that holds the second button and an
    /// empty text.
    ToggleHidden,
    /// Disables or enables the first button.
    ToggleDisabled,
    /// Renames the first button.
    Rename(u8),
    /// Replaces the list rows with the ones whose bit is set, in order.
    Rows(u8),
    /// Focuses the projected focusable node at this place, if any.
    Focus(u8),
    /// Resizes the surface to this width.
    Resize(u16),
    /// Scrolls the view that holds the list to this place.
    Scroll(u8),
    /// Makes that view this high.
    Height(u8),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        Just(Edit::ToggleShown),
        Just(Edit::ToggleHidden),
        Just(Edit::ToggleDisabled),
        any::<u8>().prop_map(Edit::Rename),
        (0u8..64).prop_map(Edit::Rows),
        any::<u8>().prop_map(Edit::Focus),
        (100u16..800).prop_map(Edit::Resize),
        (0u8..70).prop_map(Edit::Scroll),
        (0u8..70).prop_map(Edit::Height),
    ]
}

/// Writes a failure to `tests/proptest-regressions/`, beside this test, where
/// it is kept under version control.
fn config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/proptest-regressions/projection.txt"
        )))),
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn incremental_updates_keep_the_tree_equal_to_a_full_rebuild(
        edits in proptest::collection::vec(edit(), 1..12),
        only_visible in any::<bool>(),
    ) {
        let project = || {
            let mut projection = Projection::new("Smudge");
            if only_visible {
                projection.leave_out_hidden();
            }
            projection
        };
        let offset = RwSignal::new(0u8);
        let height = RwSignal::new(25u8);
        let shown = RwSignal::new(false);
        let hidden = RwSignal::new(false);
        let disabled = RwSignal::new(false);
        let name = RwSignal::new(String::from("first"));
        let rows = RwSignal::new(vec![0u8, 1]);
        let mut app = {
            let (shown, hidden, disabled, name, rows) =
                (shown.clone(), hidden.clone(), disabled.clone(), name.clone(), rows.clone());
            let (offset, height) = (offset.clone(), height.clone());
            app_with(move || {
                Element::new(Panel)
                    .child(
                        Element::new(Panel)
                            .role(Role::Button)
                            .accessible_label(move || name.get())
                            .disabled(move || disabled.get())
                            .focusable()
                            .on_press(|| {})
                            .child(Element::new(Text("first"))),
                    )
                    .child(show(move || shown.get(), || Element::new(Text("shown"))))
                    .child(
                        Element::new(Panel)
                            .hidden(move || hidden.get())
                            .child(
                                Element::new(Panel)
                                    .role(Role::Button)
                                    .accessible_label("second")
                                    .focusable()
                                    .on_press(|| {}),
                            )
                            // An empty box at the origin, clipped to nothing,
                            // keeps the rectangle and clip a hidden node has,
                            // so showing it moves nothing.
                            .child(
                                Element::new(Panel)
                                    .absolute()
                                    .size(Size::default())
                                    .clip(true)
                                    .child(Element::new(Text("tucked")).absolute()),
                            ),
                    )
                    .child(
                        Element::new(Panel)
                            .height(move || px(f32::from(height.get())))
                            .overflow(Overflow::Scroll)
                            .scroll_offset(move || Point { x: 0.0, y: f32::from(offset.get()) })
                            .child(Element::new(Panel).role(Role::List).shrink(0.0).child(
                                Element::new(Panel).column().child(for_each(
                                    move || rows.get(),
                                    |row| *row,
                                    |row| {
                                        let text = Element::new(Text(ROW_TEXTS[usize::from(row)]));
                                        Element::new(Panel)
                                            .role(Role::ListItem)
                                            .focusable()
                                            .size(Size::new(40.0, 10.0))
                                            .shrink(0.0)
                                            .child(text)
                                    },
                                )),
                            )),
                    )
            })
        };
        let mut projection = project();
        let mut width = 400.0;
        app.frame();
        let mut tree = Tree::new(projection.update(&mut app, width, 200.0, 2.0, true), true);

        for edit in edits {
            match edit {
                Edit::ToggleShown => shown.update(|shown| *shown = !*shown),
                Edit::ToggleHidden => hidden.update(|hidden| *hidden = !*hidden),
                Edit::ToggleDisabled => disabled.update(|disabled| *disabled = !*disabled),
                Edit::Rename(suffix) => name.set(format!("renamed {suffix}")),
                Edit::Rows(bits) => rows.set((0..6).filter(|row| bits & (1 << row) != 0).collect()),
                Edit::Focus(at) => {
                    let focusable: Vec<_> = app
                        .semantics_nodes()
                        .into_iter()
                        .filter(|node| node.focusable)
                        .collect();
                    if !focusable.is_empty() {
                        app.request_focus(focusable[usize::from(at) % focusable.len()].id);
                    }
                }
                Edit::Resize(next) => width = f64::from(next),
                Edit::Scroll(next) => offset.set(next),
                Edit::Height(next) => height.set(next),
            }
            app.frame();
            let update = projection.update(&mut app, width, 200.0, 2.0, false);
            tree.update_and_process_changes(update, &mut Ignore);

            let fresh = project().update(&mut app, width, 200.0, 2.0, true);
            prop_assert_eq!(reachable(&tree), reachable(&Tree::new(fresh, true)));
        }
    }
}

/// A column header whose widget reports an ascending sort.
struct SortedHeader;

impl Widget for SortedHeader {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            sort_direction: Some(SortDirection::Ascending),
            ..Semantics::new(Role::ColumnHeader)
        })
    }
}

#[test]
fn clearing_a_sort_direction_reaches_an_incremental_reader() {
    let sort = RwSignal::new(None);
    let bound = sort.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Row)
            .child(Element::new(SortedHeader).accessible_label("Name"))
            .child(
                Element::new(SortedHeader)
                    .accessible_label("Size")
                    .accessible_sort_direction(move || bound.get()),
            )
    });
    let mut projection = Projection::new("Smudge");
    let mut tree = Tree::new(update_after_frame(&mut app, &mut projection, true), true);
    for (direction, expected) in [
        (None, None),
        (
            Some(SortDirection::Descending),
            Some(accesskit::SortDirection::Descending),
        ),
        (None, None),
        (
            Some(SortDirection::Ascending),
            Some(accesskit::SortDirection::Ascending),
        ),
        (None, None),
    ] {
        sort.set(direction);
        let update = update_after_frame(&mut app, &mut projection, false);
        assert!(
            update
                .nodes
                .iter()
                .all(|(_, node)| node.label() != Some("Name")),
            "the sibling is not sent again"
        );
        tree.update_and_process_changes(update, &mut Ignore);
        let fresh = Projection::new("Smudge").update(&mut app, 400.0, 200.0, 2.0, true);
        assert_eq!(reachable(&tree), reachable(&Tree::new(fresh, true)));
        let shown: Vec<_> = reachable(&tree)
            .0
            .into_values()
            .filter(|node| node.role() == AccessKitRole::ColumnHeader)
            .map(|node| (node.label().map(str::to_owned), node.sort_direction()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    Some("Name".to_owned()),
                    Some(accesskit::SortDirection::Ascending)
                ),
                (Some("Size".to_owned()), expected),
            ]
        );
    }
}

/// The id of the projected node with `role` in `app`.
fn projected(app: &App, role: Role) -> smudge_core::tree::WidgetId {
    app.semantics_nodes()
        .iter()
        .find(|node| node.role == role)
        .map(|node| node.id)
        .expect("the node projects")
}

#[test]
fn a_switch_reports_its_state_and_a_press_toggles_it() {
    let on = RwSignal::new(false);
    let mut app = app_with(|| {
        let (read, flip) = (on.clone(), on.clone());
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Switch)
                .accessible_label("Wi-Fi")
                .accessible_checked(move || Checked::from(read.get()))
                .focusable()
                .on_press(move || flip.update(|on| *on = !*on)),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let switch = node_with_role(&update, AccessKitRole::Switch);
    assert_eq!(switch.toggled(), Some(Toggled::False));
    assert!(
        switch.supports_action(Action::Click),
        "a screen reader can press it"
    );

    assert!(app.press(projected(&app, Role::Switch)));
    let update = update_after_frame(&mut app, &mut projection, false);
    let switch = node_with_role(&update, AccessKitRole::Switch);
    assert_eq!(
        switch.toggled(),
        Some(Toggled::True),
        "the press turned it on"
    );
}

#[test]
fn a_checkbox_reports_a_mixed_state() {
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::CheckBox)
                .accessible_label("Select all")
                .accessible_checked(Checked::Mixed)
                .on_press(|| {}),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let checkbox = node_with_role(&update, AccessKitRole::CheckBox);
    assert_eq!(checkbox.toggled(), Some(Toggled::Mixed));
    assert_eq!(
        checkbox.label().map(str::to_owned),
        Some("Select all".to_owned())
    );
}

#[test]
fn a_radio_button_reports_its_state_its_place_and_its_set() {
    let chosen = RwSignal::new(1_usize);
    let mut app = app_with(|| {
        let (small, medium) = (chosen.clone(), chosen.clone());
        Element::new(Panel)
            .role(Role::Group)
            .accessible_label("Size")
            .accessible_set_size(3)
            .child(
                Element::new(Panel)
                    .role(Role::RadioButton)
                    .accessible_label("Small")
                    .accessible_checked(move || Checked::from(small.get() == 0))
                    .accessible_position(0)
                    .on_press(|| {}),
            )
            .child(
                Element::new(Panel)
                    .role(Role::RadioButton)
                    .accessible_label("Medium")
                    .accessible_checked(move || Checked::from(medium.get() == 1))
                    .accessible_position(1),
            )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let group = node_with_label(&update, AccessKitRole::Group, "Size");
    assert_eq!(
        group.size_of_set(),
        Some(3),
        "the size of the set lives on the container"
    );
    let small = node_with_label(&update, AccessKitRole::RadioButton, "Small");
    assert_eq!(small.toggled(), Some(Toggled::False));
    assert_eq!(small.label(), Some("Small"));
    assert_eq!(small.position_in_set(), Some(0));
    assert_eq!(small.size_of_set(), None);
    assert!(!small.is_read_only(), "a press handler makes it operable");

    let medium = node_with_label(&update, AccessKitRole::RadioButton, "Medium");
    assert_eq!(medium.toggled(), Some(Toggled::True));
    assert_eq!(medium.position_in_set(), Some(1));
    assert!(
        medium.is_read_only(),
        "a radio without a press handler reads as read only"
    );

    chosen.set(2);
    let update = update_after_frame(&mut app, &mut projection, false);
    let medium = node_with_label(&update, AccessKitRole::RadioButton, "Medium");
    assert_eq!(
        medium.toggled(),
        Some(Toggled::False),
        "a value no option holds checks none"
    );
}

#[test]
fn a_color_well_reports_its_color_in_hex() {
    let color = RwSignal::new(Color::rgb(255, 128, 0));
    let mut app = app_with(|| {
        let picked = color.clone();
        smudge_widgets::color_picker(picked).accessible_label("Brush color")
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let well = node_with_label(&update, AccessKitRole::ColorWell, "Brush color");
    assert_eq!(well.label(), Some("Brush color"));
    assert_eq!(well.value(), Some("#ff8000"));
    assert_eq!(well.is_expanded(), Some(false));

    color.set(Color::rgba(1, 2, 3, 4));
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_label(&update, AccessKitRole::ColorWell, "Brush color").value(),
        Some("#01020304"),
        "a new color sends the node, with its alpha once it lets light through"
    );
}

#[test]
fn a_progress_bar_reports_its_value_in_its_range_as_it_moves() {
    let done = RwSignal::new(0.25f64);
    let total = RwSignal::new(1.0f64);
    let mut app = app_with(|| {
        let (done, total) = (done.clone(), total.clone());
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::ProgressBar)
                .accessible_label("Upload")
                .accessible_range(move || ValueRange {
                    value: done.get(),
                    min: 0.0,
                    max: total.get(),
                }),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(bar.numeric_value(), Some(0.25));
    assert_eq!(bar.min_numeric_value(), Some(0.0));
    assert_eq!(bar.max_numeric_value(), Some(1.0));

    done.set(0.75);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.numeric_value(),
        Some(0.75),
        "the new progress reaches the tree"
    );

    total.set(3.0);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.max_numeric_value(),
        Some(3.0),
        "the new total reaches the tree"
    );

    done.set(5.0);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.numeric_value(),
        Some(3.0),
        "a value past the range reads as its end"
    );

    done.set(f64::NAN);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.numeric_value(),
        None,
        "a value that is not finite reads as busy"
    );

    done.set(1.0);
    total.set(f64::NAN);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.numeric_value(),
        None,
        "a range that is not finite reads as busy"
    );

    total.set(-1.0);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(
        bar.numeric_value(),
        None,
        "a range that runs backwards reads as busy"
    );

    total.set(f64::INFINITY);
    let update = update_after_frame(&mut app, &mut projection, false);
    let bar = node_with_role(&update, AccessKitRole::ProgressIndicator);
    assert_eq!(bar.numeric_value(), None, "an endless range reads as busy");
}

#[test]
fn a_checkbox_without_a_press_handler_reads_as_read_only() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::CheckBox)
                    .accessible_checked(true),
            )
            .child(
                Element::new(Panel)
                    .role(Role::Switch)
                    .accessible_checked(true)
                    .on_press(|| {}),
            )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert!(node_with_role(&update, AccessKitRole::CheckBox).is_read_only());
    assert!(!node_with_role(&update, AccessKitRole::Switch).is_read_only());
}

/// A widget that reports itself as a checked checkbox with a value in a
/// range, the way a widget of an app's own would.
struct OwnCheckBox;

impl Widget for OwnCheckBox {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            checked: Some(Checked::True),
            range: Some(ValueRange {
                value: 3.0,
                min: 0.0,
                max: 5.0,
            }),
            ..Semantics::new(Role::CheckBox)
        })
    }
}

#[test]
fn a_widget_reports_its_own_state_and_the_element_overrides_it() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(OwnCheckBox))
            .child(
                Element::new(OwnCheckBox)
                    .role(Role::Switch)
                    .accessible_checked(false)
                    .accessible_range(ValueRange {
                        value: 1.0,
                        min: 0.0,
                        max: 2.0,
                    }),
            )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let own = node_with_role(&update, AccessKitRole::CheckBox);
    assert_eq!(own.toggled(), Some(Toggled::True));
    assert_eq!(own.numeric_value(), Some(3.0));
    assert_eq!(own.max_numeric_value(), Some(5.0));
    let overridden = node_with_role(&update, AccessKitRole::Switch);
    assert_eq!(overridden.toggled(), Some(Toggled::False));
    assert_eq!(overridden.numeric_value(), Some(1.0));
    assert_eq!(overridden.max_numeric_value(), Some(2.0));
}

/// Lists `count` buttons of 20 pixels in a scroll view as high as the window,
/// with a menu that hangs on the first one.
fn long_page(count: usize) -> (App, RwSignal<bool>) {
    let open = RwSignal::new(false);
    let opens = open.clone();
    let app = app_with(move || {
        let rows = (0..count).map(|row| {
            let button = Element::new(Panel)
                .role(Role::Button)
                .accessible_label(format!("{row}"))
                .size(Size::new(100.0, 20.0))
                .shrink(0.0)
                .focusable()
                .on_press(|| {});
            if row > 0 {
                return button;
            }
            button.overlay(opens.clone(), Placement::Below, || {
                Element::new(Panel)
                    .role(Role::Menu)
                    .size(Size::new(50.0, 30.0))
            })
        });
        let list = Element::new(Panel).role(Role::Group).column().shrink(0.0);
        smudge_widgets::scroll(rows.fold(list, |list, row| list.child(row))).height(px(100.0))
    });
    (app, open)
}

/// Returns a projection that leaves out what does not show, and the tree a
/// reader has from its first update.
fn cut_tree(app: &mut App) -> (Projection, Tree) {
    let mut projection = Projection::new("Smudge");
    projection.leave_out_hidden();
    for _ in 0..3 {
        app.frame();
    }
    let tree = Tree::new(projection.update(app, 400.0, 200.0, 2.0, true), true);
    (projection, tree)
}

/// The labels of the buttons in `nodes`, in order.
fn buttons<'a>(nodes: impl Iterator<Item = &'a accesskit::Node>) -> Vec<usize> {
    let mut labels: Vec<usize> = nodes
        .filter(|node| node.role() == AccessKitRole::Button)
        .map(|node| node.label().expect("a button has a name"))
        .map(|name| name.parse().expect("the name is a number"))
        .collect();
    labels.sort_unstable();
    labels
}

const MIDDLE: Point = Point { x: 50.0, y: 50.0 };

#[test]
fn a_page_that_moves_past_its_view_sends_only_what_shows() {
    let (mut app, _) = long_page(1000);
    let (mut projection, mut tree) = cut_tree(&mut app);
    assert_eq!(buttons(reachable(&tree).0.values()), [0, 1, 2, 3, 4]);
    let mut top = 0;
    for step in [30, 30, 40, 400, 4000] {
        wheel_at(&mut app, MIDDLE, step as f32);
        top += step;
        let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
        let shown: Vec<usize> = (top / 20..(top + 119) / 20).collect();
        assert_eq!(buttons(update.nodes.iter().map(|(_, node)| node)), shown);
        assert!(update.nodes.iter().all(|(_, node)| node.live().is_none()));
        let page = node_with_role(&update, AccessKitRole::Group);
        assert_eq!(page.children().len(), shown.len());
        let view = node_with_role(&update, AccessKitRole::ScrollView);
        assert_eq!(view.scroll_y(), Some(f64::from(top as u32 * 2)));
        tree.update_and_process_changes(update, &mut Ignore);
        let nodes = reachable(&tree).0;
        assert_eq!(buttons(nodes.values()), shown);
        let mut bounds = nodes.values().filter_map(accesskit::Node::bounds);
        assert!(bounds.all(|bounds| bounds.y0 >= 0.0 && bounds.y1 <= 200.0));
    }
}

#[test]
fn a_page_beside_the_visible_one_is_sent_once_it_comes_into_view() {
    let left = RwSignal::new(0.0);
    let turned = left.clone();
    let mut app = app_with(move || {
        let page = |first: usize| {
            let rows = (first..first + 2000).map(|row| {
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label(format!("{row}"))
                    .size(Size::new(200.0, 20.0))
                    .shrink(0.0)
            });
            let list = Element::new(Panel).column().shrink(0.0);
            smudge_widgets::scroll(rows.fold(list, |list, row| list.child(row)))
                .size(Size::new(200.0, 100.0))
                .shrink(0.0)
        };
        let pager = Element::new(Panel)
            .row()
            .size(Size::new(200.0, 100.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: turned.get(),
                y: 0.0,
            });
        Element::new(Panel).child(pager.child(page(0)).child(page(2000)))
    });
    let (mut projection, mut tree) = cut_tree(&mut app);
    wheel_at(&mut app, MIDDLE, 200.0);
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    let shown = buttons(update.nodes.iter().map(|(_, node)| node));
    assert_eq!(shown, [10, 11, 12, 13, 14], "nothing of the other page");
    tree.update_and_process_changes(update, &mut Ignore);
    for (at, shown) in [
        (200.0, vec![2000, 2001, 2002, 2003, 2004]),
        (0.0, vec![10, 11, 12, 13, 14]),
    ] {
        left.set(at);
        let update = update_after_frame(&mut app, &mut projection, false);
        tree.update_and_process_changes(update, &mut Ignore);
        assert_eq!(buttons(reachable(&tree).0.values()), shown);
    }
}

#[test]
fn a_menu_stays_when_what_it_hangs_on_is_scrolled_away() {
    let (mut app, open) = long_page(50);
    let (mut projection, mut tree) = cut_tree(&mut app);
    wheel_at(&mut app, MIDDLE, 400.0);
    open.set(true);
    for _ in 0..4 {
        app.frame();
    }
    let menu = projected(&app, Role::Menu);
    assert!(app.is_projected(menu) && app.visible_bounds(menu).is_none_or(|part| part.y1 <= 100.0));
    tree.update_and_process_changes(
        projection.update(&mut app, 400.0, 200.0, 2.0, false),
        &mut Ignore,
    );
    let nodes = reachable(&tree).0;
    assert!(!buttons(nodes.values()).contains(&0));
    assert!(
        nodes
            .values()
            .any(|node| node.role() == AccessKitRole::Menu)
    );
}

#[test]
fn a_focused_node_stays_without_bounds_when_it_is_scrolled_away() {
    let (mut app, _) = long_page(50);
    let (mut projection, mut tree) = cut_tree(&mut app);
    let first = projected(&app, Role::Button);
    app.request_focus(first);
    app.frame();
    wheel_at(&mut app, MIDDLE, 400.0);
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    assert_eq!(update.focus, NodeId(first.as_u64()));
    tree.update_and_process_changes(update, &mut Ignore);
    let nodes = reachable(&tree).0;
    let button = &nodes[&NodeId(first.as_u64())];
    assert_eq!((button.label(), button.bounds()), (Some("0"), None));
    app.clear_focus();
    app.frame();
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    tree.update_and_process_changes(update, &mut Ignore);
    assert!(!reachable(&tree).0.contains_key(&NodeId(first.as_u64())));
}

/// Scrolls the view under `at` down by `down` logical pixels and runs the
/// frames that settle it.
fn wheel_at(app: &mut App, at: smudge_core::geometry::Point, down: f32) {
    use smudge_core::input::InputEvent;
    app.handle_event(InputEvent::pointer_moved(at));
    app.handle_event(InputEvent::Wheel {
        delta: smudge_core::geometry::Point { x: 0.0, y: down },
    });
    for _ in 0..4 {
        app.frame();
    }
}

/// The place in its set of every node with `role` in `update`, sorted.
fn positions(update: &accesskit::TreeUpdate, role: AccessKitRole) -> Vec<usize> {
    let mut positions: Vec<usize> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == role)
        .filter_map(|(_, node)| node.position_in_set())
        .collect();
    positions.sort_unstable();
    positions
}

#[test]
fn a_tab_list_tells_which_way_it_runs() {
    use accesskit::Orientation;
    use smudge_widgets::tabs;
    let told = |vertical: bool| {
        let mut app = app_with(move || {
            let tabs = tabs(RwSignal::new(0_usize));
            let tabs = if vertical { tabs.vertical() } else { tabs };
            Element::new(Panel).child(tabs.tab("One", || Element::new(Panel)))
        });
        let mut projection = Projection::new("Smudge");
        let update = update_after_frame(&mut app, &mut projection, true);
        node_with_role(&update, AccessKitRole::TabList).orientation()
    };
    assert_eq!(told(false), Some(Orientation::Horizontal));
    assert_eq!(told(true), Some(Orientation::Vertical));
}

#[test]
fn a_scrolled_virtual_list_reports_each_mounted_row_among_all_its_rows() {
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).column().child(
            smudge_widgets::virtual_list(|| 3000, 20.0, |_| Element::new(Panel).height(px(20.0)))
                .height(px(100.0)),
        )
    });
    for _ in 0..4 {
        app.frame();
    }
    wheel_at(
        &mut app,
        smudge_core::geometry::Point { x: 50.0, y: 50.0 },
        800.0,
    );
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let list = node_with_role(&update, AccessKitRole::List);
    assert_eq!(list.size_of_set(), Some(3000), "the list counts every row");
    // The view shows rows 40 to 44 from zero, and four more mount on each
    // side of them.
    let rows = positions(&update, AccessKitRole::ListItem);
    assert_eq!(
        rows,
        (36..49).collect::<Vec<_>>(),
        "only the mounted rows, by their places"
    );
}

#[test]
fn a_row_inserted_above_moves_the_places_of_the_keyed_rows_below() {
    let items: RwSignal<std::rc::Rc<[u32]>> = RwSignal::new((0..100).collect());
    let mut app = app_with(|| {
        let items = items.clone();
        Element::new(Panel).role(Role::Group).column().child(
            smudge_widgets::virtual_list_keyed(
                move || items.get(),
                |item| *item,
                20.0,
                |_| Element::new(Panel).height(px(20.0)),
            )
            .height(px(100.0)),
        )
    });
    for _ in 0..4 {
        app.frame();
    }
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&update, AccessKitRole::List).size_of_set(),
        Some(100)
    );
    let before = positions(&update, AccessKitRole::ListItem);
    assert_eq!(before.first(), Some(&0));

    items.set(std::iter::once(1000).chain(0..100).collect());
    for _ in 0..3 {
        app.frame();
    }
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::List).size_of_set(),
        Some(101)
    );
    let after = positions(&update, AccessKitRole::ListItem);
    assert!(
        after.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "the rows still hold consecutive places: {after:?}"
    );
    assert_eq!(after.first(), Some(&0), "the new row is the first");
}

#[test]
fn a_keyed_virtual_column_reports_its_rows_content_and_no_list() {
    let items: RwSignal<std::rc::Rc<[u32]>> = RwSignal::new((0..100).collect());
    let mut app = app_with(|| {
        let items = items.clone();
        Element::new(Panel).role(Role::Group).column().child(
            smudge_widgets::virtual_column_keyed(
                move || items.get(),
                |item| *item,
                20.0,
                |_| Element::new(Panel).height(px(20.0)).role(Role::Button),
            )
            .height(px(100.0)),
        )
    });
    for _ in 0..4 {
        app.frame();
    }
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert!(
        update.nodes.iter().all(|(_, node)| {
            node.role() != AccessKitRole::List && node.role() != AccessKitRole::ListItem
        }),
        "no list and no list items"
    );
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.role() == AccessKitRole::Button),
        "the rows' own content is reported"
    );
}

#[test]
fn a_set_that_grows_updates_its_size_and_leaves_its_items_alone() {
    let count = RwSignal::new(10usize);
    let mut app = app_with(|| {
        let count = count.clone();
        Element::new(Panel)
            .role(Role::List)
            .accessible_set_size(move || count.get())
            .child(
                Element::new(Panel)
                    .role(Role::ListItem)
                    .accessible_position(3),
            )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&update, AccessKitRole::List).size_of_set(),
        Some(10)
    );
    assert_eq!(
        node_with_role(&update, AccessKitRole::ListItem).position_in_set(),
        Some(3)
    );

    count.set(11);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::List).size_of_set(),
        Some(11)
    );
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.role() != AccessKitRole::ListItem),
        "the item's place did not change, so it is not sent again"
    );
}

#[test]
fn an_edit_above_a_scrolled_keyed_list_moves_the_places_of_its_rows() {
    let items: RwSignal<std::rc::Rc<[u32]>> = RwSignal::new((0..100).collect());
    let mut app = app_with(|| {
        let items = items.clone();
        Element::new(Panel).role(Role::Group).column().child(
            smudge_widgets::virtual_list_keyed(
                move || items.get(),
                |item| *item,
                20.0,
                |_| Element::new(Panel).height(px(20.0)),
            )
            .height(px(100.0)),
        )
    });
    for _ in 0..4 {
        app.frame();
    }
    wheel_at(
        &mut app,
        smudge_core::geometry::Point { x: 50.0, y: 50.0 },
        800.0,
    );
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let before = positions(&update, AccessKitRole::ListItem);
    assert!(before.first().is_some_and(|first| *first > 0), "{before:?}");

    // The same keys stay mounted, so only the places move.
    items.set(std::iter::once(1000).chain(0..100).collect());
    for _ in 0..3 {
        app.frame();
    }
    let update = update_after_frame(&mut app, &mut projection, false);
    let shifted: Vec<usize> = before.iter().map(|place| place + 1).collect();
    assert_eq!(
        positions(&update, AccessKitRole::ListItem),
        shifted,
        "an insert above moves every row down one"
    );

    items.set((1..100).collect());
    for _ in 0..3 {
        app.frame();
    }
    let update = update_after_frame(&mut app, &mut projection, false);
    let lowered: Vec<usize> = before.iter().map(|place| place - 1).collect();
    assert_eq!(
        positions(&update, AccessKitRole::ListItem),
        lowered,
        "a removal above moves every row up one"
    );
}

#[test]
fn a_heading_reports_its_level_and_is_named_by_its_text() {
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Text("Getting started"))
                .role(Role::Heading)
                .accessible_level(2),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let heading = node_with_role(&update, AccessKitRole::Heading);
    assert_eq!(
        heading.level(),
        Some(1),
        "AccessKit counts the levels from zero"
    );
    assert_eq!(
        heading.label().map(str::to_owned),
        Some("Getting started".to_owned())
    );
    assert_eq!(heading.value(), None, "the text is the name alone");
}

#[test]
fn a_link_is_named_by_its_text_unless_it_has_a_name_of_its_own() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Text("smudge.rs"))
                    .role(Role::Link)
                    .on_press(|| {}),
            )
            .child(
                Element::new(Text("docs"))
                    .role(Role::Link)
                    .accessible_label("Read the docs")
                    .on_press(|| {}),
            )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let mut links: Vec<(Option<String>, Option<String>)> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessKitRole::Link)
        .map(|(_, node)| {
            (
                node.label().map(str::to_owned),
                node.value().map(str::to_owned),
            )
        })
        .collect();
    links.sort();
    assert_eq!(
        links,
        vec![
            (Some("Read the docs".to_owned()), None),
            (Some("smudge.rs".to_owned()), None),
        ],
        "each link is named once, and no text stands for its address"
    );
}

#[test]
fn a_split_divider_reports_where_it_sits() {
    let ratio = RwSignal::new(0.5f32);
    let mut app = app_with(|| {
        use smudge_widgets::SplitExt;
        Element::new(Panel).role(Role::Group).column().child(
            smudge_widgets::split(
                smudge_core::style::Direction::Row,
                Element::new(Panel),
                Element::new(Panel),
            )
            .ratio(ratio.clone())
            .height(px(50.0)),
        )
    });
    for _ in 0..3 {
        app.frame();
    }
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&update, AccessKitRole::Splitter).numeric_value(),
        Some(50.0)
    );
    ratio.set(0.3);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::Splitter).numeric_value(),
        Some(30.0),
        "the divider's value follows it, whole"
    );
}

/// The live status nodes an update carries, by message, with their ids and
/// politeness, in the order the update carries them.
fn announcements(update: &accesskit::TreeUpdate) -> Vec<(NodeId, String, accesskit::Live)> {
    update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessKitRole::Status)
        .map(|(id, node)| {
            (
                *id,
                node.label().unwrap_or_default().to_owned(),
                node.live().unwrap_or(accesskit::Live::Off),
            )
        })
        .collect()
}

/// The children of the window root an update carries, when it carries it.
fn window_children(update: &accesskit::TreeUpdate) -> Option<Vec<NodeId>> {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessKitRole::Window)
        .map(|(_, node)| node.children().to_vec())
}

#[test]
fn announcements_of_one_frame_are_spoken_in_order_and_stay_until_the_next() {
    let announcer = Announcer::new();
    let shown = RwSignal::new(true);
    let attached = announcer.clone();
    let read = shown.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .announcer(&attached)
            .child(Element::new(Panel).role(Role::Group))
            .child(
                Element::new(Panel)
                    .role(Role::Group)
                    .hidden(move || !read.get()),
            )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    announcer.announce("Block one.", Politeness::Polite);
    announcer.announce("Disk full.", Politeness::Assertive);
    announcer.announce("Block two.", Politeness::Polite);
    let update = update_after_frame(&mut app, &mut projection, false);
    let mut spoken = announcements(&update);
    spoken.sort_by_key(|(_, message, _)| message.clone());
    let messages: Vec<(&str, accesskit::Live)> = spoken
        .iter()
        .map(|(_, message, live)| (message.as_str(), *live))
        .collect();
    assert_eq!(
        messages,
        vec![
            ("Block one.\nBlock two.", accesskit::Live::Polite),
            ("Disk full.", accesskit::Live::Assertive),
        ],
        "one node per politeness, its messages in the order they came"
    );
    let ids: Vec<NodeId> = spoken.iter().map(|(id, _, _)| *id).collect();
    let children = window_children(&update).expect("the window root holds the announcements");
    assert!(ids.iter().all(|id| children.contains(id)));

    shown.set(false);
    let update = update_after_frame(&mut app, &mut projection, false);
    let children = window_children(&update).expect("the roots changed");
    assert!(
        ids.iter().all(|id| children.contains(id)),
        "the announcements stay while nothing new is announced"
    );

    announcer.announce("Later.", Politeness::Polite);
    let update = update_after_frame(&mut app, &mut projection, false);
    let children = window_children(&update).expect("the new announcement arrives");
    assert!(
        ids.iter().all(|id| !children.contains(id)),
        "the next announcements replace them"
    );
    assert_eq!(announcements(&update).len(), 1);
}

#[test]
fn live_labels_keep_posting_order_across_siblings_within_each_urgency() {
    let a = Announcer::new();
    let b = Announcer::new();
    let mut app = app_with(|| {
        Element::new(Panel)
            .child(Element::new(Panel).announcer(&a))
            .child(Element::new(Panel).announcer(&b))
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    a.announce("1", Politeness::Polite);
    b.announce("2", Politeness::Polite);
    a.announce("3", Politeness::Polite);
    b.announce("4", Politeness::Assertive);
    a.announce("5", Politeness::Assertive);
    b.announce("6", Politeness::Assertive);
    let update = update_after_frame(&mut app, &mut projection, true);
    let labels = announcements(&update);
    assert_eq!(labels.len(), 2);
    assert_eq!(
        labels
            .iter()
            .find(|(_, _, live)| *live == accesskit::Live::Polite)
            .map(|(_, label, _)| label.as_str()),
        Some("1\n2\n3")
    );
    assert_eq!(
        labels
            .iter()
            .find(|(_, _, live)| *live == accesskit::Live::Assertive)
            .map(|(_, label, _)| label.as_str()),
        Some("4\n5\n6")
    );
    let quiet = update_after_frame(&mut app, &mut projection, false);
    assert!(announcements(&quiet).is_empty());
}

#[test]
fn the_same_message_announced_again_is_spoken_again() {
    let announcer = Announcer::new();
    let attached = announcer.clone();
    let mut app = app_with(move || Element::new(Panel).role(Role::Group).announcer(&attached));
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    announcer.announce("Saved", Politeness::Polite);
    let first = announcements(&update_after_frame(&mut app, &mut projection, false));
    announcer.announce("Saved", Politeness::Polite);
    let second = announcements(&update_after_frame(&mut app, &mut projection, false));
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].1, "Saved");
    assert_ne!(
        first[0].0, second[0].0,
        "a node that arrives anew, which a reader speaks again"
    );
}

#[test]
fn an_announcer_on_a_hidden_node_speaks_nothing() {
    let announcer = Announcer::new();
    let hidden = RwSignal::new(false);
    let attached = announcer.clone();
    let read = hidden.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .hidden(move || read.get())
                .announcer(&attached),
        )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    hidden.set(true);
    update_after_frame(&mut app, &mut projection, false);
    announcer.announce("Hidden", Politeness::Polite);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert!(announcements(&update).is_empty());

    hidden.set(false);
    update_after_frame(&mut app, &mut projection, false);
    announcer.announce("Shown", Politeness::Polite);
    let update = update_after_frame(&mut app, &mut projection, false);
    let spoken: Vec<String> = announcements(&update)
        .into_iter()
        .map(|(_, message, _)| message)
        .collect();
    assert_eq!(spoken, vec!["Shown".to_owned()]);
}

#[test]
fn a_full_update_speaks_what_its_frame_announced() {
    let announcer = Announcer::new();
    let attached = announcer.clone();
    let mut app = app_with(move || Element::new(Panel).role(Role::Group).announcer(&attached));
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);
    announcer.announce("Old", Politeness::Polite);
    let old = announcements(&update_after_frame(&mut app, &mut projection, false));

    announcer.announce("Saved", Politeness::Polite);
    let update = update_after_frame(&mut app, &mut projection, true);
    let spoken = announcements(&update);
    assert_eq!(spoken.len(), 1);
    assert_eq!(spoken[0].1, "Saved");
    let children = window_children(&update).expect("a full update carries the window root");
    assert!(children.contains(&spoken[0].0));
    assert!(
        !children.contains(&old[0].0),
        "a full update starts without the old announcements"
    );

    let update = update_after_frame(&mut app, &mut projection, true);
    let children = window_children(&update).expect("a full update carries the window root");
    assert!(
        !children.contains(&spoken[0].0),
        "a full update with nothing announced names no node it did not send"
    );
}

/// A widget that reports the text runs its cell holds, as a label would.
struct Runs(std::rc::Rc<std::cell::RefCell<Vec<TextRun>>>);

impl Widget for Runs {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            text_runs: self.0.borrow().clone(),
            ..Semantics::new(Role::Label)
        })
    }
}

/// A run of one character per byte of `text`, each 8 wide, at `y` in the
/// content box, with a word at every character after a space.
fn run(text: &str, y: f32) -> TextRun {
    let count = text.len();
    let word_starts = (0..count)
        .filter(|at| *at == 0 || text.as_bytes()[at - 1] == b' ')
        .map(|at| at as u8)
        .collect();
    TextRun {
        text: text.to_owned(),
        character_lengths: vec![1; count],
        word_starts,
        character_positions: (0..count).map(|at| at as f32 * 8.0).collect(),
        character_widths: vec![8.0; count],
        bounds: smudge_core::geometry::Rect::new(0.0, y, count as f32 * 8.0, y + 10.0),
        start: 0,
        right_to_left: false,
        continues_line: false,
    }
}

/// An app holding a label of `runs`, padded by 5, which a change of `name`
/// projects again.
fn app_with_runs(
    runs: std::rc::Rc<std::cell::RefCell<Vec<TextRun>>>,
    name: RwSignal<String>,
) -> App {
    app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Runs(runs))
                .padding(px(5.0))
                .width(px(100.0))
                .height(px(40.0))
                .accessible_label(move || name.get()),
        )
    })
}

/// The ids of the text runs the label of an update holds, in order.
fn run_ids(update: &accesskit::TreeUpdate) -> Vec<NodeId> {
    let label = node_with_role(update, AccessKitRole::Label);
    let runs: Vec<NodeId> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessKitRole::TextRun)
        .map(|(id, _)| *id)
        .collect();
    label
        .children()
        .iter()
        .copied()
        .filter(|child| runs.contains(child))
        .collect()
}

#[test]
fn text_runs_reach_a_reader_as_text_it_can_read_and_measure() {
    let runs = std::rc::Rc::new(std::cell::RefCell::new(vec![
        run("ab\n", 0.0),
        run("cd", 10.0),
    ]));
    let mut app = app_with_runs(runs, RwSignal::new(String::from("Text")));
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);

    let ids = run_ids(&update);
    assert_eq!(ids.len(), 2, "the label holds its runs, in order");
    let first = update
        .nodes
        .iter()
        .find(|(id, _)| *id == ids[0])
        .map(|(_, node)| node)
        .expect("the update carries the first run");
    let bounds = first.bounds().expect("a run has bounds");
    assert_eq!(
        (bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        (10.0, 10.0, 58.0, 30.0),
        "the run sits in the padded content box, at the app scale"
    );
    assert_eq!(first.character_positions(), Some(&[0.0, 16.0, 32.0][..]));
    assert_eq!(first.character_widths(), Some(&[16.0, 16.0, 16.0][..]));

    let tree = Tree::new(update, true);
    let group = tree
        .state()
        .root()
        .children()
        .next()
        .expect("the window holds the group");
    let label = group.children().next().expect("the group holds the label");
    assert!(label.supports_text_ranges());
    let range = label.document_range();
    assert_eq!(range.text(), "ab\ncd");
    assert!(
        !range.bounding_boxes().is_empty(),
        "a reader can measure the text"
    );
}

#[test]
fn a_run_keeps_its_id_while_its_node_lives() {
    let runs = std::rc::Rc::new(std::cell::RefCell::new(vec![
        run("ab\n", 0.0),
        run("cd", 10.0),
    ]));
    let name = RwSignal::new(String::from("Text"));
    let mut app = app_with_runs(runs.clone(), name.clone());
    let mut projection = Projection::new("Smudge");
    let before = run_ids(&update_after_frame(&mut app, &mut projection, true));

    *runs.borrow_mut() = vec![run("xy\n", 0.0), run("zw", 10.0), run("v", 20.0)];
    name.set(String::from("Text again"));
    let after = run_ids(&update_after_frame(&mut app, &mut projection, false));
    assert_eq!(after.len(), 3);
    assert_eq!(
        &after[..2],
        &before[..],
        "the runs that stay keep their ids"
    );

    *runs.borrow_mut() = vec![run("only", 0.0)];
    name.set(String::from("Text once more"));
    let fewer = run_ids(&update_after_frame(&mut app, &mut projection, false));
    assert_eq!(fewer, vec![before[0]]);
}

#[test]
fn the_stretches_of_one_line_read_as_one_line() {
    let mut second = run("cde", 0.0);
    second.start = 3;
    second.continues_line = true;
    second.bounds = smudge_core::geometry::Rect::new(24.0, 0.0, 48.0, 10.0);
    let runs = std::rc::Rc::new(std::cell::RefCell::new(vec![run("ab ", 0.0), second]));
    let mut app = app_with_runs(runs, RwSignal::new(String::from("Text")));
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let tree = Tree::new(update, true);
    let label = tree
        .state()
        .root()
        .children()
        .next()
        .and_then(|group| group.children().next())
        .expect("the group holds the label");
    let start = label.document_range().start();
    let mut line = start.to_degenerate_range();
    line.set_end(start.forward_to_line_end());
    assert_eq!(line.text(), "ab cde");

    let end = label.document_range().end();
    let mut back = end.to_degenerate_range();
    back.set_start(end.backward_to_line_start());
    assert_eq!(
        back.text(),
        "ab cde",
        "the line reads back to its start too"
    );
}

#[test]
fn a_range_of_right_to_left_text_is_boxed_where_it_paints() {
    let mut rtl = run("abc", 0.0);
    rtl.right_to_left = true;
    rtl.bounds = smudge_core::geometry::Rect::new(10.0, 0.0, 34.0, 10.0);
    let runs = std::rc::Rc::new(std::cell::RefCell::new(vec![rtl]));
    let mut app = app_with_runs(runs, RwSignal::new(String::from("Text")));
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let tree = Tree::new(update, true);
    let label = tree
        .state()
        .root()
        .children()
        .next()
        .and_then(|group| group.children().next())
        .expect("the group holds the label");
    let start = label.document_range().start();
    let mut first_two = start.to_degenerate_range();
    first_two.set_end(start.forward_to_character_end().forward_to_character_end());
    let boxes = first_two.bounding_boxes();
    assert_eq!(boxes.len(), 1);
    let (x0, x1) = (boxes[0].x0, boxes[0].x1);
    assert_eq!(
        (x0, x1),
        (46.0, 78.0),
        "the first two letters fill the right two thirds of the run, at the app scale"
    );
}

#[test]
fn a_scroll_sends_the_new_bounds_of_what_it_moves() {
    use smudge_widgets::ScrollExt;
    let offset = RwSignal::new(0.0f32);
    let scrolled = offset.clone();
    let mut app = app_with(move || {
        let rows = (0..10).fold(Element::new(Panel).column(), |rows, _| {
            rows.child(
                Element::new(Panel)
                    .role(Role::Button)
                    .height(px(20.0))
                    .shrink(0.0),
            )
        });
        Element::new(Panel).role(Role::Group).child(
            smudge_widgets::scroll(rows)
                .height(px(60.0))
                .offset(scrolled),
        )
    });
    for _ in 0..3 {
        app.frame();
    }
    let mut projection = Projection::new("Smudge");
    let before = update_after_frame(&mut app, &mut projection, true);
    let tops = |update: &accesskit::TreeUpdate| -> BTreeMap<NodeId, f64> {
        update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == AccessKitRole::Button)
            .filter_map(|(id, node)| node.bounds().map(|bounds| (*id, bounds.y0)))
            .collect()
    };
    let before = tops(&before);

    offset.set(30.0);
    let update = update_after_frame(&mut app, &mut projection, false);
    let after = tops(&update);
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>(),
        "the scroll sends every row it moved"
    );
    for (id, top) in &after {
        assert_eq!(
            before.get(id).map(|before| before - top),
            Some(60.0),
            "each row moves up by the scroll, at the app scale"
        );
    }
}

/// The place at `byte`, at the start of the line when a line wraps there.
fn at(byte: usize) -> TextOffset {
    TextOffset {
        byte,
        affinity: TextAffinity::Downstream,
    }
}

/// A text field that reports the runs and selection it was built with.
struct Selected(Vec<TextRun>, TextSelection);

impl Widget for Selected {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            text_runs: self.0.clone(),
            text_selection: Some(self.1),
            ..Semantics::new(Role::TextInput)
        })
    }
}

fn selected_update(
    runs: Vec<TextRun>,
    anchor: TextOffset,
    focus: TextOffset,
) -> accesskit::TreeUpdate {
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(Selected(runs, TextSelection { anchor, focus })).height(px(40.0)))
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true)
}

/// The selection the projection sends for a field of `runs` with the
/// selection from `anchor` to `focus`, as (run, character) pairs, with the
/// text a reader reads from it.
fn selection_of(
    runs: Vec<TextRun>,
    anchor: TextOffset,
    focus: TextOffset,
) -> ((usize, usize), (usize, usize), String) {
    let update = selected_update(runs, anchor, focus);
    let field = node_with_role(&update, AccessKitRole::TextInput);
    let selection = *field
        .text_selection()
        .expect("the field reports its selection");
    let order: Vec<NodeId> = field.children().to_vec();
    let place = |position: accesskit::TextPosition| {
        (
            order
                .iter()
                .position(|id| *id == position.node)
                .expect("the position names a run of the field"),
            position.character_index,
        )
    };
    let (anchor, focus) = (place(selection.anchor), place(selection.focus));
    let tree = Tree::new(update, true);
    let field = tree
        .state()
        .root()
        .children()
        .next()
        .and_then(|group| group.children().next())
        .expect("the group holds the field");
    let text = field
        .text_selection()
        .map(|range| range.text())
        .unwrap_or_default();
    (anchor, focus, text)
}

/// The runs of the two lines "ab" and "cd", the first ending in its line
/// feed.
fn two_lines() -> Vec<TextRun> {
    let mut second = run("cd", 10.0);
    second.start = 3;
    vec![run("ab\n", 0.0), second]
}

#[test]
fn a_selection_reaches_a_reader_across_lines() {
    let (anchor, focus, text) = selection_of(two_lines(), at(1), at(4));
    assert_eq!((anchor, focus), ((0, 1), (1, 1)));
    assert_eq!(text, "b\nc");
}

#[test]
fn an_overflowing_run_is_omitted_and_upstream_selection_still_maps() {
    let mut bad = run("x", 0.0);
    bad.start = usize::MAX;
    let mut first = run("ab", 0.0);
    first.continues_line = true;
    let mut second = run("cd", 0.0);
    second.start = 2;
    second.continues_line = true;
    let update = selected_update(
        vec![bad, first, second],
        TextOffset {
            byte: 0,
            affinity: TextAffinity::Upstream,
        },
        at(3),
    );
    let runs: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessKitRole::TextRun)
        .collect();
    let [(first_id, first), (second_id, second)] = runs.as_slice() else {
        panic!("expected exactly two text runs");
    };
    assert_eq!(first.value(), Some("ab"));
    assert_eq!(second.value(), Some("cd"));
    assert_eq!(first.previous_on_line(), None);
    assert_eq!(first.next_on_line(), Some(*second_id));
    assert_eq!(second.previous_on_line(), Some(*first_id));
    assert_eq!(second.next_on_line(), None);

    let field = node_with_role(&update, AccessKitRole::TextInput);
    assert_eq!(field.children(), &[*first_id, *second_id]);
    assert_eq!(
        field.text_selection(),
        Some(&accesskit::TextSelection {
            anchor: accesskit::TextPosition {
                node: *first_id,
                character_index: 0,
            },
            focus: accesskit::TextPosition {
                node: *second_id,
                character_index: 1,
            },
        })
    );
}

#[test]
fn a_run_with_overflowing_character_lengths_is_omitted() {
    let mut bad = run("x", 0.0);
    bad.start = usize::MAX - 1;
    bad.character_lengths[0] = 2;
    let (anchor, focus, text) = selection_of(vec![bad, run("ab", 0.0)], at(0), at(1));
    assert_eq!((anchor, focus), ((0, 0), (0, 1)));
    assert_eq!(text, "a");
}

#[test]
fn a_caret_at_the_end_of_a_line_sits_on_its_line_feed() {
    let (_, focus, _) = selection_of(two_lines(), at(2), at(2));
    assert_eq!(focus, (0, 2));
}

#[test]
fn a_caret_on_an_empty_last_line_sits_in_its_run() {
    let mut empty = run("", 10.0);
    empty.start = 3;
    let (_, focus, _) = selection_of(vec![run("ab\n", 0.0), empty], at(3), at(3));
    assert_eq!(focus, (1, 0));
}

#[test]
fn a_caret_after_the_last_character_sits_past_it() {
    let (_, focus, _) = selection_of(vec![run("ab", 0.0)], at(2), at(2));
    assert_eq!(focus, (0, 2));
}

/// A text field whose selection the cell holds.
struct Moving(std::rc::Rc<std::cell::Cell<TextSelection>>);

impl Widget for Moving {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            text_runs: two_lines(),
            text_selection: Some(self.0.get()),
            ..Semantics::new(Role::TextInput)
        })
    }
}

#[test]
fn a_move_of_the_caret_alone_is_sent_again() {
    let caret = std::rc::Rc::new(std::cell::Cell::new(TextSelection {
        anchor: at(0),
        focus: at(0),
    }));
    let tint = RwSignal::new(Color::WHITE);
    let (shown, painted) = (caret.clone(), tint.clone());
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Moving(shown))
                .height(px(40.0))
                .background(move || ColorValue::from(painted.get())),
        )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    caret.set(TextSelection {
        anchor: at(4),
        focus: at(4),
    });
    tint.set(Color::BLACK);
    let update = update_after_frame(&mut app, &mut projection, false);
    let field = node_with_role(&update, AccessKitRole::TextInput);
    let focus = field
        .text_selection()
        .expect("the field reports its caret")
        .focus;
    assert_eq!(focus.character_index, 1);
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.role() != AccessKitRole::TextRun),
        "the runs did not change, so they are not sent again"
    );
}

#[test]
fn a_caret_at_the_end_of_a_wrapped_line_stays_on_that_line() {
    let mut second = run("cd", 10.0);
    second.start = 2;
    let wrapped = vec![run("ab", 0.0), second];
    let end = TextOffset {
        byte: 2,
        affinity: TextAffinity::Upstream,
    };
    let (_, focus, _) = selection_of(wrapped.clone(), end, end);
    assert_eq!(focus, (0, 2), "past the last character of the first line");
    let (_, focus, _) = selection_of(wrapped, at(2), at(2));
    assert_eq!(focus, (1, 0), "the same byte at the start of the next line");
}

#[test]
fn a_bidi_boundary_projects_the_run_named_by_affinity() {
    let mut latin = run("ABC", 0.0);
    latin.bounds.x0 = 16.0;
    latin.bounds.x1 = 40.0;
    let mut rtl = run(": ", 0.0);
    rtl.start = 3;
    rtl.right_to_left = true;
    rtl.continues_line = true;
    let bidi = vec![latin, rtl];
    let upstream = TextOffset {
        byte: 3,
        affinity: TextAffinity::Upstream,
    };
    let (anchor, focus, text) = selection_of(bidi, upstream, at(3));
    assert_eq!(anchor, (0, 3), "the end of the Latin run at the right edge");
    assert_eq!(focus, (1, 0), "the start of the RTL run farther left");
    assert!(
        text.is_empty(),
        "the two visual positions name one logical boundary"
    );
}

#[test]
fn an_rtl_paragraph_separator_does_not_move_the_upstream_caret() {
    let mut separator = run("\n", 0.0);
    separator.start = 3;
    separator.bounds.x1 = separator.bounds.x0;
    separator.character_widths[0] = 0.0;
    separator.right_to_left = true;
    separator.continues_line = true;
    let mut next = run("XYZ", 10.0);
    next.start = 4;
    let (anchor, focus, text) = selection_of(
        vec![run("ABC", 0.0), separator, next],
        TextOffset {
            byte: 3,
            affinity: TextAffinity::Upstream,
        },
        at(4),
    );
    assert_eq!(anchor, (0, 3), "upstream stays at the end of the Latin run");
    assert_eq!(focus, (2, 0));
    assert_eq!(text, "\n");
}

#[test]
fn upstream_affinity_after_a_hard_break_stays_on_the_next_line() {
    let upstream = TextOffset {
        byte: 3,
        affinity: TextAffinity::Upstream,
    };
    let (_, focus, _) = selection_of(two_lines(), upstream, upstream);
    assert_eq!(focus, (1, 0));
}

/// A focusable field that counts how often its description is built.
struct Counted(std::rc::Rc<std::cell::Cell<usize>>);

impl Widget for Counted {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        self.0.set(self.0.get() + 1);
        Some(Semantics::new(Role::TextInput))
    }

    fn role(&self) -> Option<Role> {
        Some(Role::TextInput)
    }
}

#[test]
fn an_update_builds_the_focused_fields_description_once() {
    let built = std::rc::Rc::new(std::cell::Cell::new(0));
    let tint = RwSignal::new(Color::WHITE);
    let (counted, painted) = (built.clone(), tint.clone());
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Counted(counted))
                .height(px(20.0))
                .focusable()
                .background(move || ColorValue::from(painted.get())),
        )
    });
    let mut projection = Projection::new("Smudge");
    let full = update_after_frame(&mut app, &mut projection, true);
    let field = id_with_role(&full, AccessKitRole::TextInput);
    assert!(app.request_focus(smudge_core::tree::WidgetId::from_u64(field.0)));
    update_after_frame(&mut app, &mut projection, false);

    built.set(0);
    tint.set(Color::BLACK);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(update.focus, field);
    assert_eq!(
        built.get(),
        1,
        "the focus asks whether the field projects without building it"
    );
}

/// A paragraph "see guide." whose word "guide" is a link that counts its
/// presses.
struct Linked(std::rc::Rc<std::cell::Cell<usize>>);

impl Widget for Linked {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        let mut link = run("guide", 0.0);
        link.start = 4;
        link.continues_line = true;
        let mut after = run(".", 0.0);
        after.start = 9;
        after.continues_line = true;
        Some(Semantics {
            text_runs: vec![run("see ", 0.0), link, after],
            links: vec![std::ops::Range { start: 4, end: 9 }],
            ..Semantics::new(Role::Label)
        })
    }

    fn link_action(&self, index: usize) -> Option<std::rc::Rc<dyn Fn()>> {
        let presses = self.0.clone();
        (index == 0).then(|| std::rc::Rc::new(move || presses.set(presses.get() + 1)) as _)
    }
}

#[test]
fn a_link_inside_text_is_a_node_a_reader_reaches_and_presses() {
    let presses = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = presses.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(Linked(counted)).height(px(20.0)))
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);

    let label = node_with_role(&update, AccessKitRole::Label);
    let link_id = id_with_role(&update, AccessKitRole::Link);
    let link = node_with_role(&update, AccessKitRole::Link);
    assert_eq!(
        label.children().len(),
        3,
        "a run, the link and a run, in order"
    );
    assert_eq!(label.children()[1], link_id);
    assert_eq!(link.label(), Some("guide"));
    assert!(link.supports_action(Action::Click));
    assert_eq!(link.children().len(), 1, "the link holds its own run");

    let (owner, index) = projection
        .link_target(link_id)
        .expect("the link node names its link");
    assert!(app.press_link(owner, index));
    assert_eq!(presses.get(), 1);
    assert!(!app.press_link(owner, 1), "there is no second link");

    let tree = Tree::new(update, true);
    let paragraph = tree
        .state()
        .root()
        .children()
        .next()
        .and_then(|group| group.children().next())
        .expect("the group holds the paragraph");
    assert_eq!(
        paragraph.document_range().text(),
        "see guide.",
        "a reader reads the link's text in its place"
    );
}

#[test]
fn a_link_of_a_disabled_node_runs_nothing() {
    let presses = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = presses.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Linked(counted))
                .height(px(20.0))
                .disabled(true),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert!(
        node_with_role(&update, AccessKitRole::Link).is_disabled(),
        "a reader hears the link is disabled too"
    );
    let link = id_with_role(&update, AccessKitRole::Link);
    let (owner, index) = projection
        .link_target(link)
        .expect("the link node names its link");
    assert!(!app.press_link(owner, index));
    assert_eq!(presses.get(), 0);
}

#[test]
fn a_new_title_names_the_window_from_the_next_full_update() {
    let mut app = app_with(|| Element::new(Panel).role(Role::Group));
    let mut projection = Projection::new("map.map");
    update_after_frame(&mut app, &mut projection, true);

    projection.set_title("*map.map");
    let update = update_after_frame(&mut app, &mut projection, true);

    assert_eq!(
        node_with_role(&update, AccessKitRole::Window).label(),
        Some("*map.map")
    );
}

#[test]
fn menus_report_their_roles_and_a_check_item_its_state() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Menu)
            .child(
                Element::new(Panel)
                    .role(Role::MenuItem)
                    .accessible_label("Open")
                    .on_press(|| {}),
            )
            .child(
                Element::new(Panel)
                    .role(Role::MenuItemCheckBox)
                    .accessible_label("Grid")
                    .accessible_checked(smudge_core::semantics::Checked::True)
                    .on_press(|| {}),
            )
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    node_with_role(&update, AccessKitRole::Menu);
    assert_eq!(
        node_with_role(&update, AccessKitRole::MenuItem).label(),
        Some("Open")
    );
    let check = node_with_role(&update, AccessKitRole::MenuItemCheckBox);
    assert_eq!(check.toggled(), Some(accesskit::Toggled::True));
    assert!(
        !check.is_read_only(),
        "a pressable check item can be changed"
    );
}

#[test]
fn a_combo_box_reports_its_value_and_its_options_which_one_is_picked() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::ComboBox)
                    .accessible_label("Fruit")
                    .accessible_value("Banana")
                    .accessible_description("The fruit to plant"),
            )
            .child(
                Element::new(Panel).role(Role::ListBox).child(
                    Element::new(Panel)
                        .role(Role::ListBoxOption)
                        .accessible_label("Banana")
                        .accessible_selected(true),
                ),
            )
    });
    let mut projection = Projection::new("Smudge");

    let update = update_after_frame(&mut app, &mut projection, true);

    let field = node_with_role(&update, AccessKitRole::ComboBox);
    assert_eq!(field.value(), Some("Banana"));
    assert_eq!(field.description(), Some("The fruit to plant"));
    node_with_role(&update, AccessKitRole::ListBox);
    assert_eq!(
        node_with_role(&update, AccessKitRole::ListBoxOption).is_selected(),
        Some(true)
    );
}

#[test]
fn an_overlay_that_opens_and_closes_joins_and_leaves_the_window() {
    let open = RwSignal::new(false);
    let shown = open.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .accessible_label("Edit")
                .on_press(|| {})
                .overlay(
                    shown.clone(),
                    smudge_core::element::Placement::Below,
                    || {
                        Element::new(Panel).role(Role::Menu).child(
                            Element::new(Panel)
                                .role(Role::MenuItem)
                                .accessible_label("Cut"),
                        )
                    },
                ),
        )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    open.set(true);
    let opened = update_after_frame(&mut app, &mut projection, false);
    let menu = id_with_role(&opened, AccessKitRole::Menu);
    let window = opened
        .nodes
        .iter()
        .find(|(id, _)| *id == WINDOW_ROOT)
        .map(|(_, node)| node)
        .expect("the window's children changed, so the update carries it");
    assert!(
        window.children().contains(&menu),
        "the menu hangs off the window"
    );

    open.set(false);
    let closed = update_after_frame(&mut app, &mut projection, false);
    let window = closed
        .nodes
        .iter()
        .find(|(id, _)| *id == WINDOW_ROOT)
        .map(|(_, node)| node)
        .expect("the window's children changed again");
    assert!(
        !window.children().contains(&menu),
        "and leaves it when it closes"
    );
}

#[test]
fn a_slider_offers_increment_and_decrement_while_it_can_take_the_focus() {
    let off = RwSignal::new(false);
    let disabled = off.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Slider)
                .accessible_label("Volume")
                .focusable()
                .disabled(move || disabled.get()),
        )
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    let slider = node_with_role(&update, AccessKitRole::Slider);
    assert!(slider.supports_action(Action::Increment));
    assert!(slider.supports_action(Action::Decrement));

    off.set(true);
    let update = update_after_frame(&mut app, &mut projection, true);
    let slider = node_with_role(&update, AccessKitRole::Slider);
    assert!(!slider.supports_action(Action::Increment));
}

fn assert_matches_fresh_projection(app: &mut App, retained: &Tree) {
    let fresh = Tree::new(
        Projection::new("Smudge").update(app, 400.0, 200.0, 2.0, true),
        true,
    );
    assert_eq!(reachable(retained), reachable(&fresh));
}

struct ConditionalLabel(bool);

impl Widget for ConditionalLabel {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        self.0.then(|| Semantics::new(Role::Label))
    }
}

fn conditional_label(flag: impl Fn() -> bool + 'static) -> Element<ConditionalLabel> {
    Element::new(ConditionalLabel(false)).bind((), flag, |label, enabled| {
        label.0 = enabled;
        smudge_core::tree::Dirty::Paint
    })
}

fn bound_label(flag: RwSignal<bool>) -> Element<ConditionalLabel> {
    let paint = flag.clone();
    conditional_label(move || flag.get()).child(
        Element::new(Panel)
            .role(Role::Button)
            .focusable()
            .background(move || {
                ColorValue::from(if paint.get() {
                    Color::BLACK
                } else {
                    Color::WHITE
                })
            }),
    )
}

#[test]
fn a_bound_role_reparents_the_focused_descendant_in_each_direction() {
    for top_level in [false, true] {
        let flag = RwSignal::new(false);
        let label = bound_label(flag.clone());
        let mut app = app_with(|| {
            if top_level {
                label.into_any()
            } else {
                Element::new(Panel)
                    .role(Role::Group)
                    .child(Element::new(Panel).child(label))
                    .into_any()
            }
        });
        let mut projection = Projection::new("Smudge");
        let initial = update_after_frame(&mut app, &mut projection, true);
        let button = id_with_role(&initial, AccessKitRole::Button);
        let parent = if top_level {
            WINDOW_ROOT
        } else {
            id_with_role(&initial, AccessKitRole::Group)
        };
        let mut retained = Tree::new(initial, true);
        assert!(app.request_focus(smudge_core::tree::WidgetId::from_u64(button.0)));
        let focus = update_after_frame(&mut app, &mut projection, false);
        retained.update_and_process_changes(focus, &mut Ignore);

        for enabled in [true, false, true] {
            flag.set(enabled);
            app.frame();
            assert!(!app.stats().layout_ran);
            assert!(app.has_a11y_changes());
            let delta = projection.update(&mut app, 400.0, 200.0, 2.0, false);
            assert!(delta.tree.is_none());
            assert_eq!(delta.focus, button);
            assert!(delta.nodes.iter().all(|(id, _)| *id != button));
            let owner = delta
                .nodes
                .iter()
                .find(|(id, _)| *id == parent)
                .expect("the projected parent receives its new child list");
            if enabled {
                let label = id_with_role(&delta, AccessKitRole::Label);
                assert_eq!(owner.1.children(), &[label]);
                assert_eq!(
                    node_with_role(&delta, AccessKitRole::Label).children(),
                    &[button]
                );
            } else {
                assert_eq!(owner.1.children(), &[button]);
            }
            retained.update_and_process_changes(delta, &mut Ignore);
            assert_matches_fresh_projection(&mut app, &retained);
        }
    }
}

#[test]
fn a_window_binding_reconciles_its_widget_at_the_root_and_under_a_group() {
    use smudge_core::{
        geometry::Point,
        input::{InputEvent, PointerButton},
        theme::ColorScheme,
        tree::Dirty,
        window,
    };

    for nested in [false, true] {
        let mut app = app_with(|| {
            let label = Element::new(ConditionalLabel(false))
                .bind(
                    (),
                    || {
                        window::color_scheme() == ColorScheme::Light
                            && window::focused()
                            && !window::reduced_motion()
                    },
                    |widget, visible| {
                        widget.0 = visible;
                        Dirty::Paint
                    },
                )
                .width(px(40.))
                .height(px(20.))
                .on_press(|| {})
                .pressed(|p| p.background(Color::WHITE));
            if nested {
                Element::new(Panel)
                    .role(Role::Group)
                    .child(Element::new(Panel).child(label))
                    .into_any()
            } else {
                label.into_any()
            }
        });
        let mut projection = Projection::new("Smudge");
        let first = update_after_frame(&mut app, &mut projection, true);
        let label = id_with_role(&first, AccessKitRole::Label);
        let parent = if nested {
            id_with_role(&first, AccessKitRole::Group)
        } else {
            WINDOW_ROOT
        };
        let mut retained = Tree::new(first, true);
        let mut check = |app: &mut App, present| {
            let update = update_after_frame(app, &mut projection, false);
            assert!(update.tree.is_none());
            retained.update_and_process_changes(update, &mut Ignore);
            let (nodes, _) = reachable(&retained);
            assert_eq!(nodes.contains_key(&label), present);
            assert_eq!(nodes[&parent].children().contains(&label), present);
        };
        for scheme in [ColorScheme::Dark, ColorScheme::Light] {
            app.set_color_scheme(Some(scheme));
            check(&mut app, scheme == ColorScheme::Light);
        }
        app.handle_event(InputEvent::pointer_down(
            Point { x: 5., y: 5. },
            PointerButton::Primary,
        ));
        check(&mut app, true);
        for focused in [false, true] {
            app.handle_event(InputEvent::WindowFocus(focused));
            check(&mut app, focused);
        }
        for reduced in [true, false] {
            app.set_reduced_motion(reduced);
            check(&mut app, !reduced);
        }
        assert_matches_fresh_projection(&mut app, &retained);
    }
}

#[test]
fn resizing_retains_root_children_until_a_mark_reconciles_the_new_role() {
    use smudge_core::window::{self, WindowState};
    use std::{cell::Cell, rc::Rc};

    struct WidthLabel(Rc<Cell<f32>>, Rc<Cell<usize>>);
    impl Widget for WidthLabel {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn role(&self) -> Option<Role> {
            self.1.set(self.1.get() + 1);
            (self.0.get() >= 300.).then_some(Role::Label)
        }
    }

    for nested in [false, true] {
        let width = Rc::new(Cell::new(200.));
        let queries = Rc::new(Cell::new(0));
        let mut app = app_with(|| {
            let label = Element::new(WidthLabel(width.clone(), queries.clone()))
                .accessible_label(|| format!("Width {}", window::size().width));
            if nested {
                Element::new(Panel)
                    .role(Role::Group)
                    .child(Element::new(Panel).child(label))
                    .into_any()
            } else {
                label.into_any()
            }
        });
        let mut projection = Projection::new("Smudge");
        let initial = update_after_frame(&mut app, &mut projection, true);
        let owner = if nested {
            id_with_role(&initial, AccessKitRole::Group)
        } else {
            WINDOW_ROOT
        };
        let mut retained = Tree::new(initial, true);
        for (w, inspect) in [(300., false), (200., false), (300., true), (200., true)] {
            width.set(w);
            app.set_window_state(WindowState::default().with_size(Size {
                width: w,
                height: 100.,
            }));
            let surface_width = f64::from(w) * 2.;
            if inspect {
                assert_eq!(
                    app.semantics_nodes()
                        .iter()
                        .any(|node| node.role == Role::Label),
                    w >= 300.
                );
            } else {
                let before = queries.get();
                let resize = projection.update(&mut app, surface_width, 200., 2., false);
                assert_eq!(queries.get(), before);
                assert_eq!(resize.nodes.len(), 1);
                assert_eq!(
                    node_with_role(&resize, AccessKitRole::Window)
                        .bounds()
                        .unwrap()
                        .x1,
                    surface_width
                );
                let previous_children = reachable(&retained).0[&WINDOW_ROOT].children().to_vec();
                assert_eq!(window_children(&resize), Some(previous_children));
                retained.update_and_process_changes(resize, &mut Ignore);
            }

            app.frame();
            let update = projection.update(&mut app, surface_width, 200., 2., false);
            retained.update_and_process_changes(update, &mut Ignore);
            let (nodes, _) = reachable(&retained);
            assert_eq!(nodes[&owner].children().len(), usize::from(w >= 300.));
            let full = Projection::new("Smudge").update(&mut app, surface_width, 200., 2., true);
            assert_eq!(reachable(&retained), reachable(&Tree::new(full, true)));
        }
    }
}

#[test]
fn revealing_a_root_that_gained_a_role_updates_the_settled_window() {
    let flag = RwSignal::new(false);
    let hidden = RwSignal::new(false);
    let visibility = hidden.clone();
    let mut app = app_with(|| bound_label(flag.clone()).hidden(move || visibility.get()));
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let mut retained = Tree::new(initial, true);
    hidden.set(true);
    app.frame();
    flag.set(true);
    app.frame();
    hidden.set(false);
    let delta = update_after_frame(&mut app, &mut projection, false);
    let label = id_with_role(&delta, AccessKitRole::Label);
    assert_eq!(
        node_with_role(&delta, AccessKitRole::Window).children(),
        &[label]
    );
    retained.update_and_process_changes(delta, &mut Ignore);
    assert_matches_fresh_projection(&mut app, &retained);
}

#[test]
fn repeated_bound_role_changes_preserve_the_consumer_tree() {
    fn check(initial_role: bool, toggles: usize, repaint_first: bool) {
        let flag = RwSignal::new(initial_role);
        let tint = RwSignal::new(Color::WHITE);
        let paint = tint.clone();
        let mut app = app_with(|| {
            Element::new(Panel).role(Role::Group).child(
                Element::new(Panel).child(
                    bound_label(flag.clone()).background(move || ColorValue::from(paint.get())),
                ),
            )
        });
        let mut projection = Projection::new("Smudge");
        let initial = update_after_frame(&mut app, &mut projection, true);
        let mut retained = Tree::new(initial, true);
        if repaint_first {
            tint.set(Color::BLACK);
            app.frame();
        }
        for index in 0..toggles {
            flag.set(initial_role ^ (index % 2 == 0));
            app.frame();
        }
        let delta = projection.update(&mut app, 400.0, 200.0, 2.0, false);
        retained.update_and_process_changes(delta, &mut Ignore);
        assert_matches_fresh_projection(&mut app, &retained);
    }

    for initial_role in [false, true] {
        check(initial_role, 1, false);
        check(initial_role, 101, false);
        check(initial_role, 1, true);
    }
}

#[test]
fn thousands_of_role_changes_above_a_still_child_stay_one_incremental_update() {
    for toggles in [4_097, 4_098] {
        let flag = RwSignal::new(false);
        let read = flag.clone();
        let mut app = app_with(|| {
            Element::new(Panel).role(Role::Group).child(
                conditional_label(move || read.get()).child(Element::new(Panel).role(Role::Button)),
            )
        });
        let mut projection = Projection::new("Smudge");
        let initial = update_after_frame(&mut app, &mut projection, true);
        let mut retained = Tree::new(initial, true);
        for index in 0..toggles {
            flag.set(index % 2 == 0);
            app.frame();
        }
        let delta = projection.update(&mut app, 400.0, 200.0, 2.0, false);
        assert!(delta.tree.is_none());
        retained.update_and_process_changes(delta, &mut Ignore);
        assert_matches_fresh_projection(&mut app, &retained);
    }
}

/// Mounts a group around two nested labels that start without a role, runs
/// `change` on the inner width and the two role flags, and checks the
/// incremental update against a fresh projection.
fn check_nested_roles(change: impl Fn(&mut App, &RwSignal<f32>, &RwSignal<bool>, &RwSignal<bool>)) {
    let (width, inner, outer) = (
        RwSignal::new(20.0),
        RwSignal::new(false),
        RwSignal::new(false),
    );
    let (inner_width, inner_role, outer_role) = (width.clone(), inner.clone(), outer.clone());
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            conditional_label(move || outer_role.get()).child(
                conditional_label(move || inner_role.get())
                    .width(move || px(inner_width.get()))
                    .child(Element::new(Panel).role(Role::Button)),
            ),
        )
    });
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let group = id_with_role(&initial, AccessKitRole::Group);
    let mut retained = Tree::new(initial, true);
    change(&mut app, &width, &inner, &outer);
    let delta = update_after_frame(&mut app, &mut projection, false);
    assert!(delta.tree.is_none());
    assert!(delta.nodes.iter().any(|(id, _)| *id == group));
    retained.update_and_process_changes(delta, &mut Ignore);
    assert_matches_fresh_projection(&mut app, &retained);
}

#[test]
fn a_parent_gaining_a_role_after_its_roleless_child_changed_joins_the_group() {
    check_nested_roles(|app, width, _, outer| {
        width.set(30.0);
        app.frame();
        outer.set(true);
    });
}

#[test]
fn nested_widgets_gaining_roles_child_first_form_one_chain() {
    check_nested_roles(|_, _, inner, outer| {
        inner.set(true);
        outer.set(true);
    });
}

#[test]
fn a_roleless_wrapper_is_asked_for_its_role_once_when_changes_are_taken() {
    struct Wrapper(std::rc::Rc<std::cell::Cell<usize>>);

    impl Widget for Wrapper {
        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

        fn role(&self) -> Option<Role> {
            self.0.set(self.0.get() + 1);
            None
        }
    }

    let queries = std::rc::Rc::new(std::cell::Cell::new(0));
    let flag = RwSignal::new(false);
    let read = flag.clone();
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Wrapper(queries.clone())).child(conditional_label(move || read.get())),
        )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);
    for toggles in [1, 101] {
        queries.set(0);
        for _ in 0..toggles {
            flag.update(|on| *on = !*on);
            app.frame();
        }
        assert_eq!(queries.get(), 0);
        assert!(!app.take_a11y_changes().changed.is_empty());
        assert_eq!(queries.get(), 1);
    }
}

#[test]
fn a_bound_role_restored_before_projection_keeps_the_window_child_list() {
    let flag = RwSignal::new(false);
    let mut app = app_with(|| bound_label(flag.clone()));
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let mut retained = Tree::new(initial, true);
    flag.set(true);
    app.frame();
    flag.set(false);
    let delta = update_after_frame(&mut app, &mut projection, false);
    assert!(delta.nodes.is_empty());
    retained.update_and_process_changes(delta, &mut Ignore);
    assert_matches_fresh_projection(&mut app, &retained);
}

#[test]
fn an_element_role_keeps_the_same_parent_through_a_bound_role_change() {
    let flag = RwSignal::new(false);
    let mut app =
        app_with(|| Element::new(Panel).child(bound_label(flag.clone()).role(Role::Group)));
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&initial, AccessKitRole::Group).children(),
        &[id_with_role(&initial, AccessKitRole::Button)]
    );
    let mut retained = Tree::new(initial, true);
    for enabled in [true, false] {
        flag.set(enabled);
        let delta = update_after_frame(&mut app, &mut projection, false);
        assert!(delta.tree.is_none());
        assert!(delta.nodes.is_empty());
        retained.update_and_process_changes(delta, &mut Ignore);
        assert_matches_fresh_projection(&mut app, &retained);
    }
}

#[test]
fn hiding_the_main_root_updates_the_retained_window_without_a_resize() {
    let hidden = RwSignal::new(false);
    let read = hidden.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .hidden(move || read.get())
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("Continue")
                    .focusable()
                    .on_press(|| {}),
            )
    });
    app.frame();
    let button = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Button)
        .expect("main button")
        .id;
    assert!(app.request_focus(button));
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(initial.focus, NodeId(button.as_u64()));
    let mut retained = Tree::new(initial, true);
    let idle = update_after_frame(&mut app, &mut projection, false);
    assert!(idle.nodes.is_empty());
    assert!(idle.tree.is_none());

    hidden.set(true);
    app.frame();
    assert!(app.has_a11y_changes(), "the backend will read the update");
    let hidden_update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    retained.update_and_process_changes(hidden_update, &mut Ignore);
    let (nodes, focus) = reachable(&retained);
    assert_eq!(
        nodes.keys().copied().collect::<Vec<_>>(),
        [WINDOW_ROOT],
        "the previous subtree must disappear from the retained window"
    );
    assert_eq!(focus, WINDOW_ROOT);
    assert_matches_fresh_projection(&mut app, &retained);
    assert!(app.semantics_node(button).is_none());
    assert!(!app.is_projected(button));

    hidden.set(false);
    app.frame();
    assert!(app.request_focus(button));
    let shown = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    assert_eq!(shown.focus, NodeId(button.as_u64()));
    retained.update_and_process_changes(shown, &mut Ignore);
    assert_matches_fresh_projection(&mut app, &retained);
    assert!(app.semantics_node(button).is_some());
    assert!(app.is_projected(button));
    let idle = update_after_frame(&mut app, &mut projection, false);
    assert!(idle.nodes.is_empty());
    assert!(idle.tree.is_none());
}

#[test]
fn modal_reachability_agrees_with_individual_semantics_lookups() {
    use smudge_core::element::{Layer, Placement};

    for with_overlay in [false, true] {
        let open = RwSignal::new(false);
        let floating = RwSignal::new(with_overlay);
        let modal = open.clone();
        let panel_open = floating.clone();
        let mut app = app_with(move || {
            Element::new(Panel)
                .role(Role::Group)
                .child(
                    Element::new(Panel)
                        .role(Role::Button)
                        .accessible_label("Behind")
                        .focusable()
                        .on_press(|| {}),
                )
                .child(Element::new(Panel).overlay_in(
                    Layer::Floating,
                    panel_open,
                    Placement::TopRight,
                    || {
                        Element::new(Panel)
                            .role(Role::Button)
                            .accessible_label("Floating")
                            .width(px(40.0))
                            .height(px(30.0))
                            .focusable()
                            .on_press(|| {})
                    },
                ))
                .child(reader_dialog(modal, "Confirm", Some("Accept")))
        });
        let mut projection = Projection::new("Smudge");
        let initial = update_after_frame(&mut app, &mut projection, true);
        let mut retained = Tree::new(initial, true);
        let background: Vec<_> = app
            .semantics_nodes()
            .into_iter()
            .filter(|node| node.role == Role::Button)
            .collect();
        assert_eq!(background.len(), if with_overlay { 2 } else { 1 });
        let floating_id = background
            .iter()
            .find(|node| node.label.as_deref() == Some("Floating"))
            .map(|node| node.id);

        open.set(true);
        let opened = update_after_frame(&mut app, &mut projection, false);
        retained.update_and_process_changes(opened, &mut Ignore);
        let reachable_nodes = app.semantics_nodes();
        for node in &background {
            assert!(!app.is_projected(node.id));
            assert!(
                app.semantics_node(node.id).is_none(),
                "a modal hides {:?} from direct lookup as well as enumeration",
                node.label
            );
            assert!(!reachable_nodes.iter().any(|visible| visible.id == node.id));
        }
        for node in reachable_nodes {
            assert!(app.is_projected(node.id));
            assert_eq!(app.semantics_node(node.id), Some(node));
        }
        assert_matches_fresh_projection(&mut app, &retained);

        open.set(false);
        let closed = update_after_frame(&mut app, &mut projection, false);
        retained.update_and_process_changes(closed, &mut Ignore);
        assert_matches_fresh_projection(&mut app, &retained);
        for node in &background {
            assert!(app.is_projected(node.id));
            assert_eq!(
                app.semantics_node(node.id).and_then(|node| node.label),
                node.label
            );
        }
        if let Some(id) = floating_id {
            floating.set(false);
            let closed = update_after_frame(&mut app, &mut projection, false);
            retained.update_and_process_changes(closed, &mut Ignore);
            assert!(!app.is_projected(id));
            assert!(app.semantics_node(id).is_none());
            assert_matches_fresh_projection(&mut app, &retained);
        }
    }
}

#[test]
fn a_dialog_reports_as_modal_and_hides_the_tree_behind_it_until_it_closes() {
    let open = RwSignal::new(false);
    let shown = open.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("Behind")
                    .on_press(|| {}),
            )
            .child(Element::new(Panel).overlay_in(
                smudge_core::element::Layer::Dialog,
                shown.clone(),
                smudge_core::element::Placement::Cover,
                || {
                    Element::new(Panel)
                        .role(Role::Dialog)
                        .accessible_label("Confirm")
                        .child(
                            Element::new(Panel)
                                .role(Role::Button)
                                .accessible_label("Yes")
                                .on_press(|| {}),
                        )
                },
            ))
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    open.set(true);
    let opened = update_after_frame(&mut app, &mut projection, false);
    let dialog = node_with_role(&opened, AccessKitRole::Dialog);
    assert!(dialog.is_modal(), "the dialog reports as modal");
    let names: Vec<&str> = opened
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    assert!(names.contains(&"Yes"), "{names:?}");
    assert!(
        !names.contains(&"Behind"),
        "the tree behind is out of reach: {names:?}"
    );

    open.set(false);
    let closed = update_after_frame(&mut app, &mut projection, false);
    let names: Vec<&str> = closed
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    assert!(
        names.contains(&"Behind"),
        "the tree comes back whole: {names:?}"
    );
}

/// A dialog named `name` over the whole window while `open` reads `true`,
/// holding a button named `button` that takes the focus, or no focusable
/// node at all when `button` is `None`.
fn reader_dialog(
    open: RwSignal<bool>,
    name: &'static str,
    button: Option<&'static str>,
) -> Element<Panel> {
    Element::new(Panel).overlay_in(
        smudge_core::element::Layer::Dialog,
        open,
        smudge_core::element::Placement::Cover,
        move || {
            let dialog = Element::new(Panel)
                .role(Role::Dialog)
                .accessible_label(name)
                .trap_focus()
                .autofocus_first();
            match button {
                Some(button) => dialog.child(
                    Element::new(Panel)
                        .role(Role::Button)
                        .accessible_label(button)
                        .focusable()
                        .on_press(|| {}),
                ),
                None => dialog.child(
                    Element::new(Panel)
                        .role(Role::Label)
                        .accessible_label("Saving"),
                ),
            }
        },
    )
}

/// A widget that reports an empty description of its own.
struct EmptyDescription;

impl Widget for EmptyDescription {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            label: Some(String::from("Plain")),
            description: Some(String::new()),
            ..Semantics::new(Role::Button)
        })
    }
}

#[test]
fn an_empty_description_a_widget_reports_is_none() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Group)
            .child(Element::new(EmptyDescription))
    });
    let mut projection = Projection::new("Smudge");
    let update = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&update, AccessKitRole::Button).description(),
        None
    );
}

#[test]
fn a_reader_follows_dialogs_opening_over_each_other_and_closing_in_turn() {
    let (first, second, empty) = (
        RwSignal::new(false),
        RwSignal::new(false),
        RwSignal::new(false),
    );
    let (a, b, c) = (first.clone(), second.clone(), empty.clone());
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label("Behind")
                    .focusable()
                    .autofocus()
                    .on_press(|| {}),
            )
            .child(reader_dialog(a.clone(), "First", Some("Keep")))
            .child(reader_dialog(b.clone(), "Second", Some("Yes")))
            .child(reader_dialog(c.clone(), "Busy", None))
    });
    let mut projection = Projection::new("Smudge");
    let mut tree = Tree::new(update_after_frame(&mut app, &mut projection, true), true);
    let mut step = |app: &mut App, tree: &mut Tree| {
        let update = update_after_frame(app, &mut projection, false);
        tree.update_and_process_changes(update, &mut Ignore);
        let state = tree.state();
        let names: Vec<String> = reachable(tree)
            .0
            .values()
            .filter_map(|node| node.label().map(str::to_owned))
            .collect();
        let focus = state.focus().and_then(|node| node.label());
        (names, focus)
    };

    first.set(true);
    let (names, focus) = step(&mut app, &mut tree);
    assert!(names.contains(&String::from("Keep")) && !names.contains(&String::from("Behind")));
    assert_eq!(focus.as_deref(), Some("Keep"));

    second.set(true);
    let (names, focus) = step(&mut app, &mut tree);
    assert!(names.contains(&String::from("Yes")) && !names.contains(&String::from("Keep")));
    assert_eq!(focus.as_deref(), Some("Yes"));

    second.set(false);
    let (names, focus) = step(&mut app, &mut tree);
    assert!(
        names.contains(&String::from("Keep")) && !names.contains(&String::from("Yes")),
        "the first dialog comes back whole: {names:?}"
    );
    assert_eq!(focus.as_deref(), Some("Keep"));

    first.set(false);
    let (names, focus) = step(&mut app, &mut tree);
    assert!(names.contains(&String::from("Behind")), "{names:?}");
    assert_eq!(focus.as_deref(), Some("Behind"));

    empty.set(true);
    let (names, focus) = step(&mut app, &mut tree);
    assert!(
        names.contains(&String::from("Saving")) && !names.contains(&String::from("Behind")),
        "{names:?}"
    );
    assert_eq!(
        focus.as_deref(),
        Some("Smudge"),
        "the focus behind a dialog with nothing to focus falls back to the window"
    );
}

#[test]
fn an_invalid_field_reports_it_with_its_reason_and_a_new_reason_sends_it_again() {
    let (wrong, reason) = (
        RwSignal::new(false),
        RwSignal::new(String::from("Too long")),
    );
    let (invalid, described) = (wrong.clone(), reason.clone());
    let mut app = app_with(move || {
        let (invalid, described) = (invalid.clone(), described.clone());
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::TextInput)
                .accessible_label("Name")
                .invalid(move || invalid.get())
                .accessible_description(move || described.get()),
        )
    });
    let mut projection = Projection::new("Smudge");
    let first = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(
        node_with_role(&first, AccessKitRole::TextInput).invalid(),
        None
    );

    wrong.set(true);
    let flagged = update_after_frame(&mut app, &mut projection, false);
    let field = node_with_role(&flagged, AccessKitRole::TextInput);
    assert_eq!(field.invalid(), Some(accesskit::Invalid::True));
    assert_eq!(field.description(), Some("Too long"));

    reason.set(String::from("Use letters only"));
    let renamed = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&renamed, AccessKitRole::TextInput).description(),
        Some("Use letters only"),
        "a new reason sends the node again"
    );

    wrong.set(false);
    reason.set(String::new());
    let fixed = update_after_frame(&mut app, &mut projection, false);
    let field = node_with_role(&fixed, AccessKitRole::TextInput);
    assert_eq!(field.invalid(), None);
    assert_eq!(field.description(), None, "an empty reason is none");
}

#[test]
fn a_new_description_selection_or_open_state_sends_the_node_again() {
    let (open, picked, about) = (
        RwSignal::new(false),
        RwSignal::new(false),
        RwSignal::new(String::from("Opens the list")),
    );
    let (expanded, selected, described) = (open.clone(), picked.clone(), about.clone());
    let mut app = app_with(move || {
        let (expanded, selected, described) =
            (expanded.clone(), selected.clone(), described.clone());
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::ComboBox)
                .accessible_label("Fruit")
                .accessible_expanded(move || expanded.get())
                .accessible_selected(move || selected.get())
                .accessible_description(move || described.get()),
        )
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);

    open.set(true);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::ComboBox).is_expanded(),
        Some(true),
        "opening sends the node"
    );
    picked.set(true);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::ComboBox).is_selected(),
        Some(true),
        "picking sends it"
    );
    about.set(String::from("Picks a fruit"));
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        node_with_role(&update, AccessKitRole::ComboBox).description(),
        Some("Picks a fruit"),
        "a new description sends it"
    );
}

#[test]
fn a_named_image_projects_as_an_image() {
    let mut app = app_with(|| {
        Element::new(Panel)
            .role(Role::Image)
            .accessible_label("Sunset")
    });
    let update = update_after_frame(&mut app, &mut Projection::new("Images"), true);
    let _ = node_with_label(&update, AccessKitRole::Image, "Sunset");
}

struct KeyboardLinks(bool);

impl Widget for KeyboardLinks {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        let mut runs = vec![run("first", 0.0)];
        if self.0 {
            let mut second = run("second", 20.0);
            second.start = 5;
            runs.push(second);
        }
        Some(Semantics {
            text_runs: runs,
            links: vec![0..5, 5..11],
            ..Semantics::new(Role::Label)
        })
    }

    fn focus_stops(&self) -> usize {
        2
    }
}

#[test]
fn an_unbound_window_report_keeps_indexed_focus_without_querying_the_widget() {
    use smudge_core::window::WindowState;
    use std::{cell::Cell, rc::Rc};

    struct Links(Rc<Cell<usize>>);
    impl Widget for Links {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn semantics(&self) -> Option<Semantics> {
            KeyboardLinks(false).semantics()
        }
        fn focus_stops(&self) -> usize {
            self.0.set(self.0.get() + 1);
            1
        }
    }
    let queries = Rc::new(Cell::new(0));
    let announcer = Announcer::new();
    let mut app = app_with(|| Element::new(Links(queries.clone())).announcer(&announcer));
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let link = id_with_role(&initial, AccessKitRole::Link);
    let (owner, index) = projection.link_target(link).unwrap();
    assert!(app.request_focus_stop(owner, index));
    assert_eq!(
        update_after_frame(&mut app, &mut projection, false).focus,
        link
    );
    announcer.announce("Saved", Politeness::Polite);
    app.frame();
    queries.set(0);
    app.set_window_state(WindowState::default().with_maximized(true));
    let (update, invalidated) =
        projection.update_with_focus_invalidation(&mut app, 400., 200., 2., false);
    assert!(!invalidated);
    assert_eq!(queries.get(), 0);
    assert_eq!(update.focus, link);
    let spoken = announcements(&update);
    assert_eq!(spoken.len(), 1);
    assert_eq!(spoken[0].1, "Saved");
}

#[test]
fn focus_names_live_link_nodes_in_full_and_incremental_updates() {
    struct SecondRun;
    let second_run = RwSignal::new(true);
    let shown = second_run.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(KeyboardLinks(true)).height(px(40.0)).bind(
                SecondRun,
                move || shown.get(),
                |widget, shown| {
                    widget.0 = shown;
                    smudge_core::tree::Dirty::Paint
                },
            ),
        )
    });
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let first = initial
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessKitRole::Link && node.label() == Some("first"))
        .expect("first link projects");
    let second = initial
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessKitRole::Link && node.label() == Some("second"))
        .expect("second link projects");
    assert!(first.1.supports_action(Action::Focus));
    assert!(second.1.supports_action(Action::Focus));
    let first_id = first.0;
    let second_id = second.0;
    let owner = projection
        .link_target(first_id)
        .expect("first link target")
        .0;
    assert_eq!(projection.link_target(second_id), Some((owner, 1)));
    assert!(!node_with_role(&initial, AccessKitRole::Label).supports_action(Action::Focus));
    assert!(app.request_focus_stop(owner, 0));
    let full = update_after_frame(&mut app, &mut projection, true);
    assert_eq!(full.focus, first_id);
    let mut access = Tree::new(full, true);
    assert!(app.request_focus_stop(owner, 1));
    let incremental = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(incremental.focus, second_id);
    access.update_and_process_changes(incremental, &mut Ignore);

    second_run.set(false);
    let withdrawn = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        withdrawn.focus, WINDOW_ROOT,
        "focus must never name an unprojected link"
    );
    assert_eq!(
        projection.link_target(second_id),
        None,
        "withdrawn link is no longer an action target"
    );
    access.update_and_process_changes(withdrawn, &mut Ignore);
}

#[test]
fn a_link_that_is_cut_off_is_only_text_unless_it_has_the_focus() {
    let mut app = app_with(|| {
        let text = Element::new(KeyboardLinks(true))
            .size(Size::new(100.0, 40.0))
            .shrink(0.0);
        let view = Element::new(Panel)
            .column()
            .height(px(15.0))
            .overflow(Overflow::Clip);
        Element::new(Panel).column().child(view.child(text))
    });
    let (mut projection, mut tree) = cut_tree(&mut app);
    let links = |tree: &Tree| -> Vec<_> {
        let nodes = reachable(tree).0.into_values();
        nodes
            .filter(|node| node.role() == AccessKitRole::Link)
            .map(|node| (node.label().map(str::to_owned), node.bounds().is_some()))
            .collect()
    };
    let first = (Some(String::from("first")), true);
    assert_eq!(links(&tree), std::slice::from_ref(&first));
    assert!(app.request_focus_stop(projected(&app, Role::Label), 1));
    let update = update_after_frame(&mut app, &mut projection, false);
    tree.update_and_process_changes(update, &mut Ignore);
    assert_eq!(links(&tree), [first, (Some(String::from("second")), false)]);
}

#[test]
fn revealing_a_root_restores_live_synthetic_link_focus() {
    let hidden = RwSignal::new(false);
    let read = hidden.clone();
    let mut app = app_with(move || {
        Element::new(Panel)
            .role(Role::Group)
            .hidden(move || read.get())
            .child(Element::new(KeyboardLinks(true)).height(px(40.0)))
    });
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let first_id = initial
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessKitRole::Link && node.label() == Some("first"))
        .expect("first link projects")
        .0;
    let owner = projection
        .link_target(first_id)
        .expect("first link target")
        .0;
    let mut access = Tree::new(initial, true);
    assert!(app.request_focus_stop(owner, 0));
    let focused = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(focused.focus, first_id);
    access.update_and_process_changes(focused, &mut Ignore);

    hidden.set(true);
    let withdrawn = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(withdrawn.focus, WINDOW_ROOT);
    assert_eq!(projection.link_target(first_id), None);
    access.update_and_process_changes(withdrawn, &mut Ignore);

    hidden.set(false);
    app.frame();
    assert!(app.request_focus_stop(owner, 0));
    let revealed = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    let focus = revealed.focus;
    assert_eq!(projection.link_target(focus), Some((owner, 0)));
    assert!(
        revealed.nodes.iter().any(|(id, node)| {
            *id == focus && node.role() == AccessKitRole::Link && node.label() == Some("first")
        }),
        "focus names an emitted link"
    );
    access.update_and_process_changes(revealed, &mut Ignore);
    assert_eq!(reachable(&access).1, focus);
}

struct BoxLink(bool);

impl Widget for BoxLink {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            value: self.0.then(|| String::from("caption")),
            text_runs: if self.0 {
                vec![run("caption", 10.0)]
            } else {
                Vec::new()
            },
            links: std::iter::once(0..if self.0 { 7 } else { 0 }).collect(),
            ..Semantics::new(Role::Label)
        })
    }

    fn focus_stops(&self) -> usize {
        1
    }

    fn stop_rect(&self, index: usize) -> Option<smudge_core::geometry::Rect> {
        (index == 0).then_some(smudge_core::geometry::Rect::new(2.0, 3.0, 14.0, 16.0))
    }
}

#[test]
fn a_link_with_a_rectangle_but_no_text_can_take_accessibility_focus() {
    struct Caption;
    let caption = RwSignal::new(false);
    let shown = caption.clone();
    let mut app = app_with(move || {
        Element::new(Panel).role(Role::Group).child(
            Element::new(BoxLink(false)).height(px(20.0)).bind(
                Caption,
                move || shown.get(),
                |widget, text| {
                    widget.0 = text;
                    smudge_core::tree::Dirty::Paint
                },
            ),
        )
    });
    let mut projection = Projection::new("Smudge");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let id = id_with_role(&initial, AccessKitRole::Link);
    let node = node_with_role(&initial, AccessKitRole::Link);
    assert!(node.supports_action(Action::Focus));
    assert!(
        node.bounds()
            .is_some_and(|bounds| bounds.x0 == 4.0 && bounds.y0 == 6.0)
    );
    assert!(
        node_with_role(&initial, AccessKitRole::Label)
            .children()
            .contains(&id)
    );
    let (owner, index) = projection
        .link_target(id)
        .expect("box link is a live action target");
    assert!(app.request_focus_stop(owner, index));
    assert_eq!(
        update_after_frame(&mut app, &mut projection, false).focus,
        id
    );
    caption.set(true);
    let with_caption = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(
        with_caption.focus, id,
        "adding text keeps the live link identity"
    );
    let rendered = node_with_role(&with_caption, AccessKitRole::Link);
    assert_eq!(rendered.label(), Some("caption"));
    assert_eq!(rendered.children().len(), 1);
    assert!(
        rendered
            .bounds()
            .is_some_and(|bounds| bounds.x0 == 4.0 && bounds.y0 == 6.0),
        "the whole link box remains targetable after its text appears"
    );
}
#[test]
fn pending_repaint_keeps_resized_accessible_bounds() {
    let mut app = app_with(|| {
        Element::new(Panel).role(Role::Group).child(
            Element::new(Panel)
                .role(Role::Button)
                .width(smudge_core::style::pct(100.))
                .height(px(20.)),
        )
    });
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let button = id_with_role(&initial, AccessKitRole::Button);
    let mut retained = Tree::new(initial, true);
    assert_eq!(
        reachable(&retained).0[&button].bounds().unwrap().width(),
        400.
    );

    app.set_reduced_motion(true);
    app.set_viewport(Size::new(300., 100.), 2.);
    app.frame();
    let update = projection.update(&mut app, 600., 200., 2., false);
    assert!(update.tree.is_none());
    retained.update_and_process_changes(update, &mut Ignore);
    assert_eq!(
        reachable(&retained).0[&button].bounds().unwrap().width(),
        600.
    );
}

#[test]
fn pending_repaint_keeps_a_measured_parts_role_change() {
    use smudge_core::{
        style::{Part, Style},
        stylesheet::Stylesheet,
        tree::Dirty,
    };

    struct Badge(bool);
    impl Widget for Badge {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn role(&self) -> Option<Role> {
            self.0.then_some(Role::Label)
        }
        fn measured_parts(&self) -> &'static [Part] {
            &[Part::Code]
        }
        fn part_changed(&mut self, _: Part, style: &Style) -> Dirty {
            self.0 = style.layout.width != px(20.);
            Dirty::Paint
        }
    }

    let mut app = app_with(|| Element::new(Badge(true)).class("badge"));
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let label = id_with_role(&initial, AccessKitRole::Label);
    let mut retained = Tree::new(initial, true);
    app.set_reduced_motion(true);
    app.add_stylesheet(Stylesheet::parse(
        "parts.css",
        ".badge::code { width:20px }",
    ));
    let delta = update_after_frame(&mut app, &mut projection, false);
    assert!(delta.tree.is_none());
    retained.update_and_process_changes(delta, &mut Ignore);
    let full = update_after_frame(&mut app, &mut Projection::new("Window"), true);
    assert_eq!(window_children(&full), Some(Vec::new()));
    assert!(!reachable(&retained).0.contains_key(&label));
    assert_eq!(reachable(&retained), reachable(&Tree::new(full, true)));
}

#[test]
fn pending_marks_from_two_bindings_count_each_widget_once() {
    use smudge_core::tree::Dirty;
    struct Pair(bool, bool);
    impl Widget for Pair {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn semantics(&self) -> Option<Semantics> {
            let name = if self.0 && self.1 { "after" } else { "before" };
            Some(Semantics {
                label: Some(name.into()),
                ..Semantics::new(Role::Label)
            })
        }
    }
    struct Second;
    let changed = RwSignal::new(false);
    let mut app = app_with(|| {
        let mut group = Element::new(Panel).role(Role::Group);
        for _ in 0..2049 {
            let first = changed.clone();
            let second = changed.clone();
            group = group.child(
                Element::new(Pair(false, false))
                    .bind(
                        (),
                        move || first.get(),
                        |widget, changed| {
                            widget.0 = changed;
                            Dirty::Paint
                        },
                    )
                    .bind(
                        Second,
                        move || second.get(),
                        |widget, changed| {
                            widget.1 = changed;
                            Dirty::Paint
                        },
                    ),
            );
        }
        group
    });
    let mut projection = Projection::new("Window");
    update_after_frame(&mut app, &mut projection, true);
    changed.set(true);
    let update = update_after_frame(&mut app, &mut projection, false);
    assert!(update.tree.is_none());
    assert_eq!(update.nodes.len(), 2049);
    assert!(
        update
            .nodes
            .iter()
            .all(|(_, node)| node.label() == Some("after"))
    );
}

#[test]
fn pending_focus_move_retries_after_a_widget_query_panics() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    #[derive(Default)]
    struct Queries {
        fail: Cell<bool>,
        calls: Cell<usize>,
    }
    struct Links(Rc<Queries>);
    impl Widget for Links {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn semantics(&self) -> Option<Semantics> {
            KeyboardLinks(true).semantics()
        }
        fn focus_stops(&self) -> usize {
            self.0.calls.set(self.0.calls.get() + 1);
            assert!(!self.0.fail.replace(false), "stop query interrupted");
            2
        }
    }
    let queries = Rc::new(Queries::default());
    let announcer = Announcer::new();
    let caption = RwSignal::new("Before".to_owned());
    let read = caption.clone();
    let mut app = app_with(|| {
        Element::new(Panel)
            .child(
                Element::new(Panel)
                    .role(Role::Button)
                    .accessible_label(move || read.get()),
            )
            .child(Element::new(Links(queries.clone())).announcer(&announcer))
    });
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let button = id_with_role(&initial, AccessKitRole::Button);
    let links: Vec<_> = initial
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == AccessKitRole::Link)
        .map(|(id, _)| *id)
        .collect();
    let [first, second] = links[..] else {
        panic!("both keyboard stops project links")
    };
    let (owner, _) = projection.link_target(first).unwrap();
    let mut retained = Tree::new(initial, true);
    assert!(app.request_focus_stop(owner, 0));
    let focused = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(focused.focus, first);
    retained.update_and_process_changes(focused, &mut Ignore);

    caption.set("After".to_owned());
    app.frame();
    assert!(app.request_focus_stop(owner, 1));
    announcer.announce("Saved", Politeness::Polite);
    app.frame();
    queries.fail.set(true);
    assert!(
        catch_unwind(AssertUnwindSafe(
            || projection.update(&mut app, 400., 200., 2., false)
        ))
        .is_err()
    );
    let pending = app.has_a11y_changes();
    let retry = projection.update(&mut app, 400., 200., 2., false);
    let spoken = announcements(&retry);
    let focus = retry.focus;
    retained.update_and_process_changes(retry, &mut Ignore);
    queries.calls.set(0);
    let quiet = projection.update(&mut app, 400., 200., 2., false);
    assert_eq!(focus, second);
    assert!(pending);
    let (nodes, delivered_focus) = reachable(&retained);
    assert_eq!(delivered_focus, second);
    assert_eq!(nodes[&button].label(), Some("After"));
    assert_eq!(spoken.len(), 1);
    assert_eq!(spoken[0].1, "Saved");
    assert_eq!(quiet.focus, second);
    assert!(quiet.nodes.is_empty());
    assert_eq!(queries.calls.get(), 0);
}

#[test]
fn scrolling_a_roleless_child_preserves_its_parents_focus_stop() {
    use smudge_core::geometry::Point;
    use std::{cell::Cell, rc::Rc};

    struct Links(Rc<Cell<usize>>);
    impl Widget for Links {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn semantics(&self) -> Option<Semantics> {
            KeyboardLinks(true).semantics()
        }
        fn focus_stops(&self) -> usize {
            self.0.set(self.0.get() + 1);
            2
        }
    }
    let calls = Rc::new(Cell::new(0));
    let offset = RwSignal::new(Point::default());
    let read = offset.clone();
    let mut app = app_with(|| {
        Element::new(Links(calls.clone()))
            .scroll_offset(move || read.get())
            .child(Element::new(Panel).height(px(40.0)))
    });
    let child_bounds = |app: &App| {
        let mut bounds = None;
        app.visit_nodes(|depth, _, rect| {
            if depth == 1 {
                bounds = Some(rect);
            }
        });
        bounds.unwrap()
    };
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let link = initial
        .nodes
        .iter()
        .find(|(_, node)| node.role() == AccessKitRole::Link)
        .unwrap()
        .0;
    let (owner, stop) = projection.link_target(link).unwrap();
    assert!(app.request_focus_stop(owner, stop));
    assert_eq!(
        update_after_frame(&mut app, &mut projection, false).focus,
        link
    );
    let before = child_bounds(&app);
    offset.set(Point { x: 0.0, y: 10.0 });
    app.frame();
    assert_ne!(child_bounds(&app), before);
    calls.set(0);
    let update = projection.update(&mut app, 400.0, 200.0, 2.0, false);
    assert_eq!(update.focus, link);
    assert!(update.nodes.is_empty());
    assert_eq!(calls.get(), 0);
}

#[test]
fn a_backend_panic_leaves_the_new_dialog_roots_pending() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let open = RwSignal::new(false);
    let mut app = app_with(|| reader_dialog(open.clone(), "Confirm", None));
    let mut projection = Projection::new("Window");
    update_after_frame(&mut app, &mut projection, true);
    open.set(true);
    app.frame();
    let failed = catch_unwind(AssertUnwindSafe(|| {
        app.with_a11y_changes(|_, _| panic!("backend interrupted"))
    }));
    assert!(failed.is_err());
    let retry = app.take_a11y_changes();
    assert!(retry.reset && retry.roots_changed);
    assert_eq!(app.take_a11y_changes(), Default::default());
}

#[test]
fn measurement_after_two_bindings_removes_the_settled_label() {
    use smudge_core::{style::Align, tree::Dirty, widget::MeasureInput};
    use std::{cell::Cell, rc::Rc};

    struct Label {
        requested: bool,
        measured: Rc<Cell<bool>>,
    }
    impl Widget for Label {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn measure(&mut self, _: MeasureInput) -> Option<Size> {
            self.measured.set(self.requested);
            Some(Size::new(24., 12.))
        }
        fn role(&self) -> Option<Role> {
            self.measured.get().then_some(Role::Label)
        }
    }
    struct NoOp;
    let visible = RwSignal::new(true);
    let tick = RwSignal::new(false);
    let measured = Rc::new(Cell::new(true));
    let mut app = app_with(|| {
        let request = visible.clone();
        let noop = tick.clone();
        Element::new(Panel)
            .role(Role::Group)
            .row()
            .align_items(Align::Start)
            .child(
                Element::new(Label {
                    requested: true,
                    measured: measured.clone(),
                })
                .bind(
                    (),
                    move || request.get(),
                    |label, value| {
                        label.requested = value;
                        Dirty::Layout
                    },
                )
                .bind(
                    NoOp,
                    move || noop.get(),
                    |label, changed| {
                        if changed {
                            assert!(!label.requested && label.measured.get());
                        }
                        Dirty::Clean
                    },
                ),
            )
    });
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let group = id_with_role(&initial, AccessKitRole::Group);
    let label = id_with_role(&initial, AccessKitRole::Label);
    let mut retained = Tree::new(initial, true);
    assert_eq!(reachable(&retained).0[&group].children(), &[label]);

    visible.set(false);
    smudge_core::reactive::flush();
    tick.set(true);
    let delta = update_after_frame(&mut app, &mut projection, false);
    assert!(!measured.get());
    assert!(delta.tree.is_none());
    retained.update_and_process_changes(delta, &mut Ignore);
    let (nodes, _) = reachable(&retained);
    assert!(nodes[&group].children().is_empty());
    assert!(!nodes.contains_key(&label));
}

#[test]
fn incremental_retry_preserves_the_delivered_status_without_reannouncing_it() {
    retry_after_interrupted_status_update(false);
}

#[test]
fn activation_retry_builds_a_fresh_consumer_without_the_previous_status() {
    retry_after_interrupted_status_update(true);
}

fn retry_after_interrupted_status_update(activation: bool) {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
    };

    struct Interrupt(Rc<Cell<bool>>);
    impl Widget for Interrupt {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn focus_stops(&self) -> usize {
            assert!(!self.0.replace(false), "stop query interrupted");
            0
        }
    }
    let announcer = Announcer::new();
    let interrupt = Rc::new(Cell::new(false));
    let caption = RwSignal::new(String::from("Before"));
    let read = caption.clone();
    let mut app = app_with(|| {
        Element::new(Panel).announcer(&announcer).child(
            Element::new(Interrupt(interrupt.clone()))
                .role(Role::Label)
                .accessible_label(move || read.get()),
        )
    });
    let mut projection = Projection::new("Window");
    let initial = update_after_frame(&mut app, &mut projection, true);
    let mut retained = Tree::new(initial, true);
    announcer.announce("Saved", Politeness::Polite);
    let delivered = update_after_frame(&mut app, &mut projection, false);
    let spoken = announcements(&delivered);
    assert_eq!(spoken.len(), 1);
    let status = spoken[0].0;
    retained.update_and_process_changes(delivered, &mut Ignore);

    caption.set(String::from("After"));
    app.frame();
    interrupt.set(true);
    assert!(
        catch_unwind(AssertUnwindSafe(
            || projection.update(&mut app, 400., 200., 2., activation)
        ))
        .is_err()
    );
    let retry = projection.update(&mut app, 400., 200., 2., false);
    assert!(announcements(&retry).is_empty());
    if activation {
        let fresh = Tree::new(retry, true);
        let (nodes, _) = reachable(&fresh);
        assert!(!nodes.contains_key(&status));
        let children = nodes[&WINDOW_ROOT].children();
        assert_eq!(children.len(), 1);
        assert_eq!(nodes[&children[0]].label(), Some("After"));
        return;
    }
    retained.update_and_process_changes(retry, &mut Ignore);
    assert_eq!(
        reachable(&retained)
            .0
            .get(&status)
            .and_then(|node| node.label()),
        Some("Saved")
    );
}

#[test]
fn unknown_membership_reconciles_the_window_roots() {
    for initial in [false, true] {
        check_label_after_callback_rebuild(false, initial);
    }
}

#[test]
fn unknown_membership_reconciles_the_projected_group() {
    for initial in [false, true] {
        check_label_after_callback_rebuild(true, initial);
    }
}

fn check_label_after_callback_rebuild(nested: bool, initial: bool) {
    let tint = RwSignal::new(Color::WHITE);
    let visible = RwSignal::new(initial);
    let mut app = app_with(|| {
        let paint = tint.clone();
        let flag = visible.clone();
        let label = Element::new(ConditionalLabel(false))
            .background(move || ColorValue::from(paint.get()))
            .bind(
                (),
                move || flag.get(),
                |label, value| {
                    label.0 = value;
                    smudge_core::tree::Dirty::Paint
                },
            );
        if nested {
            Element::new(Panel)
                .role(Role::Group)
                .child(label)
                .into_any()
        } else {
            label.into_any()
        }
    });
    app.frame();
    let ((group, mut children), _) = app.with_a11y_changes(|app, changes| {
        assert!(changes.reset);
        let roots = app.semantics_roots();
        if nested {
            let [group] = roots[..] else {
                panic!("expected one group")
            };
            (
                Some(group),
                app.semantics_node(group)
                    .expect("the group projects")
                    .children,
            )
        } else {
            (None, roots)
        }
    });
    assert_eq!(children.len(), usize::from(initial));
    let original = children.first().copied();

    tint.set(Color::BLACK);
    app.frame();
    visible.set(!initial);
    app.frame();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.with_a11y_changes(|_, _| panic!("delivery interrupted"))
        }))
        .is_err()
    );
    let changes = app.take_a11y_changes();
    assert!(!changes.reset);
    if let Some(group) = group {
        if changes.changed.contains(&group) {
            children = app
                .semantics_node(group)
                .expect("the group projects")
                .children;
        }
    } else if changes.roots_changed {
        children = app.semantics_roots();
    }
    if let Some(label) = original {
        assert!(!children.contains(&label));
        assert!(children.is_empty());
        assert!(app.semantics_node(label).is_none());
        return;
    }
    let [label] = children[..] else {
        panic!("expected the new label in the retained child list")
    };
    assert!(changes.changed.contains(&label));
    assert_eq!(
        app.semantics_node(label).map(|node| node.role),
        Some(Role::Label)
    );
}

#[test]
fn a_dialog_window_reports_its_role_and_whether_it_is_modal() {
    for modal in [false, true] {
        let mut app = app_with(|| Element::new(Panel).role(Role::Group));
        let mut projection = Projection::new("Delete the file?");
        projection.set_dialog(modal);
        let update = update_after_frame(&mut app, &mut projection, true);

        let window = node_with_role(&update, AccessKitRole::Dialog);
        assert_eq!(window.label(), Some("Delete the file?"));
        assert_eq!(window.is_modal(), modal);
    }
}

/// A field in a view that two pages scroll to the end.
fn app_with_a_tall_form(label: &'static str) -> App {
    app_with(move || {
        smudge_widgets::scroll(
            smudge_core::widget::panel()
                .height(px(240.0))
                .shrink(0.0)
                .child(Element::new(Hinted).accessible_label(label)),
        )
        .height(px(100.0))
    })
}

/// A field that shows a hint while it is empty, and is named by it.
struct Hinted;

impl Widget for Hinted {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics {
            label: Some(String::from("name@example.com")),
            placeholder: Some(String::from("name@example.com")),
            ..Semantics::new(Role::TextInput)
        })
    }
}

#[test]
fn a_view_offers_the_ways_it_can_still_scroll() {
    let mut app = app_with_a_tall_form("Mail");
    let mut projection = Projection::new("form");
    app.frame();
    let mut update = update_after_frame(&mut app, &mut projection, true);
    let id = projected(&app, Role::ScrollView);
    for (up, down) in [(false, true), (true, true), (true, false)] {
        let view = node_with_role(&update, AccessKitRole::ScrollView);
        assert_eq!(view.supports_action(Action::ScrollUp), up);
        assert_eq!(view.supports_action(Action::ScrollDown), down);
        assert!(!view.supports_action(Action::ScrollLeft));
        assert!(!view.supports_action(Action::ScrollRight));
        assert_eq!(view.scroll_y() > Some(0.0), up);
        assert_eq!(view.scroll_y_max(), Some(280.0), "in physical pixels");
        assert_eq!(app.scroll(id, ScrollDirection::Down), down);
        app.frame();
        update = update_after_frame(&mut app, &mut projection, false);
    }
}

#[test]
fn a_hint_is_reported_beside_a_name_and_never_twice() {
    for (label, hint) in [
        ("Mail", Some("name@example.com")),
        ("name@example.com", None),
    ] {
        let mut app = app_with_a_tall_form(label);
        let update = update_after_frame(&mut app, &mut Projection::new("form"), true);
        let field = node_with_role(&update, AccessKitRole::TextInput);
        assert_eq!(field.label(), Some(label));
        assert_eq!(field.placeholder(), hint);
    }
}

#[test]
fn a_hidden_text_of_any_length_is_one_empty_line_where_what_does_not_show_is_left_out() {
    let runs = std::rc::Rc::new(std::cell::RefCell::new(vec![run("abc", 0.0)]));
    let name = RwSignal::new(String::from("1"));
    let (held, read) = (runs.clone(), name.clone());
    let mut app = app_with(move || {
        Element::new(Runs(held))
            .size(Size::new(100.0, 40.0))
            .role(Role::PasswordInput)
            .accessible_label(move || read.get())
    });
    let mut projection = Projection::new("Smudge");
    projection.leave_out_hidden();
    let update = update_after_frame(&mut app, &mut projection, true);
    let line = node_with_role(&update, AccessKitRole::TextRun);
    assert_eq!(line.value(), Some(""));
    assert!(line.character_lengths().is_empty());
    let lines = node_with_role(&update, AccessKitRole::PasswordInput)
        .children()
        .to_vec();
    assert_eq!(lines.len(), 1);

    *runs.borrow_mut() = vec![run("abc", 0.0), run("de", 10.0)];
    name.set(String::from("2"));
    let update = update_after_frame(&mut app, &mut projection, false);
    assert_eq!(update.nodes.len(), 1, "only the name is new");
    let field = node_with_role(&update, AccessKitRole::PasswordInput);
    assert_eq!(field.children(), lines);
}

#[test]
fn a_calendar_names_the_day_its_keys_act_on() {
    use smudge_widgets::{CalendarExt, CalendarLocale, Date, Weekday};

    let mut app = app_with(|| {
        smudge_widgets::calendar(RwSignal::new(Date::new(2026, 3, 9)))
            .today(|| Date::new(2026, 3, 10))
            .locale(|| {
                let mut locale = CalendarLocale::default();
                locale.first_weekday = Weekday::Sunday;
                locale
            })
    });
    let mut projection = Projection::new("Smudge");
    update_after_frame(&mut app, &mut projection, true);
    for key in [Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::ArrowRight] {
        app.handle_event(InputEvent::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        app.frame();
    }
    let update = projection.update(&mut app, 400.0, 200.0, 1.0, true);
    let table = node_with_role(&update, AccessKitRole::Table);
    assert_eq!(table.column_count(), Some(7));
    let day = |wanted: &dyn Fn(NodeId, &accesskit::Node) -> bool| {
        let found = update.nodes.iter().find(|(id, node)| wanted(*id, node));
        let (_, node) = found.expect("the day is in the tree");
        (node.label().map(str::to_owned), node.column_index())
    };
    assert_eq!(
        day(&|id, _| Some(id) == table.active_descendant()),
        (Some("Tuesday 10 March 2026".to_owned()), Some(2))
    );
    assert_eq!(
        day(&|_, node| node.is_selected() == Some(true)),
        (Some("Monday 9 March 2026".to_owned()), Some(1))
    );
    assert_eq!(
        day(&|_, node| node.description() == Some("Today")).1,
        Some(2)
    );
}
