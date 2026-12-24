//! Lists of dropdowns and menus that are taller than the window.

use std::time::Duration;

use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{InputEvent, Key};
use smudge_core::reactive::RwSignal;
use smudge_core::semantics::{Role, ScrollDirection, SemanticsNode};
use smudge_core::style::{Align, Direction, Edges, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{MenuItem, column, dropdown, menu, menu_item, scroll, submenu};

const WIDTH: f32 = 300.0;

fn nodes(harness: &mut Harness) -> Vec<SemanticsNode> {
    harness.app().semantics_nodes()
}

fn with_role(harness: &mut Harness, role: Role) -> Option<SemanticsNode> {
    nodes(harness).into_iter().find(|node| node.role == role)
}

fn named(harness: &mut Harness, name: &str) -> Rect {
    nodes(harness)
        .into_iter()
        .find(|node| node.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} shows"))
        .bounds
}

fn focused(harness: &mut Harness) -> Option<SemanticsNode> {
    nodes(harness).into_iter().find(|node| node.focused)
}

fn middle(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) * 0.5,
        y: (rect.y0 + rect.y1) * 0.5,
    }
}

fn list(harness: &mut Harness) -> Rect {
    with_role(harness, Role::ListBox)
        .expect("the list shows")
        .bounds
}

/// A window of the height `height` with a page that scrolls, on which a field
/// for the hour lies `top` down.
fn hours(height: f32, top: f32, count: usize, picked: usize) -> Harness {
    TextSystem::bundled_only().install();
    let selected = RwSignal::new(picked);
    let mut harness = Harness::new(WIDTH, height, 1.0, move || {
        scroll(
            column()
                .align_items(Align::Start)
                .child(panel().height(px(top)).shrink(0.0))
                .child(
                    dropdown(
                        move || (0..count).map(|hour| format!("Hour {hour:02}")).collect(),
                        selected,
                    )
                    .accessible_label("Hour"),
                )
                .child(panel().height(px(1000.0)).shrink(0.0)),
        )
        .height(px(height))
    });
    harness.frame();
    harness
}

fn open(harness: &mut Harness) {
    let field = named(harness, "Hour");
    harness.click(middle(field));
    harness.settle();
}

/// Checks that the entry with the focus shows whole.
fn assert_focus_shows(harness: &mut Harness, name: &str) {
    harness.settle();
    let entry = focused(harness).expect("an entry has the focus");
    assert_eq!(entry.label.as_deref(), Some(name));
    let list = list(harness);
    assert!(
        entry.bounds.y0 >= list.y0 && entry.bounds.y1 <= list.y1,
        "{name} at {:?} in {list:?}",
        entry.bounds
    );
}

