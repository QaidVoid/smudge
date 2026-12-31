//! Tabs, by pointer and by keyboard.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::geometry::{Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::tabs;

/// Returns the projected node named `name` with `role`, if it shows.
fn named(harness: &mut Harness, role: Role, name: &str) -> Option<SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == role && node.label.as_deref() == Some(name))
}

/// A window of tabs named One, Two and Three, each panel a label of its
/// name, counting how many times a panel was built.
fn scene(selected: RwSignal<usize>, builds: Rc<Cell<u32>>) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let built = |name: &'static str| {
            let builds = Rc::clone(&builds);
            move || {
                builds.set(builds.get() + 1);
                label(format!("{name} panel")).height(px(40.0))
            }
        };
        panel().align_items(Align::Start).child(
            tabs(selected.clone())
                .tab("One", built("One"))
                .tab("Two", built("Two"))
                .tab("Three", built("Three")),
        )
    });
    harness.frame();
    harness
}

/// Clicks the middle of the tab named `name`.
fn press_tab(harness: &mut Harness, name: &str) {
    let bounds = named(harness, Role::Tab, name)
        .unwrap_or_else(|| panic!("the window shows the {name} tab"))
        .bounds;
    harness.click(Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    });
    harness.frame();
}

#[test]
fn a_press_on_a_tab_shows_its_panel_alone() {
    let selected = RwSignal::new(0);
    let mut harness = scene(selected.clone(), Rc::new(Cell::new(0)));
    assert!(named(&mut harness, Role::TabList, "One").is_none());
    assert_eq!(
        named(&mut harness, Role::Tab, "One").and_then(|tab| tab.selected),
        Some(true)
    );
    assert!(named(&mut harness, Role::TabPanel, "One").is_some());
    assert!(
        named(&mut harness, Role::TabPanel, "Two").is_none(),
        "hidden"
    );

    press_tab(&mut harness, "Two");

    assert_eq!(selected.get(), 1);
    assert_eq!(
        named(&mut harness, Role::Tab, "Two").and_then(|tab| tab.selected),
        Some(true)
    );
    assert_eq!(
        named(&mut harness, Role::Tab, "One").and_then(|tab| tab.selected),
        Some(false)
    );
    assert!(named(&mut harness, Role::TabPanel, "Two").is_some());
    assert!(named(&mut harness, Role::TabPanel, "One").is_none());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_tab_reports_its_place_among_the_tabs() {
    let mut harness = scene(RwSignal::new(0), Rc::new(Cell::new(0)));
    let places = ["One", "Two", "Three"]
        .map(|name| named(&mut harness, Role::Tab, name).and_then(|tab| tab.position));
    assert_eq!(places, [Some(0), Some(1), Some(2)]);
    let nodes = harness.app().semantics_nodes();
    let list = nodes.iter().find(|node| node.role == Role::TabList);
    assert_eq!(list.and_then(|list| list.set_size), Some(3));
}

#[test]
fn the_arrows_move_along_the_tabs_and_show_each_panel() {
    let selected = RwSignal::new(0);
    let mut harness = scene(selected.clone(), Rc::new(Cell::new(0)));
    press_tab(&mut harness, "One");

    harness.press_key(Key::ArrowRight);
    assert_eq!(selected.get(), 1);
    harness.press_key(Key::End);
    assert_eq!(selected.get(), 2);
    harness.press_key(Key::ArrowRight);
    assert_eq!(selected.get(), 0, "wrapping to the first");
    harness.frame();
    assert!(
        named(&mut harness, Role::Tab, "One").is_some_and(|tab| tab.focused),
        "the focus moves with the selection"
    );
}

#[test]
fn every_panel_is_built_once_and_kept_while_another_shows() {
    let selected = RwSignal::new(0);
    let builds = Rc::new(Cell::new(0));
    let mut harness = scene(selected, Rc::clone(&builds));
    assert_eq!(builds.get(), 3);

    press_tab(&mut harness, "Three");
    press_tab(&mut harness, "One");

    assert_eq!(builds.get(), 3, "no panel was built again");
}

#[test]
fn tab_stops_once_on_the_row_at_the_shown_tab_and_selects_nothing_passing() {
    TextSystem::bundled_only().install();
    let selected = RwSignal::new(1_usize);
    let bound = selected.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let field = |name: &'static str| {
            move || {
                panel()
                    .width(px(40.0))
                    .height(px(20.0))
                    .role(Role::Button)
                    .accessible_label(name)
                    .focusable()
            }
        };
        panel().align_items(Align::Start).child(
            tabs(bound.clone())
                .tab("One", field("In one"))
                .tab("Two", field("In two"))
                .tab("Three", field("In three")),
        )
    });
    harness.frame();
    let focused = |harness: &mut Harness| {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.focused)
            .and_then(|node| node.label)
    };

    harness.press_key(Key::Tab);
    assert_eq!(
        focused(&mut harness).as_deref(),
        Some("Two"),
        "the shown tab"
    );
    harness.press_key(Key::Tab);
    assert_eq!(
        focused(&mut harness).as_deref(),
        Some("In two"),
        "then its panel"
    );
    harness.press_key_with(
        Key::Tab,
        smudge_core::input::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(focused(&mut harness).as_deref(), Some("Two"));
    assert_eq!(selected.get(), 1, "passing the tabs selects none");

    harness.press_key(Key::ArrowRight);
    assert_eq!(selected.get(), 2, "the arrows still select");
}

