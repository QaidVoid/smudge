//! Overlays that do not fit into their window and show in a surface of their own.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::animation::Spring;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::dropped_file::DroppedFile;
use smudge_core::editor::EditorKey;
use smudge_core::element::{IntoElement, Layer, Placement, TOOLTIP_DELAY};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{
    Handled, ImePurpose, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Overflow, Shadow, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_core::window::{
    BackProgress, Capability, Output, OutputId, PopupPlace, PopupSide, SurfaceError, SurfaceId,
    SurfaceRole, SurfaceState, WindowAttributes, WindowChange, back_progress, focused,
};
use smudge_test::{Harness, TestEditor};

const BAR: Color = Color::rgb(20, 20, 20);
const MENU: Color = Color::rgb(200, 30, 30);
const HOVERED: Color = Color::rgb(30, 200, 30);
const RED: Option<[u8; 4]> = Some([200, 30, 30, 255]);
const GREEN: Option<[u8; 4]> = Some([30, 200, 30, 255]);
const MONITOR: Size = Size {
    width: 1920.0,
    height: 1080.0,
};
const NOWHERE: Point = Point { x: 390.0, y: 20.0 };

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn signal<T: 'static>(value: T) -> RwSignal<T> {
    RwSignal::new(value)
}

/// Lets `harness` show popups on a monitor.
fn beside(harness: &mut Harness) {
    let app = harness.app();
    app.set_capabilities([Capability::SeveralWindows, Capability::Popup]);
    let id = OutputId::unique();
    let mut output = Output::new(id);
    output.size = MONITOR;
    app.set_outputs(vec![output]);
    app.set_output(Some(id));
    harness.frame();
    harness.app().take_window_changes();
}

/// A surface that opened.
struct Opened {
    id: SurfaceId,
    parent: SurfaceId,
    size: Size,
    place: PopupPlace,
}

fn opened(harness: &mut Harness) -> Vec<Opened> {
    let changes = harness.app().take_window_changes();
    let each = changes.into_iter().filter_map(|change| match change {
        WindowChange::Open {
            surface,
            parent,
            attributes,
        } => match attributes.role {
            SurfaceRole::Popup(place) => Some(Opened {
                id: surface,
                parent,
                size: attributes.size,
                place,
            }),
            _ => None,
        },
        _ => None,
    });
    each.collect()
}

fn closed(harness: &mut Harness) -> Vec<SurfaceId> {
    let changes = harness.app().take_window_changes();
    let each = changes.into_iter().filter_map(|change| match change {
        WindowChange::Closed(id) => Some(id),
        _ => None,
    });
    each.collect()
}

fn one(mut opened: Vec<Opened>) -> Opened {
    assert_eq!(opened.len(), 1, "one surface opens");
    opened.remove(0)
}

struct Bar {
    harness: Harness,
    open: RwSignal<bool>,
    clock: RwSignal<f32>,
    pressed: RwSignal<Option<usize>>,
    dragged: RwSignal<Option<usize>>,
}

/// A window of 400 by `height` with a clock and a button of 60 by 32 whose menu
/// has three rows of 120 by 30.
fn bar(height: f32) -> Bar {
    let (open, clock) = (signal(false), signal(10.0));
    let (pressed, dragged) = (signal(None), signal(None));
    let (shown, toggle, time) = (open.clone(), open.clone(), clock.clone());
    let (hit, over) = (pressed.clone(), dragged.clone());
    let harness = Harness::new(400.0, height, 1.0, move || {
        let menu = move || {
            let rows = (0..3).map(|row| {
                let (hit, over) = (hit.clone(), over.clone());
                panel()
                    .width(px(120.0))
                    .height(px(30.0))
                    .hover(|style| style.background(HOVERED))
                    .on_drag_over(move |_| over.set(Some(row)))
                    .on_press(move || hit.set(Some(row)))
            });
            panel().column().background(MENU).children(rows)
        };
        let button = panel()
            .width(px(60.0))
            .height(px(32.0))
            .on_press(move || toggle.update(|open| *open = !*open))
            .overlay(shown, Placement::Below, menu);
        let clock = panel()
            .background(Color::WHITE)
            .height(px(10.0))
            .width(move || px(time.get()));
        panel().row().background(BAR).child(button).child(clock)
    });
    Bar {
        harness,
        open,
        clock,
        pressed,
        dragged,
    }
}

/// A bar of the height of its button with the menu open in a surface of its own,
/// which drew.
fn with_menu() -> (Bar, SurfaceId) {
    let mut bar = bar(32.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    let menu = one(opened(&mut bar.harness)).id;
    bar.harness.surface(menu).frame();
    (bar, menu)
}

#[test]
fn a_menu_that_does_not_fit_shows_in_a_surface_of_its_own() {
    let mut bar = bar(32.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    let window = bar.harness.frame();
    assert!(window.damage.is_empty(), "the bar stays as it is");
    let root = bar.harness.app().root_surface();
    let menu = one(opened(&mut bar.harness));
    assert_eq!((menu.parent, menu.size), (root, Size::new(120.0, 90.0)));
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 60.0, 32.0)).grab(true);
    let direction = menu.place.direction.expect("it is settled");
    assert_eq!(menu.place, place.direction(direction));
    let mut surface = bar.harness.surface(menu.id);
    assert!(surface.app().shows_overlay() && surface.app().takes_pointer());
    surface.frame();
    assert_eq!(surface.pixel(60, 45), RED);
    surface.assert_matches_full_repaint();
}

