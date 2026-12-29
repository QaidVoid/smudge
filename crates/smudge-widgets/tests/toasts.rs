//! Toasts, driven by the harness clock.

use smudge_core::theme::ColorScheme;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Placement;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::Key;
use smudge_core::reactive::RwSignal;
use smudge_core::semantics::{Politeness, Role};
use smudge_core::theme::{ColorToken, Theme};
use smudge_test::Harness;
use smudge_text::{TextSystem, text_input};
use smudge_widgets::{MAX_TOASTS, Toast, ToastKind, Toasts, column, toast_host, toast_host_at};

/// A window of 400 by 300 with a field that holds the focus and the toast
/// host, and the handle that shows toasts in it.
fn scene() -> (Harness, Toasts) {
    scene_with(Toasts::new())
}

/// The scene of [`scene`] around the handle `toasts`.
fn scene_with(toasts: Toasts) -> (Harness, Toasts) {
    TextSystem::bundled_only().install();
    let host = toasts.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        column()
            .child(
                text_input(RwSignal::new(String::new()))
                    .accessible_label("Name")
                    .autofocus(),
            )
            .child(toast_host(&host))
    });
    harness.settle();
    (harness, toasts)
}

/// The messages of the toasts that show, top to bottom.
fn shown(harness: &mut Harness) -> Vec<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .filter(|value| value.starts_with("Toast"))
        .collect()
}

/// Lets `millis` of the harness clock pass, a frame at a time.
fn wait(harness: &mut Harness, millis: u64) {
    harness.advance(Duration::from_millis(millis));
    harness.settle();
}

#[test]
fn a_toast_leaves_after_its_duration_and_not_before() {
    let (mut harness, toasts) = scene();
    toasts.show("Toast saved");
    harness.settle();
    assert_eq!(shown(&mut harness), ["Toast saved"]);

    wait(&mut harness, 3_900);
    assert_eq!(
        shown(&mut harness),
        ["Toast saved"],
        "still there before four seconds"
    );
    wait(&mut harness, 200);
    assert!(shown(&mut harness).is_empty(), "gone after them");

    toasts.show_for("Toast brief", Duration::from_millis(500));
    harness.settle();
    wait(&mut harness, 600);
    assert!(
        shown(&mut harness).is_empty(),
        "a toast of its own duration leaves after it"
    );
}

#[test]
fn the_pointer_over_a_toast_pauses_it_until_it_leaves() {
    let (mut harness, toasts) = scene();
    toasts.show("Toast paused");
    harness.settle();
    wait(&mut harness, 2_000);

    let toast = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Toast paused"))
        .expect("the toast shows")
        .bounds;
    harness.move_to(Point {
        x: (toast.x0 + toast.x1) / 2.0,
        y: (toast.y0 + toast.y1) / 2.0,
    });
    harness.settle();
    wait(&mut harness, 5_000);
    assert_eq!(
        shown(&mut harness),
        ["Toast paused"],
        "the pointer holds it"
    );

    harness.move_to(Point { x: 10.0, y: 10.0 });
    harness.settle();
    wait(&mut harness, 1_900);
    assert_eq!(
        shown(&mut harness),
        ["Toast paused"],
        "the two seconds it had left run on"
    );
    wait(&mut harness, 200);
    assert!(shown(&mut harness).is_empty());
}

#[test]
fn a_press_closes_a_toast_and_a_fifth_closes_the_oldest() {
    let (mut harness, toasts) = scene();
    for index in 0..=MAX_TOASTS {
        toasts.show(format!("Toast {index}"));
    }
    harness.settle();
    assert_eq!(
        shown(&mut harness),
        ["Toast 1", "Toast 2", "Toast 3", "Toast 4"],
        "the newest at the bottom, the oldest gone"
    );

    let newest = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Toast 4"))
        .expect("the newest shows")
        .bounds;
    assert!(
        newest.x0 > 200.0 && newest.y1 > 250.0,
        "in the bottom right corner: {newest:?}"
    );
    harness.click(Point {
        x: (newest.x0 + newest.x1) / 2.0,
        y: (newest.y0 + newest.y1) / 2.0,
    });
    harness.settle();
    assert_eq!(shown(&mut harness), ["Toast 1", "Toast 2", "Toast 3"]);
    harness.assert_matches_full_repaint();
}

