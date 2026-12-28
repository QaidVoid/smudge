//! Fields that filter the list they pick from, by keyboard, pointer and touch.

use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{ComboboxExt, autocomplete, button, combobox};

const CITIES: [&str; 5] = ["Kathmandu", "Lisbon", "Osaka", "Oslo", "Los Angeles"];

fn cities() -> Vec<String> {
    CITIES.map(String::from).to_vec()
}

fn with_role(harness: &mut Harness, role: Role) -> Option<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().find(|node| node.role == role)
}

fn field(harness: &mut Harness) -> SemanticsNode {
    with_role(harness, Role::ComboBox).expect("the field shows")
}

fn text(harness: &mut Harness) -> String {
    field(harness).value.unwrap_or_default()
}

/// Returns the names of the options that show.
fn options(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .into_iter()
        .filter(|node| node.role == Role::ListBoxOption)
        .filter_map(|node| node.label)
        .collect()
}

/// Returns the name of the option that the keys act on.
fn active(harness: &mut Harness) -> Option<String> {
    let id = harness.app().active_descendant()?;
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().find(|node| node.id == id)?.label
}

fn center(node: &SemanticsNode) -> Point {
    Point {
        x: (node.bounds.x0 + node.bounds.x1) / 2.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

fn option(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    nodes
        .into_iter()
        .find(|node| node.role == Role::ListBoxOption && node.label.as_deref() == Some(name))
        .expect("the option shows")
}

fn press(harness: &mut Harness, key: Key) {
    harness.press_key(key);
    harness.settle();
}

fn write(harness: &mut Harness, text: &str) {
    harness.type_text(text);
    harness.settle();
}

/// A window with a combobox over the cities and a button below it.
fn scene(selected: &RwSignal<Option<usize>>, direction: WritingDirection) -> Harness {
    TextSystem::bundled_only().install();
    let selected = selected.clone();
    let mut harness = Harness::new(300.0, 400.0, 1.0, move || {
        panel()
            .column()
            .writing_direction(direction)
            .padding(px(10.0))
            .align_items(Align::Start)
            .child(
                combobox(cities, selected)
                    .accessible_label("City")
                    .width(px(200.0)),
            )
            .child(button("After"))
    });
    harness.settle();
    harness
}

fn picker(selected: &RwSignal<Option<usize>>) -> Harness {
    let mut harness = scene(selected, WritingDirection::LeftToRight);
    press(&mut harness, Key::Tab);
    harness
}

#[test]
fn typing_filters_the_list_and_enter_picks_the_best_match() {
    let selected = RwSignal::new(None);
    let mut harness = picker(&selected);
    assert_eq!(field(&mut harness).expanded, Some(false));
    assert_eq!(harness.app().active_descendant(), None);

    write(&mut harness, "os");
    assert_eq!(field(&mut harness).expanded, Some(true));
    assert_eq!(options(&mut harness)[..2], ["Oslo", "Osaka"]);
    assert_eq!(active(&mut harness).as_deref(), Some("Oslo"));

    press(&mut harness, Key::Enter);
    assert_eq!(selected.get(), Some(3));
    assert_eq!(text(&mut harness), "Oslo");
    assert_eq!(field(&mut harness).expanded, Some(false));
    assert!(with_role(&mut harness, Role::ListBox).is_none());
    assert!(field(&mut harness).focused, "the field keeps the focus");
}

#[test]
fn down_opens_the_whole_list_on_the_picked_option_and_the_arrows_go_around() {
    let selected = RwSignal::new(Some(3));
    let mut harness = picker(&selected);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(options(&mut harness), CITIES);
    assert_eq!(active(&mut harness).as_deref(), Some("Oslo"));
    assert_eq!(option(&mut harness, "Oslo").selected, Some(true));

    press(&mut harness, Key::ArrowDown);
    assert_eq!(active(&mut harness).as_deref(), Some("Los Angeles"));
    press(&mut harness, Key::ArrowDown);
    assert_eq!(active(&mut harness).as_deref(), Some("Kathmandu"));
    press(&mut harness, Key::ArrowUp);
    assert_eq!(active(&mut harness).as_deref(), Some("Los Angeles"));
    assert_eq!(selected.get(), Some(3), "nothing is picked yet");
}

#[test]
fn a_held_arrow_stops_at_the_end_of_the_list() {
    let mut harness = picker(&RwSignal::new(Some(3)));
    press(&mut harness, Key::ArrowDown);
    for _ in 0..4 {
        harness.event(InputEvent::Key(KeyEvent {
            key: Key::ArrowDown,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::default(),
            text: None,
        }));
        harness.settle();
    }
    assert_eq!(active(&mut harness).as_deref(), Some("Los Angeles"));
}

#[test]
fn the_list_shows_its_options_in_the_frame_it_opens() {
    let mut harness = picker(&RwSignal::new(Some(3)));
    harness.press_key(Key::ArrowDown);
    harness.frame();
    assert_eq!(options(&mut harness), CITIES);
    let list = with_role(&mut harness, Role::ListBox)
        .expect("it opens")
        .bounds;
    harness.settle();
    let settled = with_role(&mut harness, Role::ListBox).expect("it stays");
    let grown = settled.bounds.height() - list.height();
    assert!(grown.abs() <= 2.0, "the list jumps by {grown}");
}

#[test]
fn typing_after_the_list_opened_replaces_the_text() {
    let selected = RwSignal::new(Some(3));
    let mut harness = picker(&selected);
    press(&mut harness, Key::ArrowDown);
    write(&mut harness, "li");
    assert_eq!(text(&mut harness), "li");
    assert_eq!(active(&mut harness).as_deref(), Some("Lisbon"));
}

#[test]
fn escape_closes_the_list_and_restores_the_picked_option() {
    let selected = RwSignal::new(Some(1));
    let mut harness = picker(&selected);
    press(&mut harness, Key::ArrowDown);
    write(&mut harness, "osa");
    press(&mut harness, Key::Escape);
    assert_eq!(field(&mut harness).expanded, Some(false));
    assert_eq!(text(&mut harness), "Lisbon");
    assert_eq!(selected.get(), Some(1));
}

#[test]
fn leaving_picks_a_spelled_option_clears_an_empty_field_and_reverts_the_rest() {
    let leave = |start: Option<usize>, typed: &str| {
        let selected = RwSignal::new(start);
        let mut harness = picker(&selected);
        harness.press_key_with(
            Key::Character("a".into()),
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
        );
        if typed.is_empty() {
            press(&mut harness, Key::Backspace);
        } else {
            write(&mut harness, typed);
        }
        press(&mut harness, Key::Tab);
        assert!(with_role(&mut harness, Role::ListBox).is_none());
        (selected.get(), text(&mut harness))
    };
    assert_eq!(leave(Some(1), "OSAKA"), (Some(2), "Osaka".into()));
    assert_eq!(leave(Some(1), ""), (None, String::new()));
    assert_eq!(leave(Some(1), "osa"), (Some(1), "Lisbon".into()));
}

#[test]
fn a_query_without_a_match_says_so_and_enter_picks_nothing() {
    let selected = RwSignal::new(None);
    let mut harness = picker(&selected);
    write(&mut harness, "zz");
    assert!(options(&mut harness).is_empty());
    let nodes = harness.app().semantics_nodes();
    assert!(
        nodes
            .iter()
            .any(|node| node.value.as_deref() == Some("No matches"))
    );
    press(&mut harness, Key::Enter);
    assert_eq!(selected.get(), None);
    assert_eq!(field(&mut harness).expanded, Some(true));
}

#[test]
fn a_press_on_the_field_opens_and_one_on_an_option_picks() {
    let selected = RwSignal::new(None);
    let mut harness = scene(&selected, WritingDirection::LeftToRight);
    let at = center(&field(&mut harness));
    harness.click(at);
    harness.settle();
    let at = center(&option(&mut harness, "Osaka"));
    harness.click(at);
    harness.settle();
    assert_eq!(selected.get(), Some(2));
    assert_eq!(text(&mut harness), "Osaka");
    assert!(field(&mut harness).focused);
    assert_eq!(field(&mut harness).expanded, Some(false));
}

#[test]
fn a_touch_opens_the_list_and_picks() {
    let selected = RwSignal::new(None);
    let mut harness = scene(&selected, WritingDirection::LeftToRight);
    let tap = |harness: &mut Harness, at| {
        harness.touch_down(1, at);
        harness.touch_up(1, at);
        harness.settle();
    };
    let at = center(&field(&mut harness));
    tap(&mut harness, at);
    let at = center(&option(&mut harness, "Lisbon"));
    tap(&mut harness, at);
    assert_eq!(selected.get(), Some(1));
}

#[test]
fn the_button_at_the_inline_end_toggles_the_list() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let selected = RwSignal::new(None);
        let mut harness = scene(&selected, direction);
        let bounds = field(&mut harness).bounds;
        let at = Point {
            x: match direction {
                WritingDirection::LeftToRight => bounds.x1 - 10.0,
                WritingDirection::RightToLeft => bounds.x0 + 10.0,
            },
            y: (bounds.y0 + bounds.y1) / 2.0,
        };
        harness.click(at);
        harness.settle();
        assert_eq!(field(&mut harness).expanded, Some(true), "{direction:?}");
        harness.click(at);
        harness.settle();
        assert_eq!(field(&mut harness).expanded, Some(false), "{direction:?}");
    }
}