#[test]
fn a_menu_that_fits_stays_in_the_window() {
    let mut bar = bar(200.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    assert!(opened(&mut bar.harness).is_empty());
    assert_eq!(bar.harness.pixel(60, 60), RED);
    bar.harness.click(at(20.0, 100.0));
    assert_eq!(bar.pressed.get(), Some(2));
}

#[test]
fn without_popups_a_menu_stays_in_the_window() {
    let (mut bar, mut other) = (bar(60.0), bar(60.0));
    let several = [Capability::SeveralWindows, Capability::Toplevel];
    bar.harness.app().set_capabilities(several);
    for one in [&mut bar, &mut other] {
        one.harness.frame();
        one.open.set(true);
        one.harness.frame();
    }
    assert!(opened(&mut bar.harness).is_empty());
    assert_eq!(bar.harness.pixel(100, 40), RED);
    bar.harness.assert_matches(&other.harness);
}

#[test]
fn a_hover_repaints_the_menu_and_a_clock_the_window() {
    let (mut bar, id) = with_menu();
    let mut menu = bar.harness.surface(id);
    menu.event(InputEvent::pointer_moved(at(20.0, 45.0)));
    assert!(menu.app().needs_frame());
    drop(menu);
    assert!(
        !bar.harness.app().needs_frame(),
        "the window has no part in it"
    );
    let mut menu = bar.harness.surface(id);
    let hover = menu.frame();
    let area: u64 = hover.damage.iter().map(|rect| rect.area()).sum();
    assert_eq!((hover.nodes_painted, area), (1, 120 * 30), "{hover:?}");
    assert_eq!(menu.pixel(60, 45), GREEN);
    menu.assert_matches_full_repaint();
    drop(menu);
    assert!(!bar.harness.app().needs_frame(), "the window waits");

    bar.clock.set(40.0);
    let clock = bar.harness.frame();
    let area: u64 = clock.damage.iter().map(|rect| rect.area()).sum();
    assert_eq!((clock.nodes_painted, area), (1, 40 * 10), "{clock:?}");
    bar.harness.assert_matches_full_repaint();
    let mut menu = bar.harness.surface(id);
    assert!(!menu.app().needs_frame(), "the menu waits");
}

#[test]
fn a_menu_that_was_put_elsewhere_paints_once_to_open() {
    let mut bar = bar(32.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    let menu = one(opened(&mut bar.harness)).id;
    let mut surface = bar.harness.surface(menu);
    surface.app().set_popup_position(at(0.0, -90.0));
    assert!(!surface.frame().damage.is_empty());
    drop(surface);
    bar.harness.frame();
    let mut surface = bar.harness.surface(menu);
    assert!(!surface.app().needs_frame(), "nothing is left to paint");
    let again = surface.frame().damage;
    assert!(again.is_empty(), "it repaints {again:?}");
}

#[test]
fn a_frame_of_the_window_wakes_the_menu_that_it_changed() {
    let (mut bar, id) = with_menu();
    assert!(!bar.harness.surface(id).woken());
    bar.harness
        .surface(id)
        .event(InputEvent::pointer_moved(at(20.0, 45.0)));
    bar.harness.frame();
    let mut menu = bar.harness.surface(id);
    assert!(menu.woken() && menu.app().needs_frame());
    menu.frame();
    assert_eq!(menu.pixel(60, 45), GREEN);
    menu.assert_matches_full_repaint();
}

#[test]
fn a_press_in_the_menu_reaches_its_row_and_one_in_the_window_closes_it() {
    let (mut bar, id) = with_menu();
    bar.harness.surface(id).click(at(20.0, 75.0));
    assert_eq!(bar.pressed.get(), Some(2));
    assert!(bar.open.get());
    bar.harness.button_down(NOWHERE);
    bar.harness.frame();
    assert!(!bar.open.get());
    assert_eq!(closed(&mut bar.harness), [id]);
    assert!(bar.harness.app().surface_mut(id).is_none());
}

#[test]
fn the_window_does_not_reach_what_shows_beside_it() {
    let (mut bar, _) = with_menu();
    bar.harness.move_to(at(20.0, 31.9));
    bar.harness.click(at(20.0, 77.0));
    assert_eq!(bar.pressed.get(), None);
}

#[test]
fn a_drag_from_the_button_goes_on_in_the_menu() {
    let (mut bar, id) = with_menu();
    bar.harness.button_down(at(20.0, 10.0));
    bar.harness.move_to(at(20.0, 32.0 + 75.0));
    assert_eq!(bar.dragged.get(), Some(2), "it hangs below the button");

    bar.harness
        .surface(id)
        .app()
        .set_popup_position(at(0.0, -90.0));
    bar.harness.frame();
    bar.harness.move_to(at(20.0, -75.0));
    assert_eq!(bar.dragged.get(), Some(0), "the window system put it above");
    bar.harness.button_up(at(20.0, -75.0));
    let mut menu = bar.harness.surface(id);
    menu.click(at(20.0, 45.0));
    assert_eq!(
        bar.pressed.get(),
        Some(1),
        "its own surface needs no position"
    );
}

#[test]
fn a_drag_over_the_menu_wakes_its_surface() {
    let (mut bar, id) = with_menu();
    bar.harness.event(InputEvent::pointer_moved(at(20.0, 10.0)));
    bar.harness.frame();
    let mut menu = bar.harness.surface(id);
    menu.event(InputEvent::pointer_moved(at(20.0, 45.0)));
    menu.frame();
    assert!(!menu.woken());
    drop(menu);
    bar.harness.move_to(at(20.0, 10.0));
    let mut menu = bar.harness.surface(id);
    assert!(menu.woken(), "its row is no longer lit");
    menu.frame();
    assert_eq!(menu.pixel(60, 45), RED);
}

#[test]
fn the_pointer_goes_from_the_window_to_the_menu() {
    let (mut bar, id) = with_menu();
    bar.harness.move_to(at(20.0, 10.0));
    let mut menu = bar.harness.surface(id);
    menu.event(InputEvent::pointer_moved(at(20.0, 45.0)));
    drop(menu);
    bar.harness.event(InputEvent::pointer_left());
    let mut menu = bar.harness.surface(id);
    menu.frame();
    assert_eq!(menu.pixel(60, 45), GREEN, "it left the window alone");
    menu.event(InputEvent::pointer_left());
    menu.frame();
    assert_eq!(menu.pixel(60, 45), RED);
}

/// A bar with a button whose menu opens a submenu beside its only row, and a
/// tooltip. The menu has a shadow.
fn nested(open: &RwSignal<bool>, sub: &RwSignal<bool>, tip: &RwSignal<bool>) -> Harness {
    let (open, sub, tip) = (open.clone(), sub.clone(), tip.clone());
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let sub = sub.clone();
        let menu = move || {
            let more = || {
                let size = panel().width(px(80.0)).height(px(50.0));
                size.background(HOVERED)
                    .trap_focus()
                    .focusable()
                    .autofocus()
            };
            let row = panel().width(px(120.0)).height(px(40.0)).focusable();
            let row = row.autofocus().overlay(sub.clone(), Placement::After, more);
            let shadow = Shadow::new(at(0.0, 4.0), 8.0, Color::BLACK);
            let menu = panel().background(MENU).trap_focus().child(row);
            menu.shadows(Rc::<[Shadow]>::from([shadow]))
        };
        let tooltip = || panel().width(px(90.0)).height(px(20.0)).background(HOVERED);
        let button = panel().width(px(60.0)).height(px(32.0)).focusable();
        button
            .autofocus()
            .overlay(open, Placement::Below, menu)
            .overlay_in(Layer::Tooltip, tip, Placement::Below, tooltip)
    });
    beside(&mut harness);
    harness
}

#[test]
fn a_submenu_hangs_on_the_surface_of_its_menu() {
    let (open, sub, tip) = (signal(false), signal(true), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    open.set(true);
    harness.frame();
    let opened = opened(&mut harness);
    let [menu, more] = &opened[..] else {
        panic!("{} surfaces opened", opened.len());
    };
    assert_eq!(more.parent, menu.id);
    let shadow = Edges {
        top: 8.0,
        right: 12.0,
        bottom: 16.0,
        left: 12.0,
    };
    assert_eq!(
        (menu.place.shadow, more.place.shadow),
        (shadow, Edges::all(0.0))
    );
    assert_eq!(menu.size, Size::new(120.0 + 24.0, 40.0 + 24.0));
    let row = Rect::new(12.0, 8.0, 132.0, 48.0);
    assert_eq!(
        (more.place.anchor, more.place.side),
        (row, PopupSide::After)
    );
    assert!(menu.place.grab && !more.place.grab);

    let mut surface = harness.surface(menu.id);
    surface.app().set_viewport(menu.size, 2.0);
    surface.frame();
    assert_eq!(surface.pixel(2 * 72, 2 * 20), RED);
    assert_ne!(surface.pixel(2 * 72, 2 * 52).map(|pixel| pixel[3]), Some(0));
    assert_eq!(surface.pixel(0, 0), Some([0; 4]));
    surface.assert_matches_full_repaint();
    drop(surface);
    let mut surface = harness.surface(more.id);
    surface.frame();
    assert_eq!(surface.pixel(40, 25), GREEN);
    drop(surface);

    let (menu, more) = (menu.id, more.id);
    open.set(false);
    harness.frame();
    assert_eq!(
        closed(&mut harness),
        [more, menu],
        "the inner one goes first"
    );
}

/// Opens a menu of 100 by 50 with a shadow of `reach` around it, and returns the
/// harness, what opened and the signal of the reach.
fn shaded(reach: f32) -> (Harness, Opened, RwSignal<f32>) {
    let (open, reach) = (signal(false), signal(reach));
    let (shown, spread) = (open.clone(), reach.clone());
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let spread = spread.clone();
        let menu = move || {
            let spread = spread.clone();
            let menu = panel().width(px(100.0)).height(px(50.0)).background(MENU);
            menu.shadows(move || {
                let shadow = Shadow::new(Point::default(), 0.0, Color::BLACK);
                Rc::<[Shadow]>::from([shadow.with_spread(spread.get())])
            })
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown.clone(), Placement::Below, menu)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness));
    (harness, menu, reach)
}

#[test]
fn a_menu_keeps_the_shadow_that_it_opened_with() {
    let (mut harness, menu, reach) = shaded(4.0);
    assert_eq!(menu.place.shadow, Edges::all(4.0));
    harness.surface(menu.id).frame();
    reach.set(9.0);
    let wider = Size::new(500.0, 32.0);
    harness.app().set_viewport(wider, 1.0);
    harness.frame();
    let mut surface = harness.surface(menu.id);
    let (place, size) = surface.app().wanted_popup(MONITOR).expect("it is a popup");
    assert_eq!((place.shadow, size), (menu.place.shadow, menu.size));
    surface.frame();
    surface.assert_matches_full_repaint();
}

#[test]
fn a_menu_that_slides_has_room_for_that_in_its_surface() {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = || {
            let menu = panel().width(px(100.0)).height(px(50.0)).background(MENU);
            menu.style_name("list")
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown.clone(), Placement::Below, menu)
    });
    let css = "list { fade: spring(smooth); fade-transform: translate(0, -6px); }";
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", css));
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness));
    let Edges { top, bottom, .. } = menu.place.shadow;
    assert_eq!((top, bottom), (6.0, 6.0));
    let mut tops = Vec::new();
    for _ in 0..60 {
        harness.advance(Duration::from_millis(16));
        let mut surface = harness.surface(menu.id);
        surface.frame();
        surface.assert_matches_full_repaint();
        let is_inked = |y: &u32| surface.pixel(50, *y).is_some_and(|ink| ink[3] > 0);
        tops.extend((0..12).find(is_inked));
    }
    assert!(tops[0] < 3 && tops.is_sorted(), "{tops:?}");
    assert_eq!(tops.last(), Some(&6));
}

