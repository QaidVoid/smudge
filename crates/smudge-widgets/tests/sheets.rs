//! Menus, dropdowns and dialogs along the bottom of a narrow window.

use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, PointerButton};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{ContextMenuExt, button, dropdown, menu, menu_item, modal, submenu};

const NARROW: Size = Size {
    width: 300.0,
    height: 400.0,
};
const WIDE: Size = Size {
    width: 600.0,
    ..NARROW
};

fn adapt(harness: &mut Harness) {
    let sheet = Stylesheet::parse("app.css", ":root { --sheet-breakpoint: 500px; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
}

fn resize(harness: &mut Harness, size: Size) {
    harness.app().set_viewport(size, 1.0);
    harness.settle();
}

fn bounds(harness: &mut Harness, role: Role) -> Option<Rect> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .rfind(|node| node.role == role)
        .map(|node| node.bounds)
}

fn open_menu(harness: &mut Harness, at: Point) {
    harness.event(InputEvent::pointer_down(at, PointerButton::Secondary));
    harness.event(InputEvent::pointer_up(at, PointerButton::Secondary));
}

/// The place of a sheet of the height that `of` has.
fn sheet(of: Rect) -> Rect {
    let bottom = NARROW.height - 8.0;
    Rect::new(8.0, bottom - of.height(), NARROW.width - 8.0, bottom)
}

/// A File menu over a button that counts its presses.
fn scene(size: Size, chosen: &RwSignal<u32>, pressed: &RwSignal<u32>) -> Harness {
    TextSystem::bundled_only().install();
    let (chosen, pressed) = (chosen.clone(), pressed.clone());
    let mut harness = Harness::new(size.width, size.height, 1.0, move || {
        let (chosen, pressed) = (chosen.clone(), pressed.clone());
        panel()
            .column()
            .align_items(Align::Start)
            .child(menu("File", move || {
                let chosen = chosen.clone();
                vec![
                    menu_item("Open", move || chosen.update(|chosen| *chosen += 1)),
                    submenu("Recent", || vec![menu_item("Map", || {})]),
                ]
            }))
            .child(button("Under").on_press(move || pressed.update(|pressed| *pressed += 1)))
    });
    harness.settle();
    harness
}

const TITLE: Point = Point { x: 10.0, y: 10.0 };

#[test]
fn a_menu_is_a_sheet_in_a_narrow_window_and_a_popup_in_a_wide_one() {
    let (chosen, pressed) = (RwSignal::new(0), RwSignal::new(0));
    let mut harness = scene(NARROW, &chosen, &pressed);
    harness.click(TITLE);
    harness.settle();
    let popup = bounds(&mut harness, Role::Menu).expect("the menu is open");
    assert!(popup.y0 < 40.0, "{popup:?} without a breakpoint");
    harness.click(TITLE);
    adapt(&mut harness);
    harness.click(TITLE);
    harness.settle();
    let narrow = bounds(&mut harness, Role::Menu).expect("the menu is open");
    assert_eq!(narrow, sheet(narrow));
    harness.assert_matches_full_repaint();
    resize(&mut harness, WIDE);
    assert_eq!(bounds(&mut harness, Role::Menu), Some(popup));
    resize(&mut harness, NARROW);
    assert_eq!(bounds(&mut harness, Role::Menu), Some(narrow));
    resize(
        &mut harness,
        Size {
            width: 340.0,
            ..NARROW
        },
    );
    let wider = bounds(&mut harness, Role::Menu).expect("the menu is open");
    assert_eq!((wider.x0, wider.x1), (8.0, 332.0));
    resize(&mut harness, NARROW);
    harness.click(Point {
        x: 150.0,
        y: narrow.y0 + 30.0,
    });
    harness.settle();
    assert_eq!(chosen.get(), 1);
    assert_eq!(bounds(&mut harness, Role::Menu), None);
    assert!(!harness.woken());
}