/// The opaque `color` as the surface stores it.
fn rgba(color: Color) -> Option<[u8; 4]> {
    Some([color.r, color.g, color.b, color.a])
}

/// The four kinds with the tokens of their cards and their messages.
const KINDS: [(ToastKind, ColorToken, ColorToken, &str); 4] = [
    (
        ToastKind::Success,
        ColorToken::SUCCESS,
        ColorToken::SUCCESS_SURFACE,
        "Toast success",
    ),
    (
        ToastKind::Info,
        ColorToken::INFO,
        ColorToken::INFO_SURFACE,
        "Toast info",
    ),
    (
        ToastKind::Warning,
        ColorToken::WARNING,
        ColorToken::WARNING_SURFACE,
        "Toast warning",
    ),
    (
        ToastKind::Error,
        ColorToken::ERROR,
        ColorToken::ERROR_SURFACE,
        "Toast error",
    ),
];

/// Shows one toast of each kind and returns, for each, a pixel on the top
/// border of its card and one inside it, to the right of its text.
fn kind_pixels(harness: &mut Harness, toasts: &Toasts) -> [(Point, Point); 4] {
    for (kind, _, _, message) in KINDS {
        toasts.show_kind(kind, message);
    }
    harness.settle();
    let mut pixels = [(Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 0.0 }); 4];
    for (slot, (_, _, _, message)) in KINDS.iter().enumerate() {
        let label = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some(*message))
            .expect("the toast shows")
            .bounds;
        // The card has a 10 px padding and a 1 px border above its text, and
        // a 14 px padding to the right of it.
        pixels[slot] = (
            Point {
                x: (label.x0 + label.x1) / 2.0,
                y: label.y0 - 11.0,
            },
            Point {
                x: label.x1 + 6.0,
                y: (label.y0 + label.y1) / 2.0,
            },
        );
    }
    pixels
}

/// Reads the border and background pixels of the four toasts, top to bottom.
fn read(harness: &Harness, pixels: &[(Point, Point); 4]) -> Vec<[Option<[u8; 4]>; 2]> {
    pixels
        .iter()
        .map(|(border, background)| {
            let at = |point: &Point| harness.pixel(point.x.floor() as u32, point.y.floor() as u32);
            [at(border), at(background)]
        })
        .collect()
}

#[test]
fn a_toast_of_a_kind_draws_in_the_kind_colors() {
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        let (mut harness, toasts) = scene();
        harness.app().set_color_scheme(Some(scheme));
        harness.settle();
        let pixels = kind_pixels(&mut harness, &toasts);
        let read = read(&harness, &pixels);

        for (((kind, border, background, _), pixel), (sampled, _)) in
            KINDS.iter().zip(&read).zip(&pixels)
        {
            assert_eq!(
                pixel[0],
                rgba(theme.color(*border)),
                "the {kind:?} border, sampled at {sampled:?}"
            );
            assert_eq!(
                pixel[1],
                rgba(theme.color(*background)),
                "the {kind:?} background, sampled at {sampled:?}"
            );
        }

        let borders: Vec<_> = read.iter().map(|pixel| pixel[0]).collect();
        let backgrounds: Vec<_> = read.iter().map(|pixel| pixel[1]).collect();
        for (index, kind) in KINDS.iter().enumerate() {
            assert_ne!(
                borders[index],
                rgba(theme.color(ColorToken::BORDER)),
                "the {kind:?} border is not the plain border"
            );
            assert_ne!(
                backgrounds[index],
                rgba(theme.color(ColorToken::SURFACE)),
                "the {kind:?} background is not the plain surface"
            );
            for other in 0..index {
                assert_ne!(
                    borders[index], borders[other],
                    "the {kind:?} border differs from the {:?} border",
                    KINDS[other].0
                );
                assert_ne!(
                    backgrounds[index], backgrounds[other],
                    "the {kind:?} background differs from the {:?} background",
                    KINDS[other].0
                );
            }
        }
    }
}

