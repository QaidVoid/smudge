//! The window frame: what its title bar, its buttons and its edges ask the
//! window system for, and how it follows the state of the window.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, Modifiers, PointerButton};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{WritingDirection, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, ColorValue};
use smudge_core::widget::panel;
use smudge_core::window::{
    Capability, Cursor, ResizeEdge, TiledEdges, WindowCommand, WindowShape, WindowState,
};
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_input};
use smudge_widgets::{
    WindowButton, button, column, scroll, title_area, title_bar, window_button,
    window_button_with_icon, window_frame,
};

const WIDTH: f32 = 240.0;
const HEIGHT: f32 = 140.0;

const NOTHING_TILED: TiledEdges = TiledEdges {
    top: false,
    right: false,
    bottom: false,
    left: false,
};

/// A window that shows `build` under the title "Notes", on a window system
/// that can do everything a frame asks for.
fn window<E: IntoElement>(build: impl FnOnce() -> E) -> Harness {
    window_of(WIDTH, build)
}

/// Such a window with another width.
fn window_of<E: IntoElement>(width: f32, build: impl FnOnce() -> E) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::with_clear_color(width, HEIGHT, 1.0, ColorToken::WINDOW, build);
    harness.app().set_window_title("Notes");
    harness.app().set_capabilities([
        Capability::Maximize,
        Capability::Minimize,
        Capability::WindowMenu,
    ]);
    harness.settle();
    harness.frame();
    harness
}

/// A framed window whose content covers what the frame leaves it.
fn framed() -> Harness {
    window(|| window_frame(content()))
}

fn content() -> impl IntoElement {
    panel()
        .grow(1.0)
        .role(Role::Group)
        .accessible_label("Content")
        .padding(px(8.0))
        .child(label("Milk, eggs"))
}

fn report(harness: &mut Harness, state: WindowState) {
    let state = state.with_size(Size::new(WIDTH, HEIGHT));
    harness.app().set_window_state(state);
    harness.settle();
    harness.frame();
}

/// Presses the primary button at `at` and returns what the window was asked
/// for by then.
fn press(harness: &mut Harness, at: Point) -> Vec<WindowCommand> {
    harness.move_to(at);
    harness.button_down(at);
    let asked = commands(harness);
    harness.button_up(at);
    asked
}

fn commands(harness: &mut Harness) -> Vec<WindowCommand> {
    let commands = harness.app().take_window_commands().into_iter();
    commands.map(|(_, command)| command).collect()
}

/// Returns the names of the buttons the frame shows, in order.
fn buttons(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes().into_iter();
    nodes
        .filter(|node| node.role == Role::Button)
        .filter_map(|node| node.label)
        .collect()
}

fn named(harness: &mut Harness, name: &str) -> SemanticsNode {
    let mut nodes = harness.app().semantics_nodes().into_iter();
    nodes
        .find(|node| node.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the window shows {name:?}"))
}

fn middle(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    }
}

/// A point on the title, away from the buttons.
const TITLE: Point = Point { x: 60.0, y: 20.0 };

/// Points on the edges and corners with the resize each one starts. A corner
/// reaches along both of its edges.
const EDGES: [(f32, f32, ResizeEdge); 12] = [
    (WIDTH / 2.0, 0.5, ResizeEdge::North),
    (WIDTH / 2.0, HEIGHT - 0.5, ResizeEdge::South),
    (0.5, HEIGHT / 2.0, ResizeEdge::West),
    (WIDTH - 0.5, HEIGHT / 2.0, ResizeEdge::East),
    (12.0, 0.5, ResizeEdge::NorthWest),
    (0.5, 12.0, ResizeEdge::NorthWest),
    (WIDTH - 12.0, 0.5, ResizeEdge::NorthEast),
    (WIDTH - 0.5, 12.0, ResizeEdge::NorthEast),
    (12.0, HEIGHT - 0.5, ResizeEdge::SouthWest),
    (0.5, HEIGHT - 12.0, ResizeEdge::SouthWest),
    (WIDTH - 12.0, HEIGHT - 0.5, ResizeEdge::SouthEast),
    (WIDTH - 0.5, HEIGHT - 12.0, ResizeEdge::SouthEast),
];