#[test]
fn rtl_tab_arrows_follow_the_visual_order() {
    let selected = RwSignal::new(0);
    let mut harness = scene(selected.clone(), Rc::new(Cell::new(0)));
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    press_tab(&mut harness, "One");
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(selected.get(), 1);
    assert!(named(&mut harness, Role::Tab, "Two").is_some_and(|tab| tab.focused));
    assert!(named(&mut harness, Role::TabPanel, "Two").is_some());
}

/// A vertical list of tabs One, Two and Three in a window of 300 by 200, each
/// panel a `content` of its own.
fn column_scene<E: smudge_core::element::IntoElement>(
    selected: RwSignal<usize>,
    content: impl Fn() -> E + Copy + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            tabs(selected.clone())
                .vertical()
                .tab("One", content)
                .tab("Two", content)
                .tab("Three", content),
        )
    });
    harness.frame();
    harness
}

/// The bounds of the shown node named `name` with `role`.
fn bounds(harness: &mut Harness, role: Role, name: &str) -> Rect {
    named(harness, role, name)
        .unwrap_or_else(|| panic!("the window shows {name}"))
        .bounds
}

#[test]
fn vertical_tabs_stand_below_each_other_beside_the_panel() {
    let mut harness = column_scene(RwSignal::new(0), panel);
    let [one, two, three] =
        ["One", "Two", "Three"].map(|name| bounds(&mut harness, Role::Tab, name));
    let shown = bounds(&mut harness, Role::TabPanel, "One");
    assert_eq!((one.x0, two.x0, three.x0), (0.0, 0.0, 0.0));
    assert_eq!((one.x1, two.x1), (three.x1, three.x1), "one width for all");
    assert_eq!((one.y1, two.y1), (two.y0, three.y0));
    assert!(shown.x0 > three.x1, "the panel starts after the column");
    assert_eq!((shown.y0, shown.y1), (0.0, 200.0));
}

#[test]
fn up_and_down_move_along_vertical_tabs_and_left_and_right_do_not() {
    let selected = RwSignal::new(0);
    let mut harness = column_scene(selected.clone(), panel);
    press_tab(&mut harness, "One");

    for (key, shown) in [
        (Key::ArrowRight, 0),
        (Key::ArrowDown, 1),
        (Key::ArrowLeft, 1),
        (Key::End, 2),
        (Key::ArrowDown, 0),
        (Key::ArrowUp, 2),
        (Key::Home, 0),
    ] {
        let pressed = format!("{key:?}");
        harness.press_key(key);
        harness.frame();
        assert_eq!(selected.get(), shown, "after {pressed}");
    }
    assert!(named(&mut harness, Role::Tab, "One").is_some_and(|tab| tab.focused));
}

#[test]
fn a_wide_panel_does_not_squeeze_vertical_tabs() {
    let mut narrow = column_scene(RwSignal::new(0), panel);
    let mut wide = column_scene(RwSignal::new(0), || {
        label("a long line of words that needs more room than the window has to give".to_owned())
    });
    assert_eq!(
        bounds(&mut wide, Role::Tab, "Three"),
        bounds(&mut narrow, Role::Tab, "Three")
    );
    assert!(bounds(&mut wide, Role::TabPanel, "One").x1 <= 300.0);
}

#[test]
fn vertical_tabs_mirror_with_the_writing_direction_and_so_do_their_lines() {
    let mut harness = column_scene(RwSignal::new(0), panel);
    let theme = Theme::light();
    let accent = theme.color(ColorToken::ACCENT);
    let accent = Some([accent.r, accent.g, accent.b, 255]);
    let one = bounds(&mut harness, Role::Tab, "One");
    let (width, middle) = (one.x1 as u32, (one.y1 / 2.0) as u32);
    assert_eq!(harness.pixel(width - 1, middle), accent, "beside the panel");
    assert_ne!(harness.pixel(0, middle), accent);
    assert_ne!(harness.pixel(4, one.y1 as u32 - 1), accent, "none below");

    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    let one = bounds(&mut harness, Role::Tab, "One");
    assert_eq!(one.x1, 300.0);
    assert!(bounds(&mut harness, Role::TabPanel, "One").x1 < one.x0);
    assert_eq!(harness.pixel(one.x0 as u32, middle), accent);
    assert_ne!(harness.pixel(299, middle), accent);
    harness.assert_matches_full_repaint();
}

#[test]
fn tabs_inside_a_vertical_panel_keep_their_own_direction() {
    let mut harness = column_scene(RwSignal::new(0), || {
        tabs(RwSignal::new(0))
            .tab("Left", panel)
            .tab("Right", panel)
    });
    let left = bounds(&mut harness, Role::Tab, "Left");
    let right = bounds(&mut harness, Role::Tab, "Right");
    assert_eq!((left.y0, left.x1), (right.y0, right.x0));
    assert!(bounds(&mut harness, Role::TabPanel, "Left").y0 > left.y1);
}