#[test]
fn a_menu_beside_a_shadow_is_sharp() {
    let (mut harness, menu, _) = shaded(1.0);
    harness.app().set_viewport(Size::new(400.0, 32.0), 1.25);
    harness.frame();
    let mut surface = harness.surface(menu.id);
    surface.app().set_viewport(menu.size, 1.25);
    surface.frame();
    let row: Vec<_> = (0..4).map(|x| surface.pixel(x, 30)).collect();
    assert_eq!(row[1..], [Some([0, 0, 0, 255]), RED, RED], "{row:?}");
}

#[test]
fn a_tooltip_leaves_without_the_keyboard() {
    let (open, sub, tip) = (signal(false), signal(false), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    tip.set(true);
    harness.frame();
    let tooltip = one(opened(&mut harness));
    assert_eq!(tooltip.size, Size::new(90.0, 20.0));
    assert!(!tooltip.place.grab);
}

#[test]
fn the_pointer_goes_through_a_tooltip() {
    let mut harness = Harness::new(400.0, 32.0, 1.0, || {
        let tooltip = || panel().width(px(90.0)).height(px(20.0));
        panel().width(px(60.0)).height(px(32.0)).tooltip(tooltip)
    });
    beside(&mut harness);
    harness.move_to(at(20.0, 28.0));
    harness.advance(TOOLTIP_DELAY);
    harness.frame();
    let tooltip = one(opened(&mut harness)).id;
    let mut surface = harness.surface(tooltip);
    surface.frame();
    assert!(!surface.app().takes_pointer());
    surface.app().set_popup_position(at(0.0, 25.0));
    surface.event(InputEvent::pointer_moved(at(20.0, 4.0)));
    drop(surface);
    harness.event(InputEvent::pointer_left());
    harness.frame();
    assert!(closed(&mut harness).is_empty(), "the button is below it");
    let mut surface = harness.surface(tooltip);
    surface.event(InputEvent::pointer_moved(at(20.0, 12.0)));
    drop(surface);
    harness.frame();
    assert_eq!(closed(&mut harness), [tooltip]);
}

#[test]
fn a_menu_that_closed_gives_the_keyboard_back_once() {
    let (open, sub, tip) = (signal(false), signal(false), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    let button = harness.app().focused().expect("the button has the focus");
    harness.event(InputEvent::WindowFocus(true));
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    harness.surface(menu).frame();
    harness.event(InputEvent::WindowFocus(false));
    harness.surface(menu).event(InputEvent::WindowFocus(true));
    harness.advance(Duration::from_secs(1));
    assert!(open.get(), "the keyboard only went to the menu");
    let row = harness.app().focused().expect("the row has the focus");
    assert_ne!(row, button);

    sub.set(true);
    harness.frame();
    let more = one(opened(&mut harness)).id;
    assert_ne!(harness.app().focused(), Some(row));
    harness.surface(more).frame();
    let escape = InputEvent::Key(KeyEvent {
        key: Key::Escape,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    });
    harness.surface(menu).event(escape.clone());
    harness.frame();
    assert_eq!((sub.get(), open.get()), (false, true));
    assert_eq!(
        harness.app().focused(),
        Some(row),
        "it leads back to the row"
    );
    assert_eq!(closed(&mut harness), [more]);

    harness.surface(menu).event(escape);
    harness.frame();
    assert!(!open.get());
    assert_eq!(closed(&mut harness), [menu]);
    harness.event(InputEvent::WindowFocus(true));
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.app().focused(), Some(button));
}

#[test]
fn a_menu_that_the_window_system_closes_ends_like_any_other() {
    let (open, sub, tip) = (signal(false), signal(false), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    let button = harness.app().focused();
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    let mut surface = harness.surface(menu);
    surface.frame();
    surface.event(InputEvent::WindowFocus(true));
    drop(surface);
    harness.app().set_surface_state(menu, SurfaceState::Closed);
    assert!(!open.get());
    harness.frame();
    assert_eq!(harness.app().focused(), button);
    assert!(opened(&mut harness).is_empty(), "nothing opens again");

    open.set(true);
    harness.frame();
    let again = one(opened(&mut harness));
    assert_ne!(again.id, menu);
}

/// A bar whose menu holds what `build` returns, with that menu open.
fn holding<E: IntoElement>(build: impl Fn() -> E + 'static) -> (Harness, SurfaceId) {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown, Placement::Below, build)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    harness.surface(menu).frame();
    (harness, menu)
}

#[test]
fn a_press_ends_when_the_window_system_closes_its_menu() {
    let ended = signal(false);
    let cancelled = ended.clone();
    let (mut harness, menu) = holding(move || {
        let cancelled = cancelled.clone();
        let row = panel().width(px(120.0)).height(px(90.0));
        row.on_pointer_down(|_| ())
            .on_pointer_cancel(move || cancelled.set(true))
    });
    let button = PointerButton::Primary;
    let mut surface = harness.surface(menu);
    surface.event(InputEvent::pointer_down(at(20.0, 20.0), button));
    drop(surface);
    harness.app().set_surface_state(menu, SurfaceState::Closed);
    assert!(ended.get(), "no release comes from a surface that is gone");
}

#[test]
fn the_input_method_follows_the_keyboard_into_a_menu() {
    let editor = TestEditor::new("words");
    let field = editor.clone();
    let (mut harness, menu) = holding(move || {
        let field = field.element().width(px(120.0)).height(px(30.0));
        let row = panel().width(px(120.0)).height(px(20.0));
        panel().column().child(row).child(field.autofocus())
    });
    harness.surface(menu).event(InputEvent::WindowFocus(true));
    let area = harness.surface(menu).app().ime_area();
    let area = area.expect("the field in the menu takes the text");
    assert!(area.y0 >= 20.0 && area.y1 <= 50.0, "{area:?}");
    assert_eq!(harness.app().ime_area(), None, "the window has no keyboard");
}

#[test]
fn an_input_method_reads_and_edits_a_field_in_a_menu() {
    let (editor, composed) = (TestEditor::new("words"), signal(String::new()));
    let (field, preedit) = (editor.clone(), composed.clone());
    let (mut harness, menu) = holding(move || {
        let preedit = preedit.clone();
        let field = field.element().width(px(120.0)).height(px(30.0));
        let field = field.on_ime_preedit(move |text, _| preedit.set(text.to_owned()));
        let row = panel().width(px(120.0)).height(px(20.0));
        panel().column().child(row).child(field.autofocus())
    });
    let root = harness.app().root_surface();
    let mut surface = harness.surface(menu);
    surface.event(InputEvent::WindowFocus(true));
    let app = surface.app();
    assert_eq!(app.ime_purpose(), ImePurpose::Normal);
    assert_eq!(app.editor_key(root), None, "the menu has the keyboard");
    let key = app.editor_key(menu).expect("the field takes the text");
    assert_eq!(key.surface, menu);
    let view = app.focused_editor(key).expect("the key is current");
    assert_eq!(view.key(), key);
    assert_eq!(view.text(0..5).as_deref(), Some("words"));
    let mut edit = view.span().edit();
    edit.replace = vec![(5..5, " more".to_owned())];
    edit.selection = (10, 10);
    let again = edit.clone();
    surface.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(editor.text(), "words more");
    surface.event(InputEvent::ImeEdit { key, edit: again });
    assert_eq!(editor.text(), "words more", "the key is an old one");
    assert_eq!(surface.app().refused_editor_edits(), 1);
    surface.event(InputEvent::ImePreedit {
        text: "go".to_owned(),
        cursor: Some((2, 2)),
    });
    assert_eq!(composed.get(), "go");
}

#[test]
fn a_composition_ends_when_its_field_changes_the_surface() {
    let (editor, composed) = (TestEditor::new("words"), signal(String::new()));
    let (field, preedit) = (editor.clone(), composed.clone());
    let (mut harness, menu) = holding(move || {
        let preedit = preedit.clone();
        let field = field.element().width(px(120.0)).height(px(90.0));
        let field = field.on_ime_preedit(move |text, _| preedit.set(text.to_owned()));
        field.autofocus()
    });
    let root = harness.app().root_surface();
    let more = |app: &mut App, key: EditorKey| {
        let mut edit = app
            .focused_editor(key)
            .expect("the key is current")
            .span()
            .edit();
        edit.replace = vec![(5..5, " more".to_owned())];
        edit.selection = (10, 10);
        edit
    };
    let compose = || InputEvent::ImePreedit {
        text: "go".to_owned(),
        cursor: None,
    };
    harness.event(InputEvent::WindowFocus(true));
    let first = harness
        .app()
        .editor_key(root)
        .expect("the window has the keyboard");
    let edit = more(harness.app(), first);
    harness.event(compose());
    harness.surface(menu).event(InputEvent::WindowFocus(true));
    assert_eq!(composed.get(), "", "the menu has the keyboard now");
    let late = InputEvent::ImeEdit { key: first, edit };
    harness.event(late.clone());
    harness.surface(menu).event(late);
    assert_eq!(harness.app().refused_editor_edits(), 2);

    harness.surface(menu).event(compose());
    assert_eq!(composed.get(), "go");
    let old = harness
        .app()
        .editor_key(menu)
        .expect("the menu has the keyboard");
    let edit = more(harness.app(), old);
    let several = [Capability::SeveralWindows, Capability::Toplevel];
    harness.app().set_capabilities(several);
    harness.frame();
    assert_eq!(closed(&mut harness), [menu]);
    assert_eq!(composed.get(), "", "the surface of the menu is gone");
    harness.event(InputEvent::WindowFocus(true));
    let late = InputEvent::ImeEdit { key: old, edit };
    harness.event(late);
    assert_eq!(harness.app().refused_editor_edits(), 3);
    assert_eq!(editor.text(), "words");

    let key = harness
        .app()
        .editor_key(root)
        .expect("the field is in the window");
    let edit = more(harness.app(), key);
    harness.event(InputEvent::ImeEdit { key, edit });
    assert_eq!(editor.text(), "words more");
}

#[test]
fn effects_see_the_end_of_a_composition_after_the_whole_event() {
    let composed = signal(String::new());
    let runs = Rc::new(RefCell::new(Vec::new()));
    let (preedit, seen, log) = (composed.clone(), composed.clone(), Rc::clone(&runs));
    let (mut harness, menu) = holding(move || {
        let (preedit, seen, log) = (preedit.clone(), seen.clone(), Rc::clone(&log));
        let field = TestEditor::new("words").element().width(px(120.0));
        let field = field.height(px(90.0)).autofocus().opacity(move || {
            log.borrow_mut().push((seen.get(), focused()));
            1.0
        });
        field.on_ime_preedit(move |text, _| preedit.set(text.to_owned()))
    });
    harness.surface(menu).event(InputEvent::WindowFocus(true));
    harness.surface(menu).event(InputEvent::ImePreedit {
        text: "go".to_owned(),
        cursor: None,
    });
    harness.frame();
    runs.take();
    let mut surface = harness.surface(menu);
    surface.event(InputEvent::WindowFocus(false));
    assert_eq!(composed.get(), "");
    assert!(
        runs.borrow().is_empty(),
        "no effect runs inside of an event"
    );
    drop(surface);
    harness.event(InputEvent::WindowFocus(true));
    harness.frame();
    assert_eq!(runs.take(), [(String::new(), true)]);
}

#[test]
fn the_app_loses_the_keyboard_when_none_of_its_surfaces_gets_it() {
    let (mut bar, id) = with_menu();
    bar.harness.event(InputEvent::WindowFocus(true));
    bar.harness.event(InputEvent::WindowFocus(false));
    bar.harness.surface(id).event(InputEvent::WindowFocus(true));
    bar.harness
        .surface(id)
        .event(InputEvent::WindowFocus(false));
    assert!(bar.open.get());
    let deadline = bar.harness.app().next_deadline();
    assert!(deadline.is_some(), "a sleeping window wakes for it");
    bar.harness.advance(Duration::from_secs(1));
    assert!(!bar.open.get(), "another window has the keyboard");
}

#[test]
fn a_long_menu_is_as_high_as_the_window_system_lets_it() {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = || {
            let row = |at: u8| {
                let row = panel().shrink(0.0).width(px(120.0)).height(px(30.0));
                row.background(Color::rgb(at, 0, 0))
            };
            let offset = signal(Point::default());
            let turned = offset.clone();
            let list = panel()
                .column()
                .overflow(Overflow::Scroll)
                .scroll_offset(move || offset.get())
                .on_wheel(move |delta| {
                    turned.update(|offset| offset.y += delta.y);
                    Handled::Yes
                });
            list.max_height(pct(100.0)).children((0..100).map(row))
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown, Placement::Below, menu)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness));
    assert_eq!(menu.size, Size::new(120.0, 1080.0 - 32.0));

    let given = Size::new(120.0, 300.0);
    let mut surface = harness.surface(menu.id);
    surface.app().set_viewport(given, 1.0);
    surface.frame();
    let (_, wanted) = surface.app().wanted_popup(MONITOR).expect("it is a popup");
    assert_eq!(wanted, menu.size, "it still wants what it did");
    drop(surface);
    let mut heights = Vec::new();
    let app = harness.app();
    app.visit_nodes(|_, _, rect| heights.push(rect.height()));
    assert!(heights.contains(&given.height), "{heights:?}");
    let mut surface = harness.surface(menu.id);
    surface.event(InputEvent::pointer_moved(at(20.0, 20.0)));
    surface.event(InputEvent::Wheel {
        delta: at(0.0, 2700.0),
    });
    surface.frame();
    assert_eq!(
        surface.pixel(60, 299),
        Some([99, 0, 0, 255]),
        "it scrolls to the end"
    );
    surface.assert_matches_full_repaint();
}