#[test]
fn every_edge_and_corner_resizes_in_its_own_direction() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let mut harness = framed();
        harness.app().set_writing_direction(direction);
        harness.frame();
        for (x, y, edge) in EDGES {
            let at = Point { x, y };
            harness.move_to(at);
            assert_eq!(
                harness.app().cursor(),
                Cursor::Resize(edge),
                "the pointer shows the resize at {at:?}, {direction:?}"
            );
            assert_eq!(
                press(&mut harness, at),
                [WindowCommand::Resize(edge)],
                "a press at {at:?}, {direction:?}"
            );
        }
    }
}

#[test]
fn a_window_that_cannot_change_its_size_has_no_edges_to_pull() {
    let floating = WindowState::default();
    let mut harness = framed();
    for state in [
        floating.with_maximized(true),
        floating.with_fullscreen(true),
        floating.with_resizable(false),
    ] {
        report(&mut harness, state);
        for (x, y, _) in EDGES {
            let asked = press(&mut harness, Point { x, y });
            assert!(
                !matches!(asked[..], [WindowCommand::Resize(_)]),
                "{state:?} at {x}, {y}: {asked:?}"
            );
        }
    }
    report(&mut harness, floating);
    assert_eq!(
        press(&mut harness, Point { x: 1.0, y: 70.0 }),
        [WindowCommand::Resize(ResizeEdge::West)],
        "the edges are back with the floating window"
    );
}

/// The four sides with the tiled edges, the resize and a point on each.
fn sides() -> [(TiledEdges, ResizeEdge, Point); 4] {
    let none = NOTHING_TILED;
    let at = |x, y| Point { x, y };
    [
        (
            TiledEdges { top: true, ..none },
            ResizeEdge::North,
            at(WIDTH / 2.0, 0.5),
        ),
        (
            TiledEdges {
                right: true,
                ..none
            },
            ResizeEdge::East,
            at(WIDTH - 0.5, HEIGHT / 2.0),
        ),
        (
            TiledEdges {
                bottom: true,
                ..none
            },
            ResizeEdge::South,
            at(WIDTH / 2.0, HEIGHT - 0.5),
        ),
        (
            TiledEdges { left: true, ..none },
            ResizeEdge::West,
            at(0.5, HEIGHT / 2.0),
        ),
    ]
}

#[test]
fn a_tiled_side_has_no_border_and_no_resize_while_the_others_keep_theirs() {
    let mut harness = framed();
    let border = Some([0xcc, 0xcc, 0xcc, 255]);
    for (tiled, _, _) in sides() {
        report(&mut harness, WindowState::default().with_tiled(tiled));
        for (side, edge, at) in sides() {
            let is_tiled = side == tiled;
            let shown = harness.pixel(at.x as u32, at.y as u32);
            assert_eq!(
                shown == border,
                !is_tiled,
                "the border on {edge:?} with {tiled:?}"
            );
            let asked = press(&mut harness, at);
            assert_eq!(
                asked == [WindowCommand::Resize(edge)],
                !is_tiled,
                "a press on {edge:?} with {tiled:?} asked for {asked:?}"
            );
        }
    }
}

#[test]
fn the_untiled_edge_beside_a_tiled_one_resizes_up_to_its_end() {
    let mut harness = framed();
    let tiled = TiledEdges {
        left: true,
        ..NOTHING_TILED
    };
    report(&mut harness, WindowState::default().with_tiled(tiled));
    assert_eq!(
        press(&mut harness, Point { x: 2.0, y: 1.0 }),
        [WindowCommand::Resize(ResizeEdge::North)]
    );
}

/// Drags with the primary button from `at` far enough to mean it, and returns
/// what the window was asked for. The window system takes the press then.
fn drag(harness: &mut Harness, at: Point) -> Vec<WindowCommand> {
    harness.move_to(at);
    harness.button_down(at);
    let early = commands(harness);
    assert_eq!(early, [], "a press alone moves nothing");
    harness.move_to(Point {
        x: at.x + 6.0,
        ..at
    });
    let asked = commands(harness);
    harness.app().release_press();
    asked
}