#[test]
fn a_toast_with_no_kind_keeps_its_look() {
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        let (mut harness, toasts) = scene();
        harness.app().set_color_scheme(Some(scheme));
        harness.settle();
        toasts.show("Toast plain");
        harness.settle();
        let label = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some("Toast plain"))
            .expect("the toast shows")
            .bounds;
        let (x, y) = ((label.x0 + label.x1) / 2.0, label.y0 - 11.0);
        assert_eq!(
            harness.pixel(x as u32, y as u32),
            rgba(theme.color(ColorToken::BORDER))
        );
        let (x, y) = (label.x1 + 6.0, (label.y0 + label.y1) / 2.0);
        assert_eq!(
            harness.pixel(x as u32, y as u32),
            rgba(theme.color(ColorToken::SURFACE))
        );
    }
}

#[test]
fn a_kinds_colors_follow_a_theme_switch() {
    let (mut harness, toasts) = scene();
    let pixels = kind_pixels(&mut harness, &toasts);
    assert_eq!(
        read(&harness, &pixels)[0][0],
        rgba(Theme::light().color(ColorToken::SUCCESS))
    );

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    harness.settle();

    let read = read(&harness, &pixels);
    for (((_, border, background, _), pixel), (sampled, _)) in KINDS.iter().zip(&read).zip(&pixels)
    {
        let theme = Theme::dark();
        assert_eq!(pixel[0], rgba(theme.color(*border)), "at {sampled:?}");
        assert_eq!(pixel[1], rgba(theme.color(*background)), "at {sampled:?}");
    }
    assert_eq!(
        shown(&mut harness),
        [
            "Toast success",
            "Toast info",
            "Toast warning",
            "Toast error"
        ],
        "no new toast was shown"
    );
}

#[test]
fn an_error_is_announced_at_once_and_the_other_kinds_politely() {
    let (mut harness, toasts) = scene();
    harness.app().take_a11y_changes();

    for (kind, _, _, message) in KINDS {
        toasts.show_kind(kind, message);
    }
    harness.settle();
    wait(&mut harness, 100);

    let spoken: Vec<(String, Politeness)> = harness
        .app()
        .take_a11y_changes()
        .announcements
        .into_iter()
        .map(|announcement| (announcement.message, announcement.politeness))
        .collect();
    assert_eq!(
        spoken,
        [
            (String::from("Toast success"), Politeness::Polite),
            (String::from("Toast info"), Politeness::Polite),
            (String::from("Toast warning"), Politeness::Polite),
            (String::from("Toast error"), Politeness::Assertive),
        ]
    );
}

#[test]
fn show_kind_for_leaves_after_its_time() {
    let (mut harness, toasts) = scene();
    toasts.show_kind_for(
        ToastKind::Warning,
        "Toast brief",
        Duration::from_millis(500),
    );
    harness.settle();
    wait(&mut harness, 400);
    assert_eq!(
        shown(&mut harness),
        ["Toast brief"],
        "still there at 400 ms"
    );
    wait(&mut harness, 200);
    assert!(
        shown(&mut harness).is_empty(),
        "gone after its own duration"
    );
}

#[test]
fn each_toast_is_announced_once_and_none_takes_the_focus() {
    let (mut harness, toasts) = scene();
    harness.app().take_a11y_changes();
    let focused = |harness: &mut Harness| {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.focused)
            .and_then(|node| node.label)
    };
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));

    toasts.show("Toast one");
    toasts.show_urgent("Toast two");
    harness.settle();
    wait(&mut harness, 100);

    let spoken: Vec<(String, Politeness)> = harness
        .app()
        .take_a11y_changes()
        .announcements
        .into_iter()
        .map(|announcement| (announcement.message, announcement.politeness))
        .collect();
    assert_eq!(
        spoken,
        [
            (String::from("Toast one"), Politeness::Polite),
            (String::from("Toast two"), Politeness::Assertive),
        ]
    );
    assert_eq!(
        focused(&mut harness).as_deref(),
        Some("Name"),
        "the field keeps the focus"
    );
}