#[test]
fn a_submenu_closes_when_its_entry_scrolls_out_of_its_menu() {
    let sub = signal(false);
    let shown = sub.clone();
    let offset = signal(Point::default());
    let scrolled = offset.clone();
    let (mut harness, menu) = holding(move || {
        let row = || panel().shrink(0.0).width(px(120.0)).height(px(30.0));
        let more = || panel().width(px(80.0)).height(px(50.0));
        let entry = row().overlay(shown.clone(), Placement::After, more);
        let offset = offset.clone();
        let list = panel().column().overflow(Overflow::Scroll);
        list.max_height(pct(100.0))
            .scroll_offset(move || offset.get())
            .child(entry)
            .children((0..9).map(|_| row()))
    });
    let mut surface = harness.surface(menu);
    surface.app().set_viewport(Size::new(120.0, 100.0), 1.0);
    surface.frame();
    drop(surface);
    sub.set(true);
    harness.frame();
    let more = one(opened(&mut harness)).id;
    scrolled.set(at(0.0, 20.0));
    harness.frame();
    assert!(sub.get(), "a part of its entry still shows");
    scrolled.set(at(0.0, 40.0));
    harness.frame();
    harness.frame();
    assert!(!sub.get(), "its entry is out of sight");
    assert_eq!(closed(&mut harness), [more]);
}

#[test]
fn a_renderer_that_draws_everything_gets_the_whole_menu() {
    let menu = || panel().width(px(120.0)).height(px(90.0)).background(MENU);
    let config = AppConfig {
        viewport: Size::new(400.0, 32.0),
        scale: 1.0,
        clear_color: BAR.into(),
        repaint: RepaintMode::Full,
    };
    let mut app = App::new(config, move || {
        let bar = panel().width(px(60.0)).height(px(32.0));
        bar.overlay(signal(true), Placement::Below, menu)
    });
    app.set_capabilities([Capability::SeveralWindows, Capability::Popup]);
    let bar = app.surfaces().next().expect("an app has a surface");
    app.frame();
    app.take_window_changes();
    let mut surfaces = app.surfaces().filter(|&surface| surface != bar);
    let menu = surfaces.next().expect("the menu opens");
    drop(surfaces);
    let mut menu = app.surface_mut(menu).expect("it is there");
    menu.frame();
    assert!(menu.frame().full, "also when nothing changed");
}

#[test]
fn a_menu_stays_where_it_opened() {
    let (mut bar, id) = with_menu();
    bar.harness.app().set_viewport(Size::new(400.0, 300.0), 1.0);
    bar.harness.frame();
    assert!(
        closed(&mut bar.harness).is_empty(),
        "room does not bring it back"
    );
    assert_ne!(bar.harness.pixel(60, 60), RED);
    bar.harness.surface(id).frame();
    bar.open.set(false);
    bar.harness.frame();
    assert_eq!(closed(&mut bar.harness), [id]);
    bar.open.set(true);
    bar.harness.frame();
    assert!(opened(&mut bar.harness).is_empty(), "the next one fits");
}