#[test]
fn a_drag_on_the_title_moves_the_window_and_a_click_does_not() {
    let mut harness = framed();
    assert_eq!(press(&mut harness, TITLE), []);
    harness.move_to(Point { x: 90.0, ..TITLE });
    assert_eq!(commands(&mut harness), [], "nothing is held any more");
    harness.advance(Duration::from_secs(1));
    assert_eq!(drag(&mut harness, TITLE), [WindowCommand::Move]);

    let button = middle(named(&mut harness, "Minimize").bounds);
    assert_eq!(drag(&mut harness, button), [], "a button is no handle");
}

#[test]
fn a_second_press_on_the_title_maximizes_the_window() {
    let mut harness = framed();
    assert_eq!(press(&mut harness, TITLE), []);
    harness.advance(Duration::from_millis(200));
    assert_eq!(press(&mut harness, TITLE), [WindowCommand::ToggleMaximize]);
    harness.advance(Duration::from_millis(100));
    assert_eq!(press(&mut harness, TITLE), [], "a third press begins anew");
    harness.advance(Duration::from_millis(500));
    assert_eq!(press(&mut harness, TITLE), [], "a slow one does nothing");
    let elsewhere = Point {
        x: TITLE.x + 30.0,
        ..TITLE
    };
    assert_eq!(press(&mut harness, elsewhere), [], "nor does one elsewhere");
}

#[test]
fn only_a_whole_click_of_a_window_at_rest_starts_a_double_click() {
    let place = |x| WindowState::default().with_position(Some(Point { x, y: 0.0 }));
    let mut harness = framed();
    report(&mut harness, place(0.0));
    harness.move_to(TITLE);
    harness.button_down(TITLE);
    harness.app().release_press();
    harness.button_up(TITLE);
    harness.advance(Duration::from_millis(100));
    assert_eq!(press(&mut harness, TITLE), [], "the first was cancelled");

    report(&mut harness, place(50.0));
    harness.advance(Duration::from_millis(100));
    assert_eq!(press(&mut harness, TITLE), [], "the window has moved");
    harness.advance(Duration::from_millis(100));
    assert_eq!(press(&mut harness, TITLE), [WindowCommand::ToggleMaximize]);
}

#[test]
fn grabbing_the_title_again_right_after_a_drag_does_not_maximize() {
    let mut harness = framed();
    assert_eq!(drag(&mut harness, TITLE), [WindowCommand::Move]);
    harness.advance(Duration::from_millis(100));
    assert_eq!(drag(&mut harness, TITLE), [WindowCommand::Move]);
}

#[test]
fn a_resting_finger_opens_the_menu_and_a_moving_one_drags_the_window() {
    let mut harness = framed();
    harness.touch_down(1, TITLE);
    harness.advance(Duration::from_millis(600));
    harness.frame();
    assert_eq!(commands(&mut harness), [WindowCommand::ShowMenu(TITLE)]);
    harness.touch_move(1, Point { x: 90.0, ..TITLE });
    assert_eq!(commands(&mut harness), [], "the menu has the finger");
    harness.touch_up(1, Point { x: 90.0, ..TITLE });

    harness.advance(Duration::from_secs(1));
    harness.touch_down(2, TITLE);
    harness.touch_move(2, Point { x: 75.0, ..TITLE });
    assert_eq!(commands(&mut harness), [WindowCommand::Move]);
}

#[test]
fn a_finger_that_rests_on_a_button_of_the_bar_opens_no_menu() {
    let mut harness = framed();
    harness.touch_down(1, TITLE);
    harness.touch_cancel(1);
    let close = middle(named(&mut harness, "Close").bounds);
    harness.touch_down(1, close);
    harness.advance(Duration::from_millis(600));
    harness.frame();
    assert_eq!(commands(&mut harness), []);
}

#[test]
fn a_window_that_cannot_be_maximized_only_moves() {
    let mut harness = framed();
    let twice = |harness: &mut Harness| {
        harness.advance(Duration::from_secs(1));
        [press(harness, TITLE), press(harness, TITLE)].concat()
    };
    report(&mut harness, WindowState::default().with_resizable(false));
    assert_eq!(buttons(&mut harness), ["Minimize", "Close"]);
    assert_eq!(twice(&mut harness), []);
    assert_eq!(drag(&mut harness, TITLE), [WindowCommand::Move]);

    report(&mut harness, WindowState::default());
    harness.app().set_capabilities([Capability::Minimize]);
    harness.settle();
    harness.frame();
    assert_eq!(buttons(&mut harness), ["Minimize", "Close"]);
    assert_eq!(twice(&mut harness), []);
}