/// A toast that says `message` and whose `label` action counts its presses.
fn with_action(message: &str, label: &str) -> (Toast, Rc<Cell<u32>>) {
    let presses = Rc::new(Cell::new(0));
    let count = Rc::clone(&presses);
    let toast = Toast::new(message).action(label, move || count.set(count.get() + 1));
    (toast, presses)
}

/// The bounds of the node labeled or valued `name`.
fn bounds_of(harness: &mut Harness, name: &str) -> Rect {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.label.as_deref() == Some(name) || node.value.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} shows"))
        .bounds
}

/// Clicks the middle of `bounds`.
fn click_in(harness: &mut Harness, bounds: Rect) {
    harness.click(Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    });
    harness.settle();
}

/// The label of the node that holds the focus.
fn focused(harness: &mut Harness) -> Option<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.focused)
        .and_then(|node| node.label)
}

#[test]
fn pressing_the_action_runs_it_once_and_closes_the_toast() {
    let (mut harness, toasts) = scene();
    let (toast, presses) = with_action("Toast deleted", "Undo");
    toasts.show_toast(toast);
    harness.settle();
    let undo = bounds_of(&mut harness, "Undo");
    click_in(&mut harness, undo);
    assert_eq!(presses.get(), 1);
    assert!(shown(&mut harness).is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn pressing_the_card_closes_the_toast_without_running_the_action() {
    let (mut harness, toasts) = scene();
    let (toast, presses) = with_action("Toast deleted", "Undo");
    toasts.show_toast(toast);
    harness.settle();
    let message = bounds_of(&mut harness, "Toast deleted");
    click_in(&mut harness, message);
    assert_eq!(presses.get(), 0);
    assert!(shown(&mut harness).is_empty());
}

#[test]
fn tab_reaches_the_actions_oldest_first_and_escape_gives_the_focus_back() {
    let (mut harness, toasts) = scene();
    toasts.show("Toast plain");
    let (first, _) = with_action("Toast first", "Undo first");
    let (second, _) = with_action("Toast second", "Undo second");
    toasts.show_toast(first);
    toasts.show_toast(second);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Undo first"));
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Undo second"));

    harness.press_key(Key::Escape);
    harness.settle();
    assert_eq!(shown(&mut harness), ["Toast plain", "Toast first"]);
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
}

#[test]
fn the_focus_goes_back_when_the_action_closes_the_toast() {
    let (mut harness, toasts) = scene();
    let (toast, presses) = with_action("Toast deleted", "Undo");
    toasts.show_toast(toast);
    harness.settle();
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Undo"));

    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!(presses.get(), 1);
    assert!(shown(&mut harness).is_empty());
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
}

#[test]
fn the_focus_on_the_action_pauses_the_toast_until_it_leaves() {
    let (mut harness, toasts) = scene();
    let (toast, _) = with_action("Toast held", "Undo");
    toasts.show_toast(toast.duration(Duration::from_millis(1_000)));
    harness.settle();
    wait(&mut harness, 400);
    harness.press_key(Key::Tab);
    harness.settle();
    wait(&mut harness, 3_000);
    assert_eq!(shown(&mut harness), ["Toast held"], "the focus holds it");

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
    wait(&mut harness, 500);
    assert_eq!(
        shown(&mut harness),
        ["Toast held"],
        "the 600 ms it had left run on"
    );
    wait(&mut harness, 200);
    assert!(shown(&mut harness).is_empty());
}

#[test]
fn a_toast_with_an_action_shows_for_ten_seconds() {
    let (mut harness, toasts) = scene();
    let (toast, _) = with_action("Toast deleted", "Undo");
    toasts.show_toast(toast);
    harness.settle();
    wait(&mut harness, 9_900);
    assert_eq!(shown(&mut harness), ["Toast deleted"]);
    wait(&mut harness, 200);
    assert!(shown(&mut harness).is_empty());
}

#[test]
fn a_limit_sets_how_many_toasts_stack_and_zero_keeps_one() {
    let (mut harness, toasts) = scene_with(Toasts::with_limit(5));
    for index in 0..7 {
        toasts.show(format!("Toast {index}"));
    }
    harness.settle();
    assert_eq!(
        shown(&mut harness),
        ["Toast 2", "Toast 3", "Toast 4", "Toast 5", "Toast 6"]
    );

    let (mut harness, toasts) = scene_with(Toasts::with_limit(0));
    toasts.show("Toast 0");
    toasts.show("Toast 1");
    harness.settle();
    assert_eq!(shown(&mut harness), ["Toast 1"]);
}

/// A counter and a handler that increments it.
fn counter() -> (Rc<Cell<u32>>, impl FnMut() + 'static) {
    let count = Rc::new(Cell::new(0));
    let bump = Rc::clone(&count);
    (count, move || bump.set(bump.get() + 1))
}

#[test]
fn a_card_with_on_press_runs_it_on_a_press_or_enter_and_closes() {
    let (mut harness, toasts) = scene();
    let (presses, on_press) = counter();
    toasts.show_toast(Toast::new("Toast finished").on_press(on_press));
    harness.settle();
    let card = bounds_of(&mut harness, "Toast finished");
    click_in(&mut harness, card);
    assert_eq!(presses.get(), 1);
    assert!(shown(&mut harness).is_empty());

    let (presses, on_press) = counter();
    toasts.show_toast(Toast::new("Toast finished").on_press(on_press));
    harness.settle();
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Toast finished"));
    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!(presses.get(), 1);
    assert!(shown(&mut harness).is_empty());
    assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
}

#[test]
fn a_toast_that_stays_closes_with_the_keyboard_and_gives_the_focus_back() {
    for key in [Key::Enter, Key::Space, Key::Escape] {
        let (mut harness, toasts) = scene();
        toasts.show_for("Toast stays", Duration::MAX);
        harness.settle();
        assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
        harness.press_key(Key::Tab);
        harness.settle();
        assert_eq!(focused(&mut harness).as_deref(), Some("Toast stays"));
        harness.press_key(key.clone());
        harness.settle();
        assert!(shown(&mut harness).is_empty(), "{key:?}");
        assert_eq!(focused(&mut harness).as_deref(), Some("Name"));
    }
}

#[test]
fn assistive_technology_closes_a_toast_that_stays() {
    let (mut harness, toasts) = scene();
    toasts.show("Toast leaves");
    toasts.show_for("Toast stays", Duration::MAX);
    harness.settle();
    let nodes = harness.app().semantics_nodes();
    let mut buttons = nodes.iter().filter(|node| {
        node.role == Role::Button
            && node
                .label
                .as_deref()
                .is_some_and(|l| l.starts_with("Toast"))
    });
    let card = buttons.next().expect("the toast that stays is a button");
    assert!(buttons.next().is_none(), "one that leaves is none");
    assert_eq!(card.label.as_deref(), Some("Toast stays"));
    let id = card.id;
    assert!(harness.app().press(id));
    harness.settle();
    assert_eq!(shown(&mut harness), ["Toast leaves"]);
}

#[test]
fn the_action_never_runs_the_cards_on_press() {
    let (mut harness, toasts) = scene();
    let (presses, on_press) = counter();
    let (acted, action) = counter();
    toasts.show_toast(
        Toast::new("Toast finished")
            .on_press(on_press)
            .action("Undo", action),
    );
    harness.settle();
    let undo = bounds_of(&mut harness, "Undo");
    click_in(&mut harness, undo);
    assert_eq!((acted.get(), presses.get()), (1, 0));
    assert!(shown(&mut harness).is_empty());

    let (presses, on_press) = counter();
    let (acted, action) = counter();
    toasts.show_toast(
        Toast::new("Toast finished")
            .on_press(on_press)
            .action("Undo", action),
    );
    harness.settle();
    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(&mut harness).as_deref(), Some("Undo"));
    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!((acted.get(), presses.get()), (1, 0));
}

#[test]
fn a_top_right_host_stacks_the_newest_toast_at_the_top() {
    TextSystem::bundled_only().install();
    let toasts = Toasts::new();
    let host = toasts.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        column().child(toast_host_at(&host, Placement::TopRight))
    });
    harness.settle();
    toasts.show("Toast old");
    toasts.show("Toast new");
    harness.settle();
    let (old, new) = (
        bounds_of(&mut harness, "Toast old"),
        bounds_of(&mut harness, "Toast new"),
    );
    assert!(new.y1 <= old.y0, "the newest above: {new:?} {old:?}");
    assert!(new.y0 < 50.0 && new.x0 > 200.0, "at the top right: {new:?}");
    assert!(old.x0 > 200.0, "on the right: {old:?}");
}