#[test]
fn a_long_list_takes_the_larger_side_and_stays_clear_of_the_bars() {
    let bars = Edges {
        top: 24.0,
        right: 0.0,
        bottom: 40.0,
        left: 0.0,
    };
    for top in [100.0, 400.0] {
        let mut harness = hours(600.0, top, 60, 0);
        harness.app().set_insets(bars, 0.0);
        harness.frame();
        open(&mut harness);
        let (field, list) = (named(&mut harness, "Hour"), list(&mut harness));
        if top < 300.0 {
            assert!(list.y0 >= field.y1 && list.y1 <= 560.0, "{list:?}");
            assert!(list.y1 >= 556.0, "it takes the room there is: {list:?}");
        } else {
            assert!(list.y0 >= 24.0 && list.y1 <= field.y0, "{list:?}");
            assert!(list.y0 <= 28.0, "it takes the room there is: {list:?}");
        }
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_list_opens_with_the_picked_entry_near_its_middle() {
    let mut harness = hours(600.0, 100.0, 60, 30);
    open(&mut harness);
    let (list, entry) = (list(&mut harness), named(&mut harness, "Hour 30"));
    let off = middle(entry).y - middle(list).y;
    assert!(off.abs() < entry.height(), "{entry:?} in {list:?}");

    let mut harness = hours(600.0, 100.0, 60, 59);
    open(&mut harness);
    assert_focus_shows(&mut harness, "Hour 59");
}

#[test]
fn the_keys_keep_the_entry_with_the_focus_in_view() {
    let mut harness = hours(400.0, 20.0, 60, 0);
    open(&mut harness);
    let rows = {
        let row = named(&mut harness, "Hour 00").height();
        (list(&mut harness).height() / row) as usize
    };
    harness.press_key(Key::End);
    assert_focus_shows(&mut harness, "Hour 59");
    harness.press_key(Key::ArrowDown);
    assert_focus_shows(&mut harness, "Hour 00");
    for _ in 0..rows + 2 {
        harness.press_key(Key::ArrowDown);
    }
    assert_focus_shows(&mut harness, &format!("Hour {:02}", rows + 2));
    harness.press_key(Key::Home);
    assert_focus_shows(&mut harness, "Hour 00");

    harness.press_key(Key::PageDown);
    harness.settle();
    let page = focused(&mut harness).and_then(|node| node.position);
    let page = page.expect("an entry has the focus");
    assert!(page + 2 >= rows && page < rows, "{page} of {rows}");
    assert_focus_shows(&mut harness, &format!("Hour {page:02}"));
    harness.press_key(Key::PageDown);
    assert_focus_shows(&mut harness, &format!("Hour {:02}", 2 * page));
    harness.press_key(Key::PageUp);
    assert_focus_shows(&mut harness, &format!("Hour {page:02}"));
    harness.press_key(Key::PageUp);
    harness.press_key(Key::PageUp);
    assert_focus_shows(&mut harness, "Hour 00");
}

#[test]
fn a_letter_goes_to_an_entry_out_of_view() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, 200.0, 1.0, || {
        let choices = || {
            ('A'..='Z')
                .map(|letter| format!("{letter} major"))
                .collect()
        };
        panel()
            .align_items(Align::Start)
            .child(dropdown(choices, RwSignal::new(0)).accessible_label("Hour"))
    });
    harness.frame();
    open(&mut harness);
    harness.press_key(Key::Character(String::from("w")));
    assert_focus_shows(&mut harness, "W major");
}

#[test]
fn the_scroll_bar_moves_the_list_and_keeps_it_open() {
    let mut harness = hours(400.0, 20.0, 60, 0);
    open(&mut harness);
    let shown = list(&mut harness);
    harness.click(Point {
        x: shown.x1 - 4.0,
        y: shown.y1 - 20.0,
    });
    harness.settle();
    let first = named(&mut harness, "Hour 00");
    assert!(first.y0 < shown.y0 - 100.0, "{first:?} in {shown:?}");
}

#[test]
fn the_page_stays_where_it_is_when_the_list_is_at_its_end() {
    let mut harness = hours(400.0, 20.0, 60, 0);
    open(&mut harness);
    let field = named(&mut harness, "Hour");
    let over = middle(list(&mut harness));
    harness.move_to(over);
    for _ in 0..40 {
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: 200.0 },
        });
        harness.frame();
    }
    let end = named(&mut harness, "Hour 59");
    assert!(end.y1 <= list(&mut harness).y1, "the wheel reached the end");
    assert_eq!(named(&mut harness, "Hour"), field);

    let mut at = over;
    harness.touch_down(1, at);
    for _ in 0..8 {
        at.y -= 20.0;
        harness.touch_move(1, at);
        harness.advance(Duration::from_millis(16));
    }
    harness.touch_up(1, at);
    for _ in 0..60 {
        harness.advance(Duration::from_millis(16));
    }
    assert_eq!(named(&mut harness, "Hour"), field, "a finger moves no page");
}

#[test]
fn a_finger_and_a_screen_reader_scroll_the_list() {
    let mut harness = hours(400.0, 20.0, 60, 0);
    open(&mut harness);
    let first = named(&mut harness, "Hour 00");
    let mut at = middle(list(&mut harness));
    harness.touch_down(1, at);
    for _ in 0..4 {
        at.y -= 20.0;
        harness.touch_move(1, at);
        harness.advance(Duration::from_millis(16));
    }
    let dragged = named(&mut harness, "Hour 00");
    assert!(dragged.y0 < first.y0 - 40.0, "{dragged:?}");
    harness.touch_up(1, at);
    harness.advance(Duration::from_millis(100));
    assert!(named(&mut harness, "Hour 00").y0 < dragged.y0, "it flings");
    harness.settle();

    let list = with_role(&mut harness, Role::ListBox).expect("the list shows");
    let before = named(&mut harness, "Hour 00").y0;
    assert!(harness.app().scroll(list.id, ScrollDirection::Down));
    harness.settle();
    assert!(named(&mut harness, "Hour 00").y0 < before - 100.0);
}