#[test]
fn the_close_button_stays_whole_in_a_narrow_window() {
    for width in [70.0, 100.0] {
        let mut harness = window_of(width, || window_frame(content()));
        let close = named(&mut harness, "Close").bounds;
        assert_eq!(close.width(), 34.0, "at {width}");
        assert!(close.x1 <= width, "{close:?} at {width}");
    }
}

#[test]
fn a_secondary_press_on_the_title_opens_the_window_menu_at_the_pointer() {
    let mut harness = window(|| {
        panel()
            .column()
            .padding(px(10.0))
            .child(title_bar())
            .child(panel().height(px(40.0)))
    });
    let at = Point { x: 60.0, y: 25.0 };
    harness.move_to(at);
    harness.event(InputEvent::pointer_down(at, PointerButton::Secondary));
    harness.event(InputEvent::pointer_up(at, PointerButton::Secondary));
    assert_eq!(commands(&mut harness), [WindowCommand::ShowMenu(at)]);
}

#[test]
fn a_scrolled_bar_opens_the_window_menu_at_the_pointer() {
    let mut harness = window(|| {
        scroll(
            column()
                .child(panel().height(px(40.0)).shrink(0.0))
                .child(title_bar())
                .child(panel().height(px(400.0)).shrink(0.0)),
        )
        .grow(1.0)
    });
    let at = Point { x: 60.0, y: 35.0 };
    harness.move_to(at);
    let delta = Point { x: 0.0, y: 20.0 };
    harness.event(InputEvent::Wheel { delta });
    harness.frame();
    harness.event(InputEvent::pointer_down(at, PointerButton::Secondary));
    assert_eq!(commands(&mut harness), [WindowCommand::ShowMenu(at)]);
}

#[test]
fn the_buttons_follow_the_state_of_the_window_and_what_its_system_can_do() {
    let mut harness = framed();
    assert_eq!(buttons(&mut harness), ["Minimize", "Maximize", "Close"]);
    for (name, command) in [
        ("Minimize", WindowCommand::Minimize),
        ("Maximize", WindowCommand::ToggleMaximize),
        ("Close", WindowCommand::Close),
    ] {
        let at = middle(named(&mut harness, name).bounds);
        harness.click(at);
        assert_eq!(
            commands(&mut harness),
            [command],
            "{name} asks for one thing, and the window does not move"
        );
    }

    report(&mut harness, WindowState::default().with_maximized(true));
    assert_eq!(buttons(&mut harness), ["Minimize", "Restore", "Close"]);

    harness.app().set_capabilities([]);
    harness.settle();
    harness.frame();
    assert_eq!(buttons(&mut harness), ["Close"]);
}

#[test]
fn a_fullscreen_window_shows_only_its_content() {
    let mut harness = framed();
    report(&mut harness, WindowState::default().with_fullscreen(true));
    assert_eq!(buttons(&mut harness), [""; 0]);
    assert_eq!(
        named(&mut harness, "Content").bounds,
        Rect {
            x0: 0.0,
            y0: 0.0,
            x1: WIDTH,
            y1: HEIGHT,
        }
    );
}

#[test]
fn a_fullscreen_window_hides_any_bar() {
    let mut harness = window(|| window_frame(content()).title_bar(button("Search")));
    assert_eq!(buttons(&mut harness), ["Search"]);
    report(&mut harness, WindowState::default().with_fullscreen(true));
    assert_eq!(buttons(&mut harness), [""; 0]);
    assert_eq!(named(&mut harness, "Content").bounds.y0, 0.0);
}