#[test]
fn a_physical_toast_corner_keeps_unequal_width_cards_aligned_after_a_direction_change() {
    use smudge_core::semantics::Role;
    use smudge_core::style::WritingDirection;

    let (mut harness, toasts) = scene();
    let short = "Toast short";
    let long = "Toast wide enough to test the right edge with the other toast";
    toasts.show_toast(Toast::new(short).on_press(|| {}));
    toasts.show_toast(Toast::new(long).on_press(|| {}));
    harness.settle();
    let bounds = |harness: &mut Harness, name| {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::Button && node.label.as_deref() == Some(name))
            .expect("the toast card is visible")
            .bounds
    };
    let short_ltr = bounds(&mut harness, short);
    let long_ltr = bounds(&mut harness, long);
    assert!(short_ltr.width() < long_ltr.width());
    assert_eq!(short_ltr.x1, long_ltr.x1);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    let short_rtl = bounds(&mut harness, short);
    let long_rtl = bounds(&mut harness, long);
    assert_eq!(short_rtl.x1, long_rtl.x1);
    assert_eq!(short_rtl.x1, short_ltr.x1);
    harness.assert_matches_full_repaint();
}

#[test]
fn gaps_between_toast_cards_pass_clicks_through_in_both_directions() {
    use smudge_core::semantics::Role;
    use smudge_core::style::{WritingDirection, px};
    use smudge_core::widget::panel;

    TextSystem::bundled_only().install();
    let toasts = Toasts::new();
    let host = toasts.clone();
    let page_presses = Rc::new(Cell::new(0usize));
    let on_page = page_presses.clone();
    let (card_presses, on_card) = counter();
    toasts.show_toast(Toast::new("First toast").on_press(on_card));
    toasts.show_toast(Toast::new("Second toast").on_press(|| {}));
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let on_page = on_page.clone();
        panel()
            .width(px(400.0))
            .height(px(300.0))
            .on_press(move || on_page.set(on_page.get() + 1))
            .child(toast_host(&host))
    });
    for (index, direction) in [WritingDirection::LeftToRight, WritingDirection::RightToLeft]
        .into_iter()
        .enumerate()
    {
        harness.app().set_writing_direction(direction);
        harness.settle();
        let mut cards: Vec<_> = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .filter(|node| {
                node.role == Role::Button
                    && node.label.as_deref().is_some_and(|s| s.ends_with(" toast"))
            })
            .map(|node| node.bounds)
            .collect();
        assert_eq!(cards.len(), 2);
        cards.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        let (upper, lower) = (cards[0], cards[1]);
        assert!(upper.y1 < lower.y0);
        harness.click(Point {
            x: (upper.x0.max(lower.x0) + upper.x1.min(lower.x1)) / 2.0,
            y: (upper.y1 + lower.y0) / 2.0,
        });
        assert_eq!(page_presses.get(), index + 1, "gap in {direction:?}");
        assert_eq!(card_presses.get(), 0);
    }
    let first = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Button && node.label.as_deref() == Some("First toast"))
        .expect("the first toast remained open")
        .bounds;
    harness.click(Point {
        x: (first.x0 + first.x1) / 2.0,
        y: (first.y0 + first.y1) / 2.0,
    });
    assert_eq!((page_presses.get(), card_presses.get()), (2, 1));
}