#[test]
fn a_press_beside_a_sheet_only_closes_it() {
    let (chosen, pressed) = (RwSignal::new(0), RwSignal::new(0));
    let mut harness = scene(NARROW, &chosen, &pressed);
    adapt(&mut harness);
    for at in [TITLE, Point { x: 20.0, y: 45.0 }] {
        harness.click(TITLE);
        harness.settle();
        assert!(bounds(&mut harness, Role::Menu).is_some());
        harness.click(at);
        harness.settle();
        assert_eq!(bounds(&mut harness, Role::Menu), None);
    }
    assert_eq!(pressed.get(), 0);
    harness.click(Point { x: 20.0, y: 45.0 });
    assert_eq!(pressed.get(), 1);
}

#[test]
fn a_submenu_is_a_sheet_too_and_its_item_closes_both() {
    let (chosen, pressed) = (RwSignal::new(0), RwSignal::new(0));
    let mut harness = scene(NARROW, &chosen, &pressed);
    adapt(&mut harness);
    harness.click(TITLE);
    harness.settle();
    let first = bounds(&mut harness, Role::Menu).expect("the menu is open");
    harness.click(Point {
        x: 150.0,
        y: first.y1 - 30.0,
    });
    harness.settle();
    let second = bounds(&mut harness, Role::Menu).expect("the submenu is open");
    assert_eq!(second, sheet(second));
    harness.click(Point {
        x: 150.0,
        y: second.y1 - 30.0,
    });
    harness.settle();
    assert_eq!(bounds(&mut harness, Role::Menu), None);
}

/// The names of the items in the menu on top.
fn items(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    let top = nodes.iter().rposition(|node| node.role == Role::Menu);
    let nodes = nodes.into_iter().skip(top.expect("a menu is open"));
    nodes
        .filter(|node| node.role == Role::MenuItem)
        .filter_map(|node| node.label)
        .collect()
}

fn focused(harness: &mut Harness) -> Option<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().find(|node| node.focused)
}

#[test]
fn a_submenu_sheet_starts_with_a_row_that_goes_back() {
    let (chosen, pressed) = (RwSignal::new(0), RwSignal::new(0));
    let mut harness = scene(NARROW, &chosen, &pressed);
    adapt(&mut harness);
    harness.click(TITLE);
    harness.settle();
    assert_eq!(items(&mut harness), ["Open", "Recent"]);
    let parent = bounds(&mut harness, Role::Menu).expect("the menu is open");

    let open_submenu = |harness: &mut Harness| {
        harness.click(Point {
            x: 150.0,
            y: parent.y1 - 30.0,
        });
        harness.settle();
        assert_eq!(items(harness), ["Recent", "Map"]);
        bounds(harness, Role::Menu).expect("the submenu is open")
    };
    let submenu = open_submenu(&mut harness);
    harness.click(Point {
        x: 150.0,
        y: submenu.y0 + 30.0,
    });
    harness.settle();
    assert_eq!(items(&mut harness), ["Open", "Recent"]);

    open_submenu(&mut harness);
    let first = focused(&mut harness).and_then(|node| node.label);
    assert_eq!(first.as_deref(), Some("Map"));
    harness.press_key(Key::ArrowUp);
    let back = focused(&mut harness).expect("the row takes the focus");
    assert_eq!(
        (back.label.as_deref(), back.expanded),
        (Some("Recent"), Some(true))
    );
    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!(items(&mut harness), ["Open", "Recent"]);

    open_submenu(&mut harness);
    resize(&mut harness, WIDE);
    assert_eq!(
        items(&mut harness),
        ["Map"],
        "a popup has its parent beside"
    );
    assert_eq!((chosen.get(), pressed.get()), (0, 0));
}