#[test]
fn the_border_of_a_fixed_size_window_keeps_the_focus_and_covers_no_content() {
    let presses = Rc::new(Cell::new(0));
    let count = Rc::clone(&presses);
    let mut harness = window(move || {
        let inside = button("Inside").on_press(move || count.set(count.get() + 1));
        window_frame(inside.width(px(100.0)).height(px(60.0)))
    });
    report(&mut harness, WindowState::default().with_resizable(false));
    harness.press_key(Key::Tab);
    harness.frame();
    let inside = named(&mut harness, "Inside");
    assert!(inside.focused);
    for (x, y, _) in EDGES {
        let at = Point { x, y };
        harness.move_to(at);
        assert_eq!(harness.app().cursor(), Cursor::Default, "at {at:?}");
        assert_eq!(press(&mut harness, at), [], "at {at:?}");
        harness.frame();
        assert!(named(&mut harness, "Inside").focused, "a press at {at:?}");
    }
    let first = Point {
        x: inside.bounds.x0 + 0.5,
        y: middle(inside.bounds).y,
    };
    assert!(first.x < 2.0, "the content starts beside the border");
    press(&mut harness, first);
    assert_eq!(presses.get(), 1);
}

#[test]
fn the_frame_takes_neither_the_focus_nor_a_tab_stop() {
    let mut harness = window(|| window_frame(button("Inside")));
    harness.press_key(Key::Tab);
    harness.frame();
    assert!(named(&mut harness, "Inside").focused);
    harness.press_key(Key::Tab);
    harness.frame();
    assert!(
        named(&mut harness, "Inside").focused,
        "Tab stays in the content"
    );
    for at in [TITLE, middle(named(&mut harness, "Minimize").bounds)] {
        press(&mut harness, at);
        harness.frame();
        assert!(named(&mut harness, "Inside").focused, "a press at {at:?}");
    }
}

#[test]
fn an_app_arranges_a_title_bar_of_its_own() {
    let asked = Rc::new(Cell::new(0));
    let count = Rc::clone(&asked);
    let mut harness = window(move || {
        let close = window_button_with_icon(WindowButton::Close, label("Bye"))
            .on_press(move || count.set(count.get() + 1));
        let bar = title_area()
            .child(close)
            .child(window_button(WindowButton::Maximize))
            .child(label("Mine"))
            .child(button("Search"));
        window_frame(content()).title_bar(bar)
    });
    assert_eq!(buttons(&mut harness), ["Close", "Maximize", "Search"]);
    let close = named(&mut harness, "Close").bounds;
    harness.click(middle(close));
    assert_eq!(asked.get(), 1);
    assert_eq!(commands(&mut harness), [], "the window stays open");

    let beside = named(&mut harness, "Maximize").bounds;
    let title = Point {
        x: beside.x1 + 10.0,
        ..middle(beside)
    };
    assert_eq!(drag(&mut harness, title), [WindowCommand::Move]);
    harness.advance(Duration::from_secs(1));
    press(&mut harness, title);
    assert_eq!(press(&mut harness, title), [WindowCommand::ToggleMaximize]);
}