#[test]
fn a_keyboard_and_a_new_window_size_fit_an_open_list() {
    let mut harness = hours(600.0, 100.0, 60, 30);
    open(&mut harness);
    for keyboard in [100.0, 200.0, 250.0] {
        harness.app().set_insets(Edges::all(0.0), keyboard);
        harness.settle();
        let list = list(&mut harness);
        assert!(list.y1 <= 600.0 - keyboard, "{list:?} over {keyboard}");
        assert!(list.y1 >= 596.0 - keyboard, "{list:?} over {keyboard}");
        assert_focus_shows(&mut harness, "Hour 30");
        harness.assert_matches_full_repaint();
    }
    harness.app().set_insets(Edges::all(0.0), 0.0);
    harness.settle();
    assert!(list(&mut harness).y1 >= 596.0, "it grows again");

    harness.app().set_viewport(Size::new(600.0, WIDTH), 1.0);
    harness.settle();
    let turned = list(&mut harness);
    assert!(turned.y1 <= WIDTH && turned.y1 >= WIDTH - 4.0, "{turned:?}");
    assert_focus_shows(&mut harness, "Hour 30");
}

/// A way to close the open list.
type Close = fn(&mut Harness);

#[test]
fn a_list_without_room_beside_its_field_covers_it_and_closes_every_way() {
    let ways: [(&str, Close); 3] = [
        ("Escape", |harness| harness.press_key(Key::Escape)),
        ("back", |harness| assert!(harness.app().go_back())),
        ("a tap beside it", |harness| {
            let list = list(harness);
            let beside = Point {
                x: (list.x1 + WIDTH) * 0.5,
                y: middle(list).y,
            };
            harness.touch_down(1, beside);
            harness.touch_up(1, beside);
        }),
    ];
    for (way, close) in ways {
        let mut harness = hours(200.0, 80.0, 60, 0);
        open(&mut harness);
        let shown = list(&mut harness);
        assert!(shown.y0 <= 4.0 && shown.y1 >= 196.0, "{shown:?}");
        close(&mut harness);
        harness.settle();
        assert!(
            with_role(&mut harness, Role::ListBox).is_none(),
            "{way} closes it"
        );
    }
}

#[test]
fn a_list_that_scrolls_is_as_wide_as_one_that_fits() {
    let mut short = hours(600.0, 20.0, 5, 0);
    open(&mut short);
    let mut long = hours(600.0, 20.0, 60, 0);
    open(&mut long);
    assert_eq!(list(&mut short).width(), list(&mut long).width());
}

/// A window with an open menu of `count` entries, each with a submenu of some
/// parts.
fn tools(height: f32, count: usize) -> Harness {
    TextSystem::bundled_only().install();
    let parts = if count > 20 { count } else { 3 };
    let mut harness = Harness::new(500.0, height, 1.0, move || {
        panel()
            .align_items(Align::Start)
            .child(menu("Tools", move || {
                (0..count)
                    .map(|at| {
                        let more = move || -> Vec<MenuItem> {
                            (0..parts)
                                .map(|inner| menu_item(format!("Part {at}.{inner}"), || {}))
                                .collect()
                        };
                        submenu(format!("Tool {at}"), more)
                    })
                    .collect()
            }))
    });
    harness.frame();
    let title = named(&mut harness, "Tools");
    harness.click(middle(title));
    harness.settle();
    harness
}

#[test]
fn a_long_menu_scrolls_and_its_submenu_opens_beside_the_entry() {
    let mut harness = tools(400.0, 40);
    let menu = with_role(&mut harness, Role::Menu).expect("the menu shows");
    assert!(menu.bounds.y1 <= 400.0, "{:?}", menu.bounds);
    for _ in 0..25 {
        harness.press_key(Key::ArrowDown);
    }
    harness.settle();
    let entry = named(&mut harness, "Tool 25");
    assert!(entry.y0 >= menu.bounds.y0 && entry.y1 <= menu.bounds.y1);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    let first = named(&mut harness, "Part 25.0");
    let submenu = nodes(&mut harness)
        .into_iter()
        .rfind(|node| node.role == Role::Menu)
        .expect("the submenu shows")
        .bounds;
    assert!(first.x0 >= entry.x1 - 6.0, "{first:?} beside {entry:?}");
    assert!(submenu.y0 >= 0.0 && submenu.y1 <= 400.0, "{submenu:?}");
    harness.press_key(Key::End);
    harness.settle();
    let last = named(&mut harness, "Part 25.39");
    assert!(last.y1 <= submenu.y1, "{last:?} in {submenu:?}");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_submenu_stays_beside_an_entry_that_scrolls() {
    let mut harness = tools(300.0, 14);
    let entry = named(&mut harness, "Tool 6");
    harness.move_to(Point {
        x: middle(entry).x,
        y: entry.y0 + 2.0,
    });
    harness.settle();
    let before = named(&mut harness, "Part 6.0");
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 9.0 },
    });
    harness.settle();
    let moved = named(&mut harness, "Tool 6");
    assert_eq!(moved.y0, entry.y0 - 9.0);
    let after = named(&mut harness, "Part 6.0");
    assert_eq!(after.y0 - moved.y0, before.y0 - entry.y0);
}