#[test]
fn the_pointer_moves_the_highlight_only_when_it_moves() {
    let selected = RwSignal::new(None);
    let mut harness = picker(&selected);
    press(&mut harness, Key::ArrowDown);
    let at = center(&option(&mut harness, "Osaka"));
    harness.move_to(at);
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("Osaka"));
    press(&mut harness, Key::ArrowDown);
    harness.settle();
    assert_eq!(active(&mut harness).as_deref(), Some("Oslo"));
}

#[test]
fn options_that_arrive_late_show_in_the_open_list() {
    TextSystem::bundled_only().install();
    let loaded = RwSignal::new(Vec::<String>::new());
    let (options_of, selected) = (loaded.clone(), RwSignal::new(Some(1)));
    let picked = selected.clone();
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        panel()
            .align_items(Align::Start)
            .child(combobox(move || options_of.get(), picked))
    });
    press(&mut harness, Key::Tab);
    assert_eq!(text(&mut harness), "");
    press(&mut harness, Key::ArrowDown);
    loaded.set(cities());
    harness.settle();
    assert_eq!(text(&mut harness), "Lisbon");
    assert_eq!(options(&mut harness), CITIES);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_long_list_mounts_only_what_shows_and_follows_the_highlight() {
    TextSystem::bundled_only().install();
    let selected = RwSignal::new(None);
    let picked = selected.clone();
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        let many = || (0..5000).map(|at| format!("Entry {at}")).collect();
        panel()
            .align_items(Align::Start)
            .child(combobox(many, picked))
    });
    press(&mut harness, Key::Tab);
    press(&mut harness, Key::ArrowDown);
    assert!(options(&mut harness).len() < 60);
    press(&mut harness, Key::ArrowUp);
    assert_eq!(active(&mut harness).as_deref(), Some("Entry 4999"));
    let list = with_role(&mut harness, Role::ListBox).expect("open").bounds;
    let last = option(&mut harness, "Entry 4999").bounds;
    assert!(
        last.y0 >= list.y0 && last.y1 <= list.y1,
        "{last:?} {list:?}"
    );
    press(&mut harness, Key::PageUp);
    assert_ne!(active(&mut harness).as_deref(), Some("Entry 4998"));
    press(&mut harness, Key::Enter);
    assert!(selected.get().is_some_and(|at| at < 4998));
}