#[test]
fn a_new_title_repaints_only_the_bar() {
    let mut harness = framed();
    harness.app().set_window_title("Groceries");
    let damage = harness.frame().damage;
    assert!(!damage.is_empty());
    let content = named(&mut harness, "Content").bounds;
    for changed in damage {
        assert!(
            (changed.y + changed.height) as f32 <= content.y0,
            "{changed:?} reaches into the content at {content:?}"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn one_rule_of_an_app_is_right_in_every_state_of_the_window() {
    let red = Some([0xff, 0, 0, 255]);
    let bar = Some([0x10, 0x20, 0x30, 255]);
    let mut harness = framed();
    let sheet = Stylesheet::parse(
        "app.css",
        "window-frame {
             --frame-border-width: 8px;
             --frame-border-color: #ff0000;
             --frame-padding: 0;
         }
         title-bar { background: #102030; color: #ffffff; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    report(&mut harness, WindowState::default());
    for (_, edge, at) in sides() {
        assert_eq!(harness.pixel(at.x as u32, at.y as u32), red, "{edge:?}");
    }
    assert_eq!(harness.pixel(100, 9), bar);
    let inside = Point { x: 7.0, y: 70.0 };
    assert_eq!(
        press(&mut harness, inside),
        [WindowCommand::Resize(ResizeEdge::West)],
        "the whole border resizes"
    );

    let whitest = |harness: &mut Harness| {
        let pixels = (20..80).flat_map(|x| (10..38).map(move |y| (x, y)));
        let red = |(x, y)| harness.pixel(x, y).map(|[red, ..]| red);
        pixels.filter_map(red).max()
    };
    let active = whitest(&mut harness);
    harness.event(InputEvent::WindowFocus(false));
    harness.frame();
    assert_eq!(harness.pixel(100, 9), bar);
    assert!(whitest(&mut harness) < active, "the title still fades");

    for (tiled, edge, at) in sides() {
        report(&mut harness, WindowState::default().with_tiled(tiled));
        assert_ne!(harness.pixel(at.x as u32, at.y as u32), red, "{edge:?}");
    }
    for state in [
        WindowState::default().with_maximized(true),
        WindowState::default().with_fullscreen(true),
    ] {
        report(&mut harness, state);
        for (_, edge, at) in sides() {
            assert_ne!(harness.pixel(at.x as u32, at.y as u32), red, "{edge:?}");
        }
    }
}

#[test]
fn a_bar_that_is_all_of_its_surface_tells_the_active_window_apart() {
    let mut harness = window(title_bar);
    let mut ink = |active| {
        harness.event(InputEvent::WindowFocus(active));
        harness.frame();
        let pixels = (0..WIDTH as u32).flat_map(|x| (0..HEIGHT as u32).map(move |y| (x, y)));
        let darkness = |(x, y)| harness.pixel(x, y).map(|[red, ..]| red);
        pixels.filter_map(darkness).min()
    };
    let active = ink(true);
    assert!(ink(false) > active, "the title and the buttons fade");
}

/// A frame in `scheme` and `state`, and in front of the other windows or not.
fn picture(scheme: ColorScheme, state: WindowState, active: bool) -> Vec<u8> {
    let mut harness = framed();
    harness.app().set_color_scheme(Some(scheme));
    harness.event(InputEvent::WindowFocus(active));
    report(&mut harness, state);
    harness.assert_matches_full_repaint();
    harness.png()
}

#[test]
fn an_active_frame_in_the_light_theme() {
    let state = WindowState::default();
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Light, state, true));
}

#[test]
fn an_active_frame_in_the_dark_theme() {
    let state = WindowState::default();
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Dark, state, true));
}

#[test]
fn an_inactive_frame_in_the_light_theme() {
    let state = WindowState::default();
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Light, state, false));
}

#[test]
fn an_inactive_frame_in_the_dark_theme() {
    let state = WindowState::default();
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Dark, state, false));
}

#[test]
fn a_maximized_frame_in_the_light_theme() {
    let state = WindowState::default().with_maximized(true);
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Light, state, true));
}

#[test]
fn a_maximized_frame_in_the_dark_theme() {
    let state = WindowState::default().with_maximized(true);
    insta::assert_binary_snapshot!(".png", picture(ColorScheme::Dark, state, true));
}

#[test]
fn a_frame_tiled_on_each_side_in_both_themes() {
    for (scheme, theme) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        for (tiled, side, _) in sides() {
            let state = WindowState::default().with_tiled(tiled);
            let name = format!("tiled_{side:?}_{theme}").to_lowercase();
            insta::assert_binary_snapshot!(&format!("{name}.png"), picture(scheme, state, true));
        }
    }
}

/// A frame around nothing, with a bar without a look, in a window that starts from
/// `clear`.
fn hollow(clear: Color) -> Harness {
    TextSystem::bundled_only().install();
    Harness::with_clear_color(WIDTH, HEIGHT, 1.0, clear, || {
        window_frame(panel()).title_bar(panel().height(px(30.0)))
    })
}

#[test]
fn a_translucent_frame_counts_once_around_the_title_and_the_content() {
    let mut harness = hollow(Color::WHITE);
    let rules = "window-frame { --frame-background: rgba(255, 0, 0, 0.5); }";
    let sheet = Stylesheet::parse("frame", rules);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    let (right, bottom) = (WIDTH as u32 - 3, HEIGHT as u32 - 3);
    for active in [true, false] {
        harness.event(InputEvent::WindowFocus(active));
        harness.frame();
        for (x, y) in [
            (2, 2),
            (100, 2),
            (right, 2),
            (2, 20),
            (100, 20),
            (right, 20),
            (2, 80),
            (right, 80),
            (2, bottom),
            (100, bottom),
        ] {
            let pixel = harness.pixel(x, y).expect("a pixel of the frame");
            let near = |(one, other): (u8, u8)| one.abs_diff(other) <= 1;
            assert!(
                pixel.into_iter().zip([255, 127, 127, 255]).all(near),
                "{pixel:?} at {x} {y}, active {active}"
            );
        }
    }
}