/// A window of the height `height` under `style` with a dropdown for the hour
/// 20 from the top.
fn styled(height: f32, style: &'static str, picked: usize) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, height, 1.0, move || {
        let choices = || (0..60).map(|hour| format!("Hour {hour:02}")).collect();
        panel()
            .column()
            .align_items(Align::Start)
            .child(panel().height(px(20.0)).shrink(0.0))
            .child(dropdown(choices, RwSignal::new(picked)).accessible_label("Hour"))
    });
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", style));
    harness.frame();
    open(&mut harness);
    harness
}

#[test]
fn the_smaller_of_the_room_and_a_limit_in_pixels_counts() {
    let limit = "listbox { max-height: 320px; }";
    let mut small = styled(300.0, limit, 0);
    let shown = list(&mut small);
    assert!(shown.y0 >= named(&mut small, "Hour").y1, "{shown:?}");
    assert!(shown.y1 <= 300.0 && shown.y1 >= 296.0, "{shown:?}");
    small.press_key(Key::End);
    assert_focus_shows(&mut small, "Hour 59");

    assert_eq!(list(&mut styled(600.0, limit, 0)).height(), 320.0);
}

#[test]
fn a_tall_picked_entry_shows_whole() {
    let mut harness = styled(200.0, "option { height: 100px; }", 30);
    assert_focus_shows(&mut harness, "Hour 30");
    let (list, entry) = (list(&mut harness), named(&mut harness, "Hour 30"));
    let off = middle(entry).y - middle(list).y;
    assert!(off.abs() <= 1.0, "{entry:?} in {list:?}");
}

#[test]
fn a_submenu_closes_when_its_entry_scrolls_out_of_sight() {
    let mut harness = tools(300.0, 14);
    let menu = with_role(&mut harness, Role::Menu).expect("the menu shows");
    let entry = named(&mut harness, "Tool 1");
    harness.move_to(middle(entry));
    harness.settle();
    harness.move_to(Point {
        x: menu.bounds.x1 - 4.0,
        y: menu.bounds.y1 - 40.0,
    });
    harness.settle();
    let mut wheel = |down: f32| {
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: down },
        });
        harness.settle();
        nodes(&mut harness)
    };
    let shows = |nodes: &[SemanticsNode], name: &str| {
        nodes.iter().any(|node| node.label.as_deref() == Some(name))
    };
    let first = wheel(entry.y1 - menu.bounds.y0 - 4.0);
    assert!(shows(&first, "Part 1.0"), "a part of the entry shows");
    let then = wheel(10.0);
    assert!(!shows(&then, "Part 1.0"), "the entry is gone");
    let top = then
        .iter()
        .find(|node| node.label.as_deref() == Some("Tool 1"))
        .expect("the menu stays open")
        .bounds;
    assert!(top.y1 <= menu.bounds.y0, "the menu stays where it is");
}

#[test]
fn a_page_counts_what_the_keyboard_leaves_of_the_view() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WIDTH, 400.0, 1.0, || {
        scroll(column().children((0..60).map(|row| {
            let entry = panel()
                .height(px(20.0))
                .shrink(0.0)
                .role(Role::ListBoxOption)
                .accessible_label(format!("Row {row}"))
                .focusable();
            if row == 0 { entry.autofocus() } else { entry }
        })))
        .height(px(400.0))
        .navigate_with_arrows(Direction::Column)
    });
    harness.app().set_insets(Edges::all(0.0), 200.0);
    harness.settle();
    harness.press_key(Key::PageDown);
    harness.settle();
    let entry = focused(&mut harness).expect("a row has the focus");
    assert_eq!(entry.label.as_deref(), Some("Row 9"));
}