#[test]
fn the_picked_choice_of_a_dropdown_has_a_check_mark() {
    TextSystem::bundled_only().install();
    let picked = RwSignal::new(1);
    let select = picked.clone();
    let mut harness = Harness::new(NARROW.width, NARROW.height, 1.0, move || {
        let choices = || vec!["One".to_owned(), "Two".to_owned()];
        panel()
            .align_items(Align::Start)
            .child(dropdown(choices, select))
    });
    harness.settle();
    for narrow in [false, true] {
        if narrow {
            adapt(&mut harness);
        }
        harness.click(TITLE);
        harness.settle();
        let nodes = harness.app().semantics_nodes();
        let rows = nodes.iter().filter(|node| node.role == Role::ListBoxOption);
        let marked: Vec<bool> = rows
            .map(|row| {
                let row = row.bounds;
                let ends = (row.x1 - 30.0) as u32..(row.x1 - 3.0) as u32;
                let place = |x| harness.pixel(x, row.y0 as u32 + 3);
                let around = place(row.x1 as u32 - 15);
                let mut lines = row.y0 as u32 + 3..row.y1 as u32 - 3;
                lines.any(|y| ends.clone().any(|x| harness.pixel(x, y) != around))
            })
            .collect();
        assert_eq!(marked, [false, true], "narrow {narrow}");
        harness.press_key(Key::Escape);
        harness.settle();
    }
}

#[test]
fn a_context_menu_that_opens_at_another_point_is_a_sheet_again() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(NARROW.width, NARROW.height, 1.0, || {
        panel().context_menu(|| vec![menu_item("Copy", || {})])
    });
    adapt(&mut harness);
    for x in [50.0, 90.0] {
        open_menu(&mut harness, Point { x, y: 60.0 });
        harness.settle();
        let menu = bounds(&mut harness, Role::Menu).expect("the menu is open");
        assert_eq!(menu, sheet(menu));
        harness.click(Point { x: 5.0, y: 5.0 });
        harness.settle();
    }
    resize(&mut harness, WIDE);
    open_menu(&mut harness, Point { x: 90.0, y: 60.0 });
    harness.settle();
    let menu = bounds(&mut harness, Role::Menu).expect("the menu is open");
    assert_eq!((menu.x0, menu.y0), (90.0, 60.0));
}

#[test]
fn a_long_list_of_choices_stays_in_the_window_as_a_sheet() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(NARROW.width, NARROW.height, 1.0, || {
        let choices = || (0..40).map(|at| format!("Choice {at}")).collect();
        panel()
            .align_items(Align::Start)
            .child(dropdown(choices, RwSignal::new(20)))
    });
    adapt(&mut harness);
    harness.click(TITLE);
    harness.settle();
    let list = bounds(&mut harness, Role::ListBox).expect("the list is open");
    assert_eq!(list, Rect::new(8.0, 8.0, 292.0, 392.0));
    let nodes = harness.app().semantics_nodes();
    let picked = nodes.iter().find(|node| node.focused).expect("a choice");
    assert_eq!(picked.label.as_deref(), Some("Choice 20"));
    assert!(picked.bounds.y0 > list.y0 && picked.bounds.y1 < list.y1);
}

#[test]
fn a_dialog_lies_along_the_bottom_of_a_narrow_window_only() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(NARROW.width, NARROW.height, 1.0, || {
        panel().child(modal(RwSignal::new(true), || {
            panel()
                .width(px(200.0))
                .height(px(100.0))
                .child(label("Saved"))
        }))
    });
    harness.settle();
    let middle = Rect::new(50.0, 150.0, 250.0, 250.0);
    assert_eq!(bounds(&mut harness, Role::Dialog), Some(middle));
    adapt(&mut harness);
    resize(&mut harness, WIDE);
    resize(&mut harness, NARROW);
    let bottom = Rect::new(8.0, 292.0, 292.0, 392.0);
    assert_eq!(bounds(&mut harness, Role::Dialog), Some(bottom));
    resize(&mut harness, WIDE);
    let middle = Rect::new(200.0, 150.0, 400.0, 250.0);
    assert_eq!(bounds(&mut harness, Role::Dialog), Some(middle));
}