#[test]
fn the_window_shows_behind_the_content_of_a_frame() {
    let green = Color::rgb(0, 200, 0);
    for (clear, wanted) in [(green, [0, 200, 0, 255]), (Color::TRANSPARENT, [0; 4])] {
        let mut harness = hollow(clear);
        for active in [true, false] {
            harness.event(InputEvent::WindowFocus(active));
            harness.frame();
            for (x, y) in [(6, 36), (120, 80), (234, 134)] {
                let pixel = harness.pixel(x, y);
                assert_eq!(pixel, Some(wanted), "at {x} {y}, active {active}");
            }
            let frame = harness.pixel(2, 80).expect("a pixel of the frame");
            assert!(frame[3] == 255 && frame != wanted, "the frame is solid");
        }
    }
}

#[test]
fn a_frame_that_comes_later_keeps_what_a_person_did() {
    let text = RwSignal::new(String::new());
    let typed = text.clone();
    let mut harness = window(move || {
        let rows = (0..12).map(|at| {
            let row = panel().height(px(20.0)).role(Role::Group);
            row.accessible_label(format!("Row {at}"))
        });
        column()
            .grow(1.0)
            .width(pct(100.0))
            .child(text_input(typed).width(px(120.0)).autofocus())
            .child(button("Shopping"))
            .child(scroll(column().children(rows)).grow(1.0).width(pct(100.0)))
    });
    harness.type_text("Milk, eggs");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..4 {
        harness.press_key_with(Key::ArrowLeft, shift);
    }
    harness.event(InputEvent::ModifiersChanged(Modifiers::default()));
    harness.move_to(Point { x: 40.0, y: 120.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 50.0 },
    });
    harness.settle();
    let row = |harness: &mut Harness| {
        let list = named(harness, "Row 3").bounds.y0;
        list - named(harness, "Shopping").bounds.y0
    };
    let scrolled = row(&mut harness);
    assert!(scrolled < 60.0, "the list scrolled");
    let focused = harness.app().focused();
    assert!(focused.is_some());

    let frame = || Some(Rc::new(|content| window_frame(content).into_any()) as Rc<dyn Fn(_) -> _>);
    for (frame, new, wanted) in [
        (frame(), "bread", "Milk, bread"),
        (None, "!", "Milk, bread!"),
    ] {
        let is_framed = frame.is_some();
        harness.app().set_window_frame(frame);
        harness.settle();
        harness.assert_matches_full_repaint();
        assert_eq!(harness.app().focused(), focused);
        assert_eq!(row(&mut harness), scrolled, "the list scrolled");
        assert_eq!(buttons(&mut harness).contains(&"Close".into()), is_framed);
        harness.type_text(new);
        assert_eq!(text.read(Clone::clone), wanted);
    }
}

/// A window with the frame that its shadow surrounds.
fn floating() -> Harness {
    let mut harness = window(content);
    let frame: Rc<dyn Fn(_) -> _> = Rc::new(|content| window_frame(content).floating().into_any());
    harness.app().set_window_frame(Some(frame));
    report(&mut harness, WindowState::default());
    harness
}

fn shape(harness: &mut Harness) -> Option<Rc<WindowShape>> {
    harness.app().frame_shape().borrow().clone()
}

#[test]
fn a_floating_frame_is_round_and_has_a_weaker_shadow_without_the_focus() {
    let mut harness = floating();
    harness.event(InputEvent::WindowFocus(true));
    harness.frame();
    let active = shape(&mut harness).expect("a shape");
    assert_eq!(active.corners, Corners::all(15.0));
    harness.event(InputEvent::WindowFocus(false));
    harness.frame();
    let idle = shape(&mut harness).expect("a shape");
    assert_eq!(idle.corners, active.corners);
    let dark = |shape: &WindowShape| -> u32 {
        let each = shape.shadows.iter().map(|shadow| match shadow.color {
            ColorValue::Literal(color) => u32::from(color.a),
            _ => panic!("the color is resolved"),
        });
        each.sum()
    };
    assert!(dark(&idle) > 0 && dark(&idle) < dark(&active));

    report(&mut harness, WindowState::default().with_active(true));
    assert_eq!(shape(&mut harness), Some(active), "the system moves it");
    report(&mut harness, WindowState::default());
    assert_eq!(shape(&mut harness), Some(idle));
}