/// A window with an autocomplete field that has the focus.
fn suggesting(text: &RwSignal<String>) -> Harness {
    TextSystem::bundled_only().install();
    let text = text.clone();
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        panel()
            .align_items(Align::Start)
            .child(autocomplete(cities, text))
    });
    press(&mut harness, Key::Tab);
    harness
}

#[test]
fn an_autocomplete_field_keeps_any_text_and_highlights_nothing_by_itself() {
    let value = RwSignal::new(String::new());
    let mut harness = suggesting(&value);
    write(&mut harness, "os");
    assert_eq!(field(&mut harness).expanded, Some(true));
    assert_eq!(active(&mut harness), None);
    press(&mut harness, Key::Enter);
    assert_eq!(value.get(), "os");
    assert_eq!(field(&mut harness).expanded, Some(false));

    write(&mut harness, "zz");
    assert_eq!(field(&mut harness).expanded, Some(false), "nothing matches");
    press(&mut harness, Key::Tab);
    assert_eq!(value.get(), "oszz");
}

#[test]
fn a_highlighted_suggestion_replaces_the_text() {
    let value = RwSignal::new(String::new());
    let mut harness = suggesting(&value);
    write(&mut harness, "li");
    press(&mut harness, Key::ArrowDown);
    assert_eq!(active(&mut harness).as_deref(), Some("Lisbon"));
    press(&mut harness, Key::Enter);
    assert_eq!(value.get(), "Lisbon");
    assert_eq!(field(&mut harness).expanded, Some(false));
}

#[test]
fn a_list_without_a_match_shows_and_speaks_the_text_of_the_app() {
    TextSystem::bundled_only().install();
    let none = RwSignal::new("Keine Treffer".to_owned());
    let text = none.clone();
    let mut harness = Harness::new(300.0, 300.0, 1.0, move || {
        let field = combobox(cities, RwSignal::new(None));
        panel()
            .align_items(Align::Start)
            .child(field.empty_text(move || text.get()))
    });
    press(&mut harness, Key::Tab);
    write(&mut harness, "zz");
    let heard = |harness: &mut Harness| -> Vec<String> {
        let changes = harness.app().take_a11y_changes();
        let spoken = changes.announcements.into_iter();
        spoken.map(|spoken| spoken.message).collect()
    };
    let shows = |harness: &mut Harness, text: &str| {
        let nodes = harness.app().semantics_nodes();
        nodes.iter().any(|node| node.value.as_deref() == Some(text))
    };
    assert_eq!(heard(&mut harness), ["Keine Treffer"]);
    assert!(shows(&mut harness, "Keine Treffer"));

    none.set("Rien".to_owned());
    harness.settle();
    assert_eq!(heard(&mut harness), ["Rien"]);
    assert!(shows(&mut harness, "Rien"));
}