#[test]
fn a_menu_leaves_a_window_that_becomes_too_small() {
    let mut bar = bar(200.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    bar.harness.app().set_viewport(Size::new(400.0, 32.0), 1.0);
    bar.harness.frame();
    let menu = one(opened(&mut bar.harness));
    assert_eq!(menu.size, Size::new(120.0, 90.0));
    bar.harness.assert_matches_full_repaint();
    let mut surface = bar.harness.surface(menu.id);
    surface.frame();
    assert_eq!(surface.pixel(60, 45), RED);
}

#[test]
fn a_menu_follows_its_window_to_another_monitor() {
    let (mut bar, id) = with_menu();
    let other = OutputId::unique();
    let mut small = Output::new(other);
    small.size = Size::new(800.0, 90.0);
    bar.harness.app().set_outputs(vec![small]);
    bar.harness.app().set_output(Some(other));
    bar.clock.set(11.0);
    bar.harness.frame();
    let mut surface = bar.harness.surface(id);
    surface.app().set_viewport(Size::new(120.0, 58.0), 2.0);
    surface.frame();
    assert_eq!(surface.app().surface_size(), (240, 116));
    assert_eq!(surface.pixel(120, 100), RED);
    surface.click(at(20.0, 45.0));
    assert_eq!(bar.pressed.get(), Some(1));
}

#[test]
fn a_menu_goes_with_its_window() {
    let (mut bar, id) = with_menu();
    let root = bar.harness.app().root_surface();
    bar.harness
        .app()
        .set_surface_state(root, SurfaceState::Closed);
    assert!(!bar.open.get());
    assert_eq!(closed(&mut bar.harness), [id]);
}

#[test]
fn a_menu_whose_surface_fails_shows_in_the_window() {
    let mut bar = bar(60.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    let menu = one(opened(&mut bar.harness)).id;
    let missing = SurfaceError::Unsupported(Capability::Popup);
    bar.harness
        .app()
        .set_surface_state(menu, SurfaceState::Failed(missing));
    bar.harness.frame();
    assert!(bar.open.get());
    assert_eq!(bar.harness.pixel(100, 40), RED);
    bar.harness.assert_matches_full_repaint();
    assert!(opened(&mut bar.harness).is_empty(), "it does not try again");
}

/// A finger that touches `position`.
fn touch(finger: u64, position: Point) -> InputEvent {
    InputEvent::PointerDown {
        position,
        button: PointerButton::Primary,
        pointer: Pointer::touch(PointerId(finger)),
    }
}

/// The finger is lifted.
fn lift(finger: u64, position: Point) -> InputEvent {
    InputEvent::PointerUp {
        position,
        button: PointerButton::Primary,
        pointer: Pointer::touch(PointerId(finger)),
    }
}

#[test]
fn the_back_action_on_a_menu_closes_it() {
    let (open, pulled) = (signal(false), signal(0.0));
    let (shown, seen) = (open.clone(), pulled.clone());
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = move || {
            let seen = seen.clone();
            let menu = panel().width(px(120.0)).height(px(90.0));
            menu.opacity(move || {
                seen.set(back_progress().map_or(0.0, |back| back.progress));
                1.0
            })
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown, Placement::Below, menu)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    let mut surface = harness.surface(menu);
    surface.frame();
    assert!(surface.app().takes_back());
    let progress = Some(BackProgress::new(0.5, None));
    surface.app().set_back_progress(progress);
    surface.frame();
    assert_eq!(pulled.get(), 0.5);
    assert!(surface.app().go_back());
    drop(surface);
    assert!(!open.get());
    assert!(!harness.app().takes_back());
}

#[test]
fn files_reach_the_menu_that_they_are_over() {
    let dropped = signal(0);
    let count = dropped.clone();
    let (mut harness, menu) = holding(move || {
        let count = count.clone();
        let row = panel().width(px(120.0)).height(px(90.0));
        row.on_file_drop(move |files, _| count.update(|count| *count += files.len()))
    });
    harness.move_to(at(20.0, 10.0));
    let files = vec![DroppedFile::from_path("one.txt")];
    let position = at(20.0, 15.0);
    let drop = InputEvent::FileDropped { files, position };
    harness.surface(menu).event(drop);
    assert_eq!(dropped.get(), 1);
}

#[test]
fn a_finger_on_a_menu_that_closes_lets_go() {
    let (mut bar, id) = with_menu();
    bar.harness.surface(id).event(touch(1, at(20.0, 15.0)));
    bar.harness
        .app()
        .set_surface_state(id, SurfaceState::Closed);
    bar.harness.frame();
    closed(&mut bar.harness);
    bar.harness.event(touch(2, at(20.0, 10.0)));
    bar.harness.event(lift(2, at(20.0, 10.0)));
    assert!(bar.open.get(), "the next tap opens it again");
}

#[test]
fn a_finger_on_the_window_goes_on_when_the_menu_closes() {
    let (mut bar, id) = with_menu();
    bar.harness.event(touch(1, at(20.0, 10.0)));
    bar.harness.surface(id).event(touch(2, at(20.0, 15.0)));
    bar.harness
        .app()
        .set_surface_state(id, SurfaceState::Closed);
    assert!(!bar.open.get());
    bar.harness.event(lift(1, at(20.0, 10.0)));
    assert!(bar.open.get(), "its tap still counts");
}

#[test]
fn a_press_ends_with_its_menu_when_the_mouse_is_elsewhere() {
    let ended = signal(false);
    let cancelled = ended.clone();
    let (mut harness, menu) = holding(move || {
        let cancelled = cancelled.clone();
        let row = panel().width(px(120.0)).height(px(90.0));
        row.on_pointer_down(|_| ())
            .on_pointer_cancel(move || cancelled.set(true))
    });
    let mut surface = harness.surface(menu);
    let button = PointerButton::Primary;
    surface.event(InputEvent::pointer_down(at(20.0, 20.0), button));
    surface.event(InputEvent::pointer_left());
    drop(surface);
    harness.app().set_surface_state(menu, SurfaceState::Closed);
    assert!(ended.get(), "no release comes from a surface that is gone");
}

#[test]
fn a_window_that_closes_takes_a_menu_along_that_is_lent() {
    let (mut bar, id) = with_menu();
    let root = bar.harness.app().root_surface();
    let mut menu = bar.harness.surface(id);
    menu.app().set_surface_state(root, SurfaceState::Closed);
    drop(menu);
    assert!(!bar.open.get());
    assert_eq!(closed(&mut bar.harness), [id]);
    let mut left = bar.harness.app().surfaces();
    assert!(left.all(|surface| surface != id));
}

#[test]
fn a_window_that_closes_opens_no_menu_any_more() {
    let mut bar = bar(32.0);
    beside(&mut bar.harness);
    bar.open.set(true);
    bar.harness.frame();
    let app = bar.harness.app();
    let root = app.root_surface();
    app.set_surface_state(root, SurfaceState::Closed);
    assert!(opened(&mut bar.harness).is_empty());
    assert!(!bar.open.get());
}

#[test]
fn a_menu_that_covers_the_window_from_now_on_goes_there() {
    let (open, placement) = (signal(false), signal(Placement::Below));
    let (shown, place) = (open.clone(), placement.clone());
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = || {
            let menu = panel().width(px(120.0)).height(px(90.0));
            menu.background(MENU)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        panel().child(button.overlay(shown, move || place.get(), menu))
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    harness.surface(menu).frame();
    placement.set(Placement::Cover);
    harness.frame();
    assert_eq!(closed(&mut harness), [menu]);
    assert!(open.get());
    assert_eq!(harness.pixel(100, 10), RED);
    harness.assert_matches_full_repaint();

    placement.set(Placement::Below);
    harness.frame();
    assert_eq!(one(opened(&mut harness)).size, Size::new(120.0, 90.0));
}

#[test]
fn a_submenu_follows_its_menu_out_of_the_window() {
    let (open, sub) = (signal(false), signal(true));
    let (shown, more) = (open.clone(), sub.clone());
    let mut harness = Harness::new(130.0, 200.0, 1.0, move || {
        let menu = move || {
            let submenu = || panel().width(px(80.0)).height(px(50.0));
            let row = panel().width(px(120.0)).height(px(40.0));
            row.overlay(more.clone(), Placement::After, submenu)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        panel().child(button.overlay(shown, Placement::Below, menu))
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let root = harness.app().root_surface();
    let first = one(opened(&mut harness));
    assert_eq!(first.parent, root, "only the submenu is too wide");
    harness.app().set_viewport(Size::new(130.0, 32.0), 1.0);
    harness.frame();
    let changes = harness.app().take_window_changes();
    let mut parents = Vec::new();
    let mut gone = Vec::new();
    for change in &changes {
        match change {
            WindowChange::Open {
                surface, parent, ..
            } => parents.push((*surface, *parent)),
            WindowChange::Closed(id) => gone.push(*id),
            _ => {}
        }
    }
    let [(menu, below), (_, beside)] = parents[..] else {
        panic!("{} surfaces opened", parents.len());
    };
    assert_eq!((below, beside), (root, menu));
    assert_eq!(gone, [first.id]);
    assert!(sub.get() && open.get());
}

#[test]
fn nothing_shows_outside_of_a_surface_that_is_too_small() {
    let (mut bar, id) = with_menu();
    let mut menu = bar.harness.surface(id);
    menu.app().set_viewport(Size::new(60.0, 40.0), 1.0);
    menu.frame();
    menu.assert_matches_full_repaint();
    drop(menu);
    bar.harness.button_down(at(20.0, 10.0));
    bar.harness.move_to(at(50.0, 32.0 + 15.0));
    assert_eq!(bar.dragged.get(), Some(0));
    bar.dragged.set(None);
    bar.harness.move_to(at(90.0, 32.0 + 15.0));
    bar.harness.move_to(at(50.0, 32.0 + 75.0));
    assert_eq!(bar.dragged.get(), None, "the surface ends before");
}

#[test]
fn a_menu_tells_where_the_pointer_is_on_it() {
    let (mut bar, id) = with_menu();
    let mut menu = bar.harness.surface(id);
    menu.event(InputEvent::pointer_moved(at(20.0, 15.0)));
    assert_eq!(menu.app().pointer_position(), at(20.0, 15.0));
}

/// Two menus of 120 by 60 that a finger can scroll, both open beside one bar.
fn lists() -> (Harness, SurfaceId, SurfaceId) {
    let both = signal(false);
    let shown = both.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let button = |shown: &RwSignal<bool>| {
            let menu = || {
                let offset = signal(0.0);
                let (read, write) = (offset.clone(), offset);
                panel().width(px(120.0)).height(px(60.0)).on_pan(
                    move || Rect::new(0.0, -read.get(), 0.0, 600.0 - read.get()),
                    move |step| write.update(|offset| *offset += step.y),
                )
            };
            let button = panel().width(px(200.0)).height(px(32.0));
            button.overlay(shown.clone(), Placement::Below, menu)
        };
        panel().row().child(button(&shown)).child(button(&shown))
    });
    beside(&mut harness);
    both.set(true);
    harness.frame();
    let menus: Vec<_> = opened(&mut harness).iter().map(|one| one.id).collect();
    let [one, other] = menus[..] else {
        panic!("{} surfaces opened", menus.len());
    };
    for menu in [one, other] {
        harness.surface(menu).frame();
    }
    harness.frame();
    (harness, one, other)
}

#[test]
fn a_list_that_a_finger_flung_moves_its_own_menu_alone() {
    let (mut harness, one, other) = lists();
    let mut y = 50.0;
    harness.surface(one).event(touch(1, at(20.0, y)));
    for _ in 0..4 {
        harness.advance(Duration::from_millis(8));
        y -= 10.0;
        let position = at(20.0, y);
        let pointer = Pointer::touch(PointerId(1));
        let moved = InputEvent::PointerMoved { position, pointer };
        harness.surface(one).event(moved);
    }
    assert!(harness.surface(one).app().take_panning());
    harness.surface(one).event(lift(1, at(20.0, y)));
    assert!(harness.surface(one).app().is_animating());
    assert!(!harness.surface(other).app().is_animating());
    assert!(!harness.app().is_animating());
}

#[test]
fn a_menu_repaints_like_the_window_that_it_belongs_to() {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, panel);
    beside(&mut harness);
    let several = [Capability::SeveralWindows, Capability::Toplevel];
    let app = harness.app();
    app.set_capabilities(several.into_iter().chain([Capability::Popup]));
    let attributes = WindowAttributes::new().size(Size::new(400.0, 32.0));
    let window = harness.app().open_surface(attributes, move || {
        let menu = || panel().width(px(120.0)).height(px(90.0)).background(MENU);
        let button = panel().width(px(60.0)).height(px(32.0));
        panel().child(button.overlay(shown.clone(), Placement::Below, menu))
    });
    harness.app().take_window_changes();
    let mut surface = harness.surface(window.id());
    surface.app().set_repaint_mode(RepaintMode::Full);
    open.set(true);
    surface.frame();
    drop(surface);
    let menu = one(opened(&mut harness)).id;
    let mut menu = harness.surface(menu);
    menu.app().frame();
    assert!(menu.app().frame().full);
}

#[test]
fn a_menu_opens_again_before_the_app_drew_without_it() {
    let (mut bar, id) = with_menu();
    bar.harness
        .app()
        .set_surface_state(id, SurfaceState::Closed);
    bar.harness.click(at(20.0, 10.0));
    assert!(bar.open.get());
    bar.harness.frame();
    let again = one(opened(&mut bar.harness)).id;
    let mut menu = bar.harness.surface(again);
    menu.frame();
    assert_eq!(menu.pixel(60, 45), RED);
}

/// A list in `layer` with rows of 30 in it, as high as its room allows.
fn list_in(popups: bool, layer: Layer, placement: Placement) -> Harness {
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        let list = || {
            let rows = (0..20).map(|_| panel().shrink(0.0).width(px(100.0)).height(px(30.0)));
            let list = panel().column().overflow(Overflow::Scroll);
            list.max_height(pct(100.0)).children(rows)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay_in(layer, signal(true), placement, list)
    });
    beside(&mut harness);
    if !popups {
        harness.app().set_capabilities([Capability::SeveralWindows]);
    }
    harness.frame();
    harness
}

#[test]
fn what_never_leaves_its_window_takes_the_same_room_as_without_popups() {
    use {Layer::*, Placement::*};
    let layers = [Dialog, Floating, Toast].map(|layer| [(layer, Below), (layer, TopLeft)]);
    let corners = [Popup, Tooltip].map(|layer| [(layer, BottomRight), (layer, Cover)]);
    for (layer, placement) in layers.into_iter().chain(corners).flatten() {
        let mut with = list_in(true, layer, placement);
        let mut without = list_in(false, layer, placement);
        for (width, height) in [
            (400.0, 180.0),
            (390.0, 180.0),
            (390.0, 260.0),
            (300.0, 90.0),
        ] {
            for harness in [&mut with, &mut without] {
                let size = Size::new(width, height);
                harness.app().set_viewport(size, 1.0);
                harness.frame();
            }
            let (with, without) = (with.layout_dump(), without.layout_dump());
            assert_eq!(with, without, "{layer:?} {placement:?} at {height}");
        }
    }
}

#[test]
fn a_menu_that_its_window_cut_leaves_with_its_whole_height() {
    let (open, height) = (signal(false), signal(50.0f32));
    let (shown, high) = (open.clone(), height.clone());
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        let menu = move || {
            let high = high.clone();
            let content = panel().shrink(0.0).width(px(100.0));
            let content = content.height(move || px(high.get()));
            let menu = panel().column().overflow(Overflow::Scroll);
            menu.max_height(pct(100.0)).child(content)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        panel().child(button.overlay(shown, Placement::Below, menu))
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    height.set(600.0);
    harness.frame();
    assert!(
        opened(&mut harness).is_empty(),
        "an open menu does not jump"
    );
    harness.app().set_viewport(Size::new(400.0, 100.0), 1.0);
    harness.frame();
    assert_eq!(one(opened(&mut harness)).size, Size::new(100.0, 600.0));
}

/// A button and a clock in a window of 400 by `height`, and a list in `layer` whose
/// first row has the focus.
struct List {
    harness: Harness,
    open: RwSignal<bool>,
    offset: RwSignal<Point>,
    clock: RwSignal<f32>,
    /// How many rows of 30 come after the first one.
    rows: RwSignal<u8>,
}

fn focused_list(height: f32, layer: Layer, placement: Placement) -> List {
    let (open, offset) = (signal(false), signal(Point::default()));
    let (clock, rows) = (signal(10.0), signal(20));
    let (shown, scrolled) = (open.clone(), offset.clone());
    let (time, count) = (clock.clone(), rows.clone());
    let mut harness = Harness::new(400.0, height, 1.0, move || {
        let list = move || {
            let (read, write, count) = (scrolled.clone(), scrolled.clone(), count.clone());
            let first = panel().shrink(0.0).width(px(100.0)).height(px(30.0));
            let rest = panel().shrink(0.0).width(px(100.0));
            let rest = rest.height(move || px(30.0 * f32::from(count.get())));
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .max_height(pct(100.0))
                .scroll_offset(move || read.get())
                .on_reveal(move |offset| write.set(offset))
                .child(first.focusable().autofocus())
                .child(rest)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        let clock = panel().height(px(10.0)).width(move || px(time.get()));
        let button = button.overlay_in(layer, shown, placement, list);
        panel().row().child(button).child(clock)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    List {
        harness,
        open,
        offset,
        clock,
        rows,
    }
}

#[test]
fn a_menu_with_less_room_stays_where_it_was_scrolled_to() {
    let mut list = focused_list(32.0, Layer::Popup, Placement::Below);
    let menu = one(opened(&mut list.harness)).id;
    let mut surface = list.harness.surface(menu);
    surface.app().set_viewport(Size::new(100.0, 300.0), 1.0);
    surface.frame();
    drop(surface);
    list.offset.set(at(0.0, 15.0));
    list.harness.frame();
    list.clock.set(20.0);
    list.harness.frame();
    assert_eq!(list.offset.get(), at(0.0, 15.0), "only the clock changed");
    list.rows.set(30);
    list.harness.frame();
    assert_eq!(list.offset.get(), at(0.0, 15.0), "the list grew at its end");
    let wanted = list.harness.surface(menu).app().wanted_popup(MONITOR);
    let (_, wanted) = wanted.expect("it is a popup");
    assert_eq!(wanted, Size::new(100.0, 930.0));
}

#[test]
fn a_dialog_stays_where_it_was_scrolled_to() {
    let mut list = focused_list(200.0, Layer::Dialog, Placement::TopLeft);
    assert!(opened(&mut list.harness).is_empty() && list.open.get());
    list.offset.set(at(0.0, 15.0));
    list.harness.frame();
    list.clock.set(20.0);
    list.harness.frame();
    assert_eq!(list.offset.get(), at(0.0, 15.0), "only the clock changed");
}

#[test]
fn a_menu_that_comes_from_a_corner_is_as_high_as_one_that_opens_there() {
    let heights = [Placement::BottomRight, Placement::Below].map(|first| {
        let placement = signal(first);
        let (open, place) = (signal(false), placement.clone());
        let shown = open.clone();
        let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
            let menu = || {
                let content = panel().shrink(0.0).width(px(100.0)).height(px(600.0));
                let menu = panel().column().overflow(Overflow::Scroll);
                menu.max_height(pct(50.0)).child(content)
            };
            let button = panel().width(px(60.0)).height(px(32.0));
            panel().child(button.overlay(shown, move || place.get(), menu))
        });
        beside(&mut harness);
        open.set(true);
        harness.frame();
        placement.set(Placement::Below);
        harness.frame();
        one(opened(&mut harness)).size.height
    });
    assert_eq!(heights[0], heights[1]);
    assert!(heights[0] > 200.0, "half of the monitor");
}

#[test]
fn a_submenu_stays_when_the_surface_of_its_menu_fails() {
    let (open, sub, tip) = (signal(false), signal(true), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    open.set(true);
    harness.frame();
    let menu = opened(&mut harness)[0].id;
    let missing = SurfaceError::Unsupported(Capability::Popup);
    harness
        .app()
        .set_surface_state(menu, SurfaceState::Failed(missing));
    harness.frame();
    let again = one(opened(&mut harness));
    assert_eq!(again.parent, harness.app().root_surface());
    assert!(open.get() && sub.get());
    let mut surface = harness.surface(again.id);
    surface.frame();
    surface.assert_matches_full_repaint();
}

#[test]
fn a_menu_without_a_size_keeps_its_submenu() {
    let (open, sub, tip) = (signal(false), signal(true), signal(false));
    let mut harness = nested(&open, &sub, &tip);
    open.set(true);
    harness.frame();
    let menu = opened(&mut harness)[0].id;
    let mut surface = harness.surface(menu);
    surface.app().set_viewport(Size::default(), 1.0);
    surface.app().frame();
    assert!(open.get() && sub.get());
}

#[test]
fn a_menu_goes_back_when_popups_are_no_longer_there() {
    let (mut bar, id) = with_menu();
    let app = bar.harness.app();
    app.set_capabilities([Capability::SeveralWindows]);
    assert!(app.needs_frame());
    bar.harness.frame();
    assert_eq!(closed(&mut bar.harness), [id]);
    assert!(bar.open.get(), "it is open in its window");
    bar.harness.frame();
    assert_eq!(bar.harness.pixel(100, 20), RED);
    bar.harness.assert_matches_full_repaint();
}

#[test]
fn a_surface_goes_after_the_last_frame_of_its_menu() {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = || {
            let menu = panel().width(px(120.0)).height(px(90.0)).background(MENU);
            menu.opacity(1.0).exit(Spring::SMOOTH)
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown, Placement::Below, menu)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let menu = one(opened(&mut harness)).id;
    harness.surface(menu).frame();
    open.set(false);
    harness.frame();
    assert!(closed(&mut harness).is_empty(), "it fades first");
    assert!(
        !harness.app().is_animating(),
        "the window has no part in it"
    );
    let mut frames = 0;
    while harness
        .app()
        .surface_mut(menu)
        .is_some_and(|menu| menu.needs_frame() || menu.is_animating())
    {
        frames += 1;
        assert!(frames < 1000, "the fade ends");
        harness.advance(Duration::from_millis(16));
        harness.surface(menu).frame();
        if frames == 3 {
            let pixel = harness.surface(menu).pixel(60, 45).expect("it is inside");
            assert!(pixel[3] > 0 && pixel[3] < 255, "{pixel:?}");
        }
        harness.app().take_window_changes();
    }
    assert!(frames > 3);
    assert!(harness.app().surface_mut(menu).is_none());
}

#[test]
fn a_dropdown_in_a_popup_of_the_app_leaves_it() {
    let open = signal(false);
    let mut bar = bar(32.0);
    beside(&mut bar.harness);
    let place = PopupPlace::new(Rect::new(0.0, 0.0, 60.0, 32.0)).grab(true);
    let size = Size::new(200.0, 40.0);
    let attributes = WindowAttributes::new()
        .size(size)
        .role(SurfaceRole::Popup(place));
    let shown = open.clone();
    let popup = bar.harness.app().open_surface(attributes, move || {
        let list = || panel().width(px(100.0)).height(px(70.0)).background(MENU);
        let field = panel().width(px(80.0)).height(px(30.0));
        field.overlay(shown.clone(), Placement::Below, list)
    });
    bar.harness.app().take_window_changes();
    open.set(true);
    bar.harness.surface(popup.id()).frame();
    let list = one(opened(&mut bar.harness));
    assert_eq!(
        (list.parent, list.size),
        (popup.id(), Size::new(100.0, 70.0))
    );
    assert!(!list.place.grab, "the popup has the keyboard");
    let mut surface = bar.harness.surface(list.id);
    surface.frame();
    assert_eq!(surface.pixel(50, 35), RED);
    drop(surface);
    bar.harness
        .app()
        .set_surface_state(popup.id(), SurfaceState::Closed);
    assert_eq!(closed(&mut bar.harness), [list.id]);
}

#[test]
fn a_menu_beside_the_window_is_heard_once() {
    let open = signal(false);
    let shown = open.clone();
    let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
        let menu = || {
            let row = panel().width(px(120.0)).height(px(90.0));
            row.role(Role::MenuItem).accessible_label("Open")
        };
        let button = panel().width(px(60.0)).height(px(32.0));
        button.overlay(shown, Placement::Below, menu)
    });
    beside(&mut harness);
    open.set(true);
    harness.frame();
    let id = one(opened(&mut harness)).id;
    let names = |app: &mut App| {
        let nodes = app.semantics_nodes().into_iter();
        nodes.filter_map(|node| node.label).collect::<Vec<_>>()
    };
    assert_eq!(names(harness.app()), ["Open"]);
    let mut menu = harness.surface(id);
    assert!(menu.app().semantics_nodes().is_empty());
}

#[derive(Clone, Debug)]
enum Step {
    Hover(bool, f32, f32),
    Left(bool),
    Clock(f32),
    Toggle,
    Press(f32),
    Frame(bool),
    Scale(f32),
    /// The surface of the menu gets this size.
    Room(f32, f32),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (any::<bool>(), 0.0..140.0f32, 0.0..95.0f32).prop_map(|(menu, x, y)| Step::Hover(menu, x, y)),
        1 => any::<bool>().prop_map(Step::Left),
        1 => (1.0..200.0f32).prop_map(Step::Clock),
        1 => Just(Step::Toggle),
        1 => (0.0..90.0f32).prop_map(Step::Press),
        3 => any::<bool>().prop_map(Step::Frame),
        1 => prop_oneof![Just(1.0f32), Just(1.5), Just(2.0)].prop_map(Step::Scale),
        1 => (40.0..120.0f32, 40.0..90.0f32)
            .prop_map(|(width, height)| Step::Room(width.round(), height.round())),
    ]
}

/// What a window system and a person do to a menu.
#[derive(Clone, Debug)]
enum Turn {
    Toggle,
    /// The window gets this height.
    Window(f32),
    /// The surface of the menu gets this size.
    Room(f32, f32),
    /// The window system closes the menu, and with `true` the button opens it
    /// again before a frame.
    Closed(bool),
    Fails,
    Place(Placement),
    /// The window system has popups from now on, or has none.
    Popups(bool),
    /// A finger comes down on the menu and stays.
    Holds,
}

fn turn() -> impl Strategy<Value = Turn> {
    let places = [Placement::Below, Placement::After, Placement::BottomRight];
    prop_oneof![
        3 => Just(Turn::Toggle),
        2 => (32.0..220.0f32).prop_map(|height| Turn::Window(height.round())),
        2 => (50.0..120.0f32, 40.0..90.0f32)
            .prop_map(|(width, height)| Turn::Room(width.round(), height.round())),
        2 => any::<bool>().prop_map(Turn::Closed),
        1 => Just(Turn::Fails),
        2 => prop::sample::select(places.to_vec()).prop_map(Turn::Place),
        1 => any::<bool>().prop_map(Turn::Popups),
        2 => Just(Turn::Holds),
    ]
}

/// Returns a place in a surface of this size where the menu shows.
fn red_in(size: Size, pixel: impl Fn(u32, u32) -> Option<[u8; 4]>) -> Option<Point> {
    let rows = (4..size.height as u32).step_by(4);
    let mut places = rows.flat_map(|y| (4..size.width as u32).step_by(4).map(move |x| (x, y)));
    let (x, y) = places.find(|&(x, y)| pixel(x, y) == RED)?;
    Some(at(x as f32, y as f32))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn both_surfaces_always_show_what_a_full_repaint_shows(
        steps in proptest::collection::vec(step(), 1..40),
    ) {
        let mut bar = bar(32.0);
        beside(&mut bar.harness);
        let mut menu: Option<(SurfaceId, Size)> = None;
        for step in steps.into_iter().chain([Step::Frame(false), Step::Frame(true)]) {
            match step {
                Step::Hover(true, x, y) if let Some((id, _)) = menu => {
                    bar.harness.surface(id).event(InputEvent::pointer_moved(at(x, y)));
                }
                Step::Hover(_, x, y) => bar.harness.move_to(at(x, y)),
                Step::Left(true) if let Some((id, _)) = menu => {
                    bar.harness.surface(id).event(InputEvent::pointer_left());
                }
                Step::Left(_) => bar.harness.event(InputEvent::pointer_left()),
                Step::Clock(width) => bar.clock.set(width),
                Step::Toggle => bar.open.update(|open| *open = !*open),
                Step::Press(y) => {
                    if let Some((id, _)) = menu {
                        bar.harness.surface(id).click(at(20.0, y));
                    }
                }
                Step::Scale(scale) => {
                    if let Some((id, size)) = menu {
                        bar.harness.surface(id).app().set_viewport(size, scale);
                    }
                }
                Step::Room(width, height) => {
                    if let Some((id, _)) = menu {
                        let room = Size::new(width, height);
                        bar.harness.surface(id).app().set_viewport(room, 1.0);
                    }
                }
                Step::Frame(true) if let Some((id, _)) = menu => {
                    let mut surface = bar.harness.surface(id);
                    surface.frame();
                    surface.assert_matches_full_repaint();
                }
                Step::Frame(_) => {
                    bar.harness.frame();
                    bar.harness.assert_matches_full_repaint();
                }
            }
            for change in bar.harness.app().take_window_changes() {
                match change {
                    WindowChange::Open { surface, attributes, .. } => {
                        prop_assert!(menu.is_none(), "one menu, one surface");
                        menu = Some((surface, attributes.size));
                    }
                    WindowChange::Closed(id) => {
                        prop_assert_eq!(menu.take().map(|(id, _)| id), Some(id));
                    }
                    _ => {}
                }
            }
        }
        let shows = menu.is_some();
        prop_assert_eq!(shows, bar.open.get());
    }

    #[test]
    fn an_open_menu_shows_in_one_place_and_takes_its_taps(
        turns in proptest::collection::vec(turn(), 1..25),
    ) {
        let (open, placement, taps) = (signal(false), signal(Placement::Below), signal(0));
        let (shown, place, count) = (open.clone(), placement.clone(), taps.clone());
        let mut harness = Harness::new(400.0, 32.0, 1.0, move || {
            let menu = move || {
                let count = count.clone();
                let menu = panel().width(px(120.0)).height(px(90.0)).background(MENU);
                menu.on_press(move || count.update(|count| *count += 1))
            };
            let button = panel().width(px(60.0)).height(px(32.0));
            panel().child(button.overlay(shown, move || place.get(), menu))
        });
        beside(&mut harness);
        let mut window = Size::new(400.0, 32.0);
        let mut menu: Option<(SurfaceId, Size)> = None;
        let mut held: Option<(Option<SurfaceId>, Point)> = None;
        for turn in turns {
            match turn {
                Turn::Toggle => open.update(|open| *open = !*open),
                Turn::Window(height) => {
                    window.height = height;
                    harness.app().set_viewport(window, 1.0);
                }
                Turn::Room(width, height) => {
                    if let Some((id, size)) = &mut menu {
                        *size = Size::new(width, height);
                        harness.surface(*id).app().set_viewport(*size, 1.0);
                    }
                }
                Turn::Closed(again) => {
                    if let Some((id, _)) = menu.take() {
                        harness.app().set_surface_state(id, SurfaceState::Closed);
                        prop_assert!(!open.get());
                        open.set(again);
                    }
                }
                Turn::Fails => {
                    if let Some((id, _)) = menu.take() {
                        let error = SurfaceError::Unsupported(Capability::Popup);
                        harness.app().set_surface_state(id, SurfaceState::Failed(error));
                        prop_assert!(open.get());
                    }
                }
                Turn::Place(to) => placement.set(to),
                Turn::Popups(there) => {
                    let several = [Capability::SeveralWindows, Capability::Popup];
                    let there = several.into_iter().take(1 + usize::from(there));
                    harness.app().set_capabilities(there);
                }
                Turn::Holds => {}
            }
            let holds = matches!(turn, Turn::Holds);
            harness.frame();
            for change in harness.app().take_window_changes() {
                match change {
                    WindowChange::Open { surface, attributes, .. } => {
                        prop_assert!(menu.is_none(), "one menu, one surface");
                        menu = Some((surface, attributes.size));
                    }
                    WindowChange::Closed(id) => {
                        prop_assert_eq!(menu.take().map(|(id, _)| id), Some(id));
                    }
                    _ => {}
                }
            }
            harness.frame();
            let inside = red_in(window, |x, y| harness.pixel(x, y));
            let outside = menu.map(|(id, size)| {
                let mut surface = harness.surface(id);
                surface.frame();
                surface.assert_matches_full_repaint();
                red_in(size, |x, y| surface.pixel(x, y))
            });
            prop_assert_eq!(inside.is_some(), open.get() && menu.is_none());
            prop_assert_eq!(outside.is_some(), open.get() && menu.is_some());
            let on = menu.map(|(id, _)| id);
            let mut send = |to, event| match to {
                Some(id) => harness.surface(id).event(event),
                None => harness.event(event),
            };
            if let Some((surface, position)) = held.take()
                && (surface.is_none() || surface == on)
            {
                send(surface, lift(9, position));
            }
            if !open.get() {
                continue;
            }
            let spot = inside.or(outside.flatten());
            let position = spot.expect("an open menu shows");
            if holds {
                send(on, touch(9, position));
                held = Some((on, position));
                continue;
            }
            let before = taps.get();
            send(on, touch(1, position));
            send(on, lift(1, position));
            prop_assert_eq!(taps.get(), before + 1, "a tap on what shows arrives");
        }
    }
}