#[test]
fn a_floating_frame_is_square_where_it_touches_something() {
    let mut harness = floating();
    let filled = [
        WindowState::default().with_maximized(true),
        WindowState::default().with_fullscreen(true),
    ];
    for state in filled {
        report(&mut harness, state);
        assert_eq!(shape(&mut harness), None, "{state:?}");
    }
    for (tiled, edge, _) in sides() {
        report(&mut harness, WindowState::default().with_tiled(tiled));
        let corners = shape(&mut harness)
            .expect("the other side is round")
            .corners;
        let radius = |square: bool| if square { 0.0 } else { 15.0 };
        let wanted = Corners {
            top_left: radius(tiled.top || tiled.left),
            top_right: radius(tiled.top || tiled.right),
            bottom_right: radius(tiled.bottom || tiled.right),
            bottom_left: radius(tiled.bottom || tiled.left),
        };
        assert_eq!(corners, wanted, "{edge:?}");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_floating_frame_resizes_from_beside_the_window() {
    let mut harness = floating();
    for (x, y, edge) in EDGES {
        let outwards = |at: f32, size: f32| match at {
            0.5 => -9.0,
            at if at == size - 0.5 => size + 9.0,
            at => at,
        };
        let at = Point {
            x: outwards(x, WIDTH),
            y: outwards(y, HEIGHT),
        };
        let asked = press(&mut harness, at);
        assert_eq!(asked, [WindowCommand::Resize(edge)], "{at:?}");
        assert_eq!(press(&mut harness, Point { x, y }), asked, "{x} {y}");
    }
    let corner = Point { x: -9.0, y: -9.0 };
    assert_eq!(
        press(&mut harness, corner),
        [WindowCommand::Resize(ResizeEdge::NorthWest)]
    );
    for at in [Point { x: -11.0, y: 70.0 }, Point { x: 3.0, y: 70.0 }] {
        assert_eq!(press(&mut harness, at), [], "{at:?}");
    }
    report(&mut harness, WindowState::default().with_resizable(false));
    for x in [-5.0, 0.5] {
        assert_eq!(press(&mut harness, Point { x, y: 70.0 }), [], "{x}");
    }
}

#[test]
fn an_app_changes_the_shadow_and_the_corners_or_takes_them_away() {
    let mut harness = floating();
    let sheet = "window-frame { --frame-radius: 4px; --frame-shadow: 0 0 9px 3px #ff0000; }";
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", sheet));
    harness.event(InputEvent::WindowFocus(false));
    harness.settle();
    let own = shape(&mut harness).expect("a shape");
    assert_eq!(own.corners, Corners::all(4.0));
    let [shadow] = &own.shadows[..] else {
        panic!("one shadow: {own:?}");
    };
    assert_eq!((shadow.blur, shadow.spread), (9.0, 3.0));
    assert_eq!(shadow.color, Color::rgb(255, 0, 0).into());

    report(&mut harness, WindowState::default().with_maximized(true));
    assert_eq!(shape(&mut harness), None, "the state still takes them away");
    report(&mut harness, WindowState::default());

    let sheet = "window-frame { --frame-radius: 0; --frame-shadow: none; }";
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", sheet));
    harness.settle();
    assert_eq!(shape(&mut harness), None);
    assert_eq!(harness.pixel(0, 0).expect("inside")[3], 255);
}

#[test]
fn a_floating_frame_in_both_themes() {
    for (scheme, theme) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        let mut harness = floating();
        harness.app().set_color_scheme(Some(scheme));
        harness.settle();
        harness.assert_matches_full_repaint();
        insta::assert_binary_snapshot!(&format!("floating_{theme}.png"), harness.png());
    }
}
