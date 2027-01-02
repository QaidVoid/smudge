use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use smudge_core::app::{App, AppConfig, FrameOutput, RepaintMode};
use smudge_core::element::Element;
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::input::{
    Handled, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use smudge_core::paint::{DisplayItem, DisplayList, ExternalTable, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{pct, px};
use smudge_core::stylesheet::{Diagnostic, Stylesheet};
use smudge_core::widget::Panel;
use smudge_text::TextSystem;

use super::{Devtools, Shortcut};
use crate::present::CpuFrames;
use web_time::Instant;

/// The window both apps fill, in logical pixels.
const VIEWPORT: Size = Size {
    width: 800.0,
    height: 600.0,
};

/// A point on the panel's title bar, where it opens.
const ON_PANEL: Point = Point { x: 40.0, y: 26.0 };

/// A point on the panel's body, which takes no presses and moves nothing.
const ON_BODY: Point = Point { x: 40.0, y: 120.0 };

/// A point well away from the panel.
const OFF_PANEL: Point = Point { x: 700.0, y: 500.0 };

/// Builds a column that puts `child` at the right of the window, beside the
/// open panel, so a press on it reaches the app.
fn beside_panel(child: impl smudge_core::element::IntoElement) -> Element<Panel> {
    smudge_widgets::column()
        .padding_xy(Size {
            width: 100.0,
            height: 300.0,
        })
        .align_items(smudge_core::style::Align::End)
        .child(child)
}

/// What the app under the overlay heard.
#[derive(Default)]
struct Heard {
    /// Its presses.
    presses: Cell<u32>,
    /// Its keys.
    keys: Cell<u32>,
}

/// An app that fills the window and counts the presses and keys it hears,
/// and the devtools over it, open or not, both laid out.
fn apps(open: bool) -> (App, Devtools, Rc<Heard>) {
    TextSystem::bundled_only().install();
    let heard = Rc::new(Heard::default());
    let (pressed, keyed) = (Rc::clone(&heard), Rc::clone(&heard));
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .focusable()
                .on_pointer_down(move |_| pressed.presses.set(pressed.presses.get() + 1))
                .on_key(move |_| {
                    keyed.keys.set(keyed.keys.get() + 1);
                    Handled::Yes
                })
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, open, Shortcut::default());
    devtools.app.frame();
    (app, devtools, heard)
}

/// Runs the overlay's frames until it has no work left, so its next write
/// is the first to wake it.
fn settle(devtools: &mut Devtools) {
    devtools.app.frame();
    while smudge_core::reactive::flush() {
        devtools.app.frame();
    }
}

/// A press and a release of the primary button at `position`.
fn click(devtools: &mut Devtools, app: &mut App, position: Point) {
    devtools.dispatch(app, InputEvent::pointer_moved(position));
    devtools.dispatch(
        app,
        InputEvent::pointer_down(position, PointerButton::Primary),
    );
    devtools.dispatch(
        app,
        InputEvent::pointer_up(position, PointerButton::Primary),
    );
}

/// A press of `key` typing `character` with `modifiers`.
fn key(character: &str, modifiers: Modifiers) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: Key::Character(character.to_owned()),
        pressed: true,
        repeat: false,
        modifiers,
        text: None,
    })
}

#[test]
fn the_toggle_key_shows_and_hides_the_panel_and_reaches_neither_app() {
    let (mut app, mut devtools, heard) = apps(false);
    let toggle = Shortcut::default().modifiers;
    assert!(devtools.dispatch(&mut app, key("D", toggle)));
    assert!(devtools.is_open());
    assert!(devtools.dispatch(&mut app, key("d", toggle)));
    assert!(!devtools.is_open());
    assert_eq!(heard.keys.get(), 0, "the app never hears the toggle key");
    assert!(!devtools.dispatch(&mut app, key("d", Modifiers::default())));
    assert_eq!(heard.keys.get(), 1, "any other key reaches the app");
}

#[test]
fn a_press_over_the_panel_does_not_reach_the_app() {
    let (mut app, mut devtools, heard) = apps(true);
    click(&mut devtools, &mut app, ON_PANEL);
    assert_eq!(heard.presses.get(), 0);
    click(&mut devtools, &mut app, OFF_PANEL);
    assert_eq!(
        heard.presses.get(),
        1,
        "a press beside the panel reaches the app"
    );
}

#[test]
fn a_press_that_began_on_the_panel_keeps_the_pointer_until_it_ends() {
    let (mut app, mut devtools, heard) = apps(true);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(ON_BODY, PointerButton::Primary),
    );
    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_up(OFF_PANEL, PointerButton::Primary),
    );
    devtools.app.frame();
    assert_eq!(heard.presses.get(), 0);
    click(&mut devtools, &mut app, OFF_PANEL);
    assert_eq!(
        heard.presses.get(),
        1,
        "after the release the app has the pointer again"
    );
}

#[test]
fn keys_follow_the_last_press() {
    let (mut app, mut devtools, heard) = apps(true);
    click(&mut devtools, &mut app, OFF_PANEL);
    devtools.dispatch(&mut app, key("a", Modifiers::default()));
    assert_eq!(
        heard.keys.get(),
        1,
        "after a press on the app, keys reach it"
    );
    click(&mut devtools, &mut app, ON_PANEL);
    devtools.dispatch(&mut app, key("a", Modifiers::default()));
    assert_eq!(
        heard.keys.get(),
        1,
        "after a press on the panel, keys reach the overlay"
    );
}

#[test]
fn a_hidden_panel_takes_nothing() {
    let (mut app, mut devtools, heard) = apps(false);
    click(&mut devtools, &mut app, ON_PANEL);
    assert_eq!(heard.presses.get(), 1);
}

#[test]
fn the_two_trees_never_wake_each_other() {
    TextSystem::bundled_only().install();
    let count = RwSignal::new(0u32);
    let read = count.clone();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || Element::new(Panel).width(move || pct(read.get() as f32)),
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    settle(&mut devtools);
    let woke_app = Rc::new(Cell::new(0u32));
    let woke_overlay = Rc::new(Cell::new(0u32));
    let (app_wakes, overlay_wakes) = (Rc::clone(&woke_app), Rc::clone(&woke_overlay));
    app.set_wake_callback(move || app_wakes.set(app_wakes.get() + 1));
    devtools
        .app
        .set_wake_callback(move || overlay_wakes.set(overlay_wakes.get() + 1));

    count.set(50);
    assert!(woke_app.get() > 0, "a write in the app wakes it");
    assert_eq!(woke_overlay.get(), 0, "and leaves the overlay asleep");
    app.frame();

    let app_before = woke_app.get();
    let hide = overlay_text(&devtools, "Hide");
    click(&mut devtools, &mut app, hide);
    devtools.app.frame();
    assert!(woke_overlay.get() > 0, "the press collapses the panel");
    assert_eq!(
        woke_app.get(),
        app_before,
        "a change in the overlay leaves the app asleep"
    );
}

#[test]
fn a_shortcut_reads_its_modifiers_and_one_character() {
    let parsed = Shortcut::parse("Ctrl+Shift+F").expect("a valid key");
    assert_eq!(parsed.character, "f");
    assert!(parsed.modifiers.control && parsed.modifiers.shift);
    assert!(!parsed.modifiers.alt && !parsed.modifiers.meta);
    assert!(
        Shortcut::parse("cmd+option+k").is_some_and(|key| key.modifiers.meta && key.modifiers.alt)
    );
    assert_eq!(Shortcut::parse("ctrl+shift"), None, "no character");
    assert_eq!(Shortcut::parse("ctrl+ab"), None, "two characters");
    assert_eq!(Shortcut::parse("hyper+d"), None, "an unknown modifier");
}

/// An app that fills the window and counts what reaches it: hovers, wheel
/// steps and drag moves, and records whether it counts the window as
/// focused.
struct Watched {
    hovers: Rc<Cell<u32>>,
    wheels: Rc<Cell<u32>>,
    drags: Rc<Cell<u32>>,
    focused: Rc<Cell<bool>>,
}

/// The watched app and the devtools over it, open, both laid out.
fn watched() -> (App, Devtools, Watched) {
    TextSystem::bundled_only().install();
    let watched = Watched {
        hovers: Rc::new(Cell::new(0)),
        wheels: Rc::new(Cell::new(0)),
        drags: Rc::new(Cell::new(0)),
        focused: Rc::new(Cell::new(true)),
    };
    let (hovers, wheels, drags, focused) = (
        Rc::clone(&watched.hovers),
        Rc::clone(&watched.wheels),
        Rc::clone(&watched.drags),
        Rc::clone(&watched.focused),
    );
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            smudge_core::reactive::RenderEffect::new(move || {
                focused.set(smudge_core::window::focused());
            });
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .on_pointer_down(|_| {})
                .on_hover(move |inside| {
                    if inside {
                        hovers.set(hovers.get() + 1);
                    }
                })
                .on_wheel(move |_| {
                    wheels.set(wheels.get() + 1);
                    Handled::Yes
                })
                .on_drag(move |_| {
                    drags.set(drags.get() + 1);
                    Handled::Yes
                })
        },
    );
    app.handle_event(InputEvent::WindowFocus(true));
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    (app, devtools, watched)
}

#[test]
fn moves_and_the_wheel_over_the_panel_do_not_reach_the_app() {
    let (mut app, mut devtools, watched) = watched();
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
    devtools.dispatch(
        &mut app,
        InputEvent::Wheel {
            delta: Point { x: 0.0, y: 40.0 },
        },
    );
    assert_eq!(
        watched.hovers.get(),
        0,
        "the app is not hovered under the panel"
    );
    assert_eq!(watched.wheels.get(), 0);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::Wheel {
            delta: Point { x: 0.0, y: 40.0 },
        },
    );
    assert_eq!(watched.hovers.get(), 1);
    assert_eq!(watched.wheels.get(), 1);
}

#[test]
fn a_press_that_began_on_the_app_keeps_the_pointer_over_the_panel() {
    let (mut app, mut devtools, watched) = watched();
    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(OFF_PANEL, PointerButton::Primary),
    );
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
    assert!(
        watched.drags.get() > 0,
        "the app's drag goes on over the panel"
    );
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_up(ON_BODY, PointerButton::Primary),
    );
    let drags = watched.drags.get();
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
    assert_eq!(
        watched.drags.get(),
        drags,
        "after the release the panel has the pointer"
    );
}

#[test]
fn hiding_the_panel_during_a_press_on_it_ends_the_press() {
    let (mut app, mut devtools, _) = apps(true);
    let start = panel_origin(&devtools);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(ON_PANEL, PointerButton::Primary),
    );
    let toggle = Shortcut::default().modifiers;
    devtools.dispatch(&mut app, key("d", toggle));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_up(ON_PANEL, PointerButton::Primary),
    );
    devtools.dispatch(&mut app, key("d", toggle));
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
    devtools.app.frame();
    assert_eq!(
        panel_origin(&devtools),
        start,
        "no button is held, so nothing drags the panel"
    );
}

#[test]
fn holding_the_toggle_key_does_not_flicker_the_panel() {
    let (mut app, mut devtools, _) = apps(false);
    let toggle = Shortcut::default().modifiers;
    assert!(devtools.dispatch(&mut app, key("d", toggle)));
    for _ in 0..5 {
        let held = InputEvent::Key(KeyEvent {
            key: Key::Character(String::from("d")),
            pressed: true,
            repeat: true,
            modifiers: toggle,
            text: None,
        });
        assert!(!devtools.dispatch(&mut app, held));
    }
    assert!(devtools.is_open());
}

#[test]
fn the_window_s_focus_follows_the_keys() {
    let (mut app, mut devtools, watched) = watched();
    click(&mut devtools, &mut app, ON_BODY);
    app.frame();
    assert!(
        !watched.focused.get(),
        "a press on the panel takes the keys from the app"
    );
    click(&mut devtools, &mut app, OFF_PANEL);
    app.frame();
    assert!(watched.focused.get(), "a press on the app gives them back");
}

/// Where the panel's top left corner is.
fn panel_origin(devtools: &Devtools) -> Point {
    let mut origin = None;
    devtools.app.visit_nodes(|depth, _, rect| {
        if depth == 1 && origin.is_none() {
            origin = Some(rect.origin());
        }
    });
    origin.expect("the overlay holds the panel")
}

#[test]
fn a_press_held_on_the_app_while_the_panel_opens_stays_with_the_app() {
    let (mut app, mut devtools, watched) = watched();
    devtools.show(&mut app, false);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(OFF_PANEL, PointerButton::Primary),
    );
    devtools.dispatch(&mut app, key("d", Shortcut::default().modifiers));
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
    assert!(
        watched.drags.get() > 0,
        "the app's drag goes on over the panel"
    );
}

#[test]
fn the_input_method_follows_the_keys() {
    TextSystem::bundled_only().install();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || smudge_text::text_input(RwSignal::new(String::new())).autofocus(),
    );
    app.handle_event(InputEvent::WindowFocus(true));
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    assert!(
        devtools.ime_state(&app).0.is_some(),
        "the app's focused field anchors the input method"
    );
    click(&mut devtools, &mut app, ON_BODY);
    assert_eq!(
        devtools.ime_state(&app).0,
        None,
        "with the keys on the panel, which has no field, the input method rests"
    );
}

#[test]
fn a_press_that_moves_the_keys_keeps_an_unfocused_window_unfocused() {
    let (mut app, mut devtools, watched) = watched();
    devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
    click(&mut devtools, &mut app, ON_BODY);
    click(&mut devtools, &mut app, OFF_PANEL);
    app.frame();
    assert!(
        !watched.focused.get(),
        "the press gave the app the keys, not the focus"
    );
}

#[test]
fn a_smaller_window_pulls_the_panel_inside() {
    let (mut app, mut devtools, _) = apps(true);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(ON_PANEL, PointerButton::Primary),
    );
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_moved(Point { x: 700.0, y: 500.0 }),
    );
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_up(Point { x: 700.0, y: 500.0 }, PointerButton::Primary),
    );
    devtools.app.frame();
    let small = Size {
        width: 400.0,
        height: 300.0,
    };
    devtools.set_viewport(small, 1.0);
    devtools.app.frame();
    let origin = panel_origin(&devtools);
    assert!(origin.x <= 0.0 && origin.y <= 300.0 - 32.0, "{origin:?}");
}

#[test]
fn recording_runs_the_timeline_bindings_in_the_overlay_frame() {
    let (mut app, mut devtools, _) = apps(true);
    app.set_tick(|_| {});
    app.frame();
    let idle_rounds = app.stats().flush_rounds;
    assert_eq!(idle_rounds, 1);

    let drawn_bar = |devtools: &Devtools, height: f32| {
        let list = devtools.app.display_list();
        list.items().iter().any(|item| {
            matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. })
                if rect.width() < 2.0 && (rect.height() - height).abs() < 0.01)
        })
    };
    for frame in 1..=3_u8 {
        let budget = Duration::from_micros(16_667);
        let height = 12.0 * f32::from(frame);
        let record = smudge_devtools::FrameRecord {
            raster: budget * u32::from(frame) / 4,
            presented: true,
            ..Default::default()
        };
        devtools.record(record, true);
        app.frame();
        assert_eq!(app.stats().flush_rounds, idle_rounds);
        assert!(!drawn_bar(&devtools, height));
        devtools.app.frame();
        assert!(drawn_bar(&devtools, height), "the timeline draws the bar");
        assert!(inspector_shows(&devtools, &format!("0 of {frame}")));
    }
}

#[test]
fn a_frame_recorded_while_the_window_paces_itself_requests_no_redraw() {
    let (_app, mut devtools, _) = apps(true);
    let wakes = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&wakes);
    devtools.set_wake(move || counted.set(counted.get() + 1));
    devtools.record(smudge_devtools::FrameRecord::default(), true);
    assert_eq!(
        wakes.get(),
        0,
        "the window's next paced frame shows the bar"
    );
    devtools.app.frame();
    devtools.record(smudge_devtools::FrameRecord::default(), false);
    assert_eq!(
        wakes.get(),
        1,
        "an idle window draws once more to show the bar"
    );
}

/// A white surface with one blue box at `at`, in logical pixels.
fn boxed(at: Rect) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: at,
        radius: Corners::all(0.0),
        brush: Color::rgb(30, 90, 200).into(),
    });
    list
}

#[test]
fn the_damage_tint_matches_the_fixed_damage_overlay_pixel_for_pixel() {
    TextSystem::bundled_only().install();
    for scale in [1.0, 2.0] {
        let (width, height) = (
            (VIEWPORT.width * scale) as u32,
            (VIEWPORT.height * scale) as u32,
        );
        let mut fixed = CpuFrames::new(width, height, true);
        let mut overlaid = CpuFrames::new(width, height, false);
        overlaid.set_overlay(true);
        let mut app = App::new(
            AppConfig {
                viewport: VIEWPORT,
                scale,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            || Element::new(Panel),
        );
        let mut devtools = Devtools::with(&mut app, VIEWPORT, scale, true, Shortcut::default());
        let mut switches = devtools.tools.switches();
        switches.damage_tint = true;
        devtools.tools.set_switches(switches);
        devtools.app.frame();
        let mut panel = None;
        devtools.app.visit_nodes(|depth, _, rect| {
            if depth == 1 {
                panel = Some(rect);
            }
        });
        let panel = panel.expect("the panel shows");

        let (mut tinted, mut overlay_tinted) = (
            vec![0; (width * height) as usize],
            vec![0; (width * height) as usize],
        );
        let (from, to) = (
            Rect::new(500.0, 300.0, 580.0, 360.0),
            Rect::new(530.5, 320.25, 610.5, 380.25),
        );
        let whole = [PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }];
        let moved: Vec<PixelRect> = [from, to]
            .into_iter()
            .filter_map(|rect| PixelRect::from_logical(rect, scale, width, height))
            .collect();
        for (list, damage) in [(boxed(from), &whole[..]), (boxed(to), &moved[..])] {
            let frame = FrameOutput {
                list: &list,
                externals: &ExternalTable::default(),
                damage,
                full: false,
                clear_color: Color::WHITE,
                scale,
            };
            fixed.draw(&frame, None, 0, &mut tinted);
            fixed.presented(&frame);
            devtools.show_damage(damage, Instant::now());
            let over = devtools.app.frame();
            overlaid.draw(&frame, Some(&over), 0, &mut overlay_tinted);
            overlaid.presented(&frame);

            let mut compared = 0;
            for y in 0..height {
                for x in 0..width {
                    let at = Point {
                        x: (x as f32 + 0.5) / scale,
                        y: (y as f32 + 0.5) / scale,
                    };
                    if panel.contains(at) {
                        continue;
                    }
                    let index = (y * width + x) as usize;
                    assert_eq!(
                        overlay_tinted[index], tinted[index],
                        "scale {scale}: the pixel at {x}, {y}"
                    );
                    compared += 1;
                }
            }
            assert!(compared > 0);
        }
        let inside = |x: f32, y: f32| ((y * scale) as u32 * width + (x * scale) as u32) as usize;
        assert_ne!(
            tinted[inside(600.0, 370.0)],
            0x001e_5ac8,
            "scale {scale}: the moved box is tinted, so the comparison covers a tint"
        );
    }
}

#[test]
fn the_full_repaint_switch_makes_the_app_repaint_everything() {
    let (mut app, mut devtools, _) = apps(true);
    devtools.start_repaint(RepaintMode::Damage);
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: VIEWPORT.width as u32,
        height: VIEWPORT.height as u32,
    };
    let mut switches = devtools.tools.switches();
    switches.full_repaint = true;
    devtools.tools.set_switches(switches);
    devtools.apply_switches(&mut app);
    app.frame();
    assert_eq!(
        app.frame().damage,
        [whole],
        "an unchanged frame repaints everything"
    );

    switches.full_repaint = false;
    devtools.tools.set_switches(switches);
    devtools.apply_switches(&mut app);
    app.frame();
    assert!(
        app.frame().damage.is_empty(),
        "an unchanged frame repaints nothing"
    );
}

/// Whether the overlay's last frame painted the damage tint.
fn tints(devtools: &mut Devtools) -> bool {
    let output = devtools.app.frame();
    output.list.items().iter().any(|item| {
        matches!(
            item,
            DisplayItem::Op(PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. }) if *color == Color::rgba(255, 64, 64, 96)
        )
    })
}

#[test]
fn the_tint_forgets_old_damage_when_it_comes_back() {
    let (mut app, mut devtools, _) = apps(true);
    let damage = [PixelRect {
        x: 600,
        y: 400,
        width: 40,
        height: 20,
    }];
    let mut switches = devtools.tools.switches();
    switches.damage_tint = true;
    devtools.tools.set_switches(switches);
    devtools.show_damage(&damage, Instant::now());
    assert!(tints(&mut devtools));

    switches.damage_tint = false;
    devtools.tools.set_switches(switches);
    switches.damage_tint = true;
    devtools.tools.set_switches(switches);
    assert!(
        !tints(&mut devtools),
        "turned on again, it waits for a new frame"
    );

    devtools.show_damage(&damage, Instant::now());
    devtools.show(&mut app, false);
    devtools.show(&mut app, true);
    assert!(!tints(&mut devtools), "reopened, it waits for a new frame");
}

/// The opacities of the flashes the overlay's next frame paints, oldest
/// first.
fn flash_opacities(devtools: &mut Devtools) -> Vec<u8> {
    let output = devtools.app.frame();
    output
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if (color.r, color.g, color.b) == (70, 210, 120) => Some(color.a),
            _ => None,
        })
        .collect()
}

/// A damaged rectangle in physical pixels, away from the panel.
fn damaged(x: u32) -> [PixelRect; 1] {
    [PixelRect {
        x,
        y: 400,
        width: 30,
        height: 20,
    }]
}

/// Turns paint flashing on or off.
fn set_flashing(devtools: &Devtools, on: bool) {
    let mut switches = devtools.tools.switches();
    switches.paint_flashing = on;
    devtools.tools.set_switches(switches);
}

#[test]
fn paint_flashes_fade_out_and_then_stop() {
    let (_app, mut devtools, _) = apps(true);
    set_flashing(&devtools, true);
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);

    devtools.show_damage(&damaged(500), at(0));
    devtools.fade(at(0));
    assert_eq!(flash_opacities(&mut devtools), [160]);

    devtools.show_damage(&damaged(600), at(100));
    devtools.fade(at(250));
    assert_eq!(
        flash_opacities(&mut devtools),
        [80, 112],
        "older fades more"
    );
    assert!(devtools.is_fading());

    devtools.fade(at(550));
    assert_eq!(flash_opacities(&mut devtools), [16], "the first is gone");

    devtools.fade(at(700));
    assert_eq!(flash_opacities(&mut devtools), Vec::<u8>::new());
    assert!(!devtools.is_fading(), "the window may go idle");
}

#[test]
fn turning_paint_flashing_off_ends_the_fade() {
    let (_app, mut devtools, _) = apps(true);
    set_flashing(&devtools, true);
    let now = Instant::now();
    devtools.show_damage(&damaged(500), now);
    devtools.fade(now);
    assert!(devtools.is_fading());

    set_flashing(&devtools, false);
    devtools.fade(now);
    assert!(!devtools.is_fading());
    assert_eq!(flash_opacities(&mut devtools), Vec::<u8>::new());

    set_flashing(&devtools, true);
    devtools.fade(now);
    assert_eq!(
        flash_opacities(&mut devtools),
        Vec::<u8>::new(),
        "turned on again, it waits for a new frame"
    );
}

#[test]
fn a_reopened_panel_shows_no_old_flashes() {
    let (mut app, mut devtools, _) = apps(true);
    set_flashing(&devtools, true);
    let now = Instant::now();
    devtools.show_damage(&damaged(500), now);
    devtools.fade(now);
    assert_eq!(flash_opacities(&mut devtools), [160]);

    devtools.show(&mut app, false);
    devtools.show(&mut app, true);
    devtools.fade(now);
    assert_eq!(flash_opacities(&mut devtools), Vec::<u8>::new());
}

/// The rectangles the overlay's next frame outlines in the colors of the
/// first two depths, which leaves out the panel's own border.
fn outlines(devtools: &mut Devtools) -> Vec<Rect> {
    let depths = [Color::rgb(255, 120, 80), Color::rgb(250, 200, 60)];
    let output = devtools.app.frame();
    output
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::StrokeRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if depths.contains(color) => Some(*rect),
            _ => None,
        })
        .collect()
}

#[test]
fn layout_bounds_outline_every_node_and_follow_a_layout_change() {
    TextSystem::bundled_only().install();
    let width = RwSignal::new(100.0_f32);
    let read = width.clone();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .child(
                    Element::new(Panel)
                        .width(move || px(read.get()))
                        .height(px(40.0)),
                )
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let wakes = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&wakes);
    devtools.set_wake(move || counted.set(counted.get() + 1));
    let mut switches = devtools.tools.switches();
    switches.layout_bounds = true;
    devtools.tools.set_switches(switches);
    devtools.app.frame();
    wakes.set(0);

    devtools.show_bounds(&app, false);
    assert_eq!(
        wakes.get(),
        1,
        "an idle window draws once more to show them"
    );
    assert_eq!(
        outlines(&mut devtools),
        [
            Rect::new(0.0, 0.0, VIEWPORT.width, VIEWPORT.height),
            Rect::new(0.0, 0.0, 100.0, 40.0),
        ]
    );

    devtools.show_bounds(&app, false);
    assert_eq!(wakes.get(), 1, "nothing moved, so nothing is asked for");

    width.set(180.0);
    app.frame();
    devtools.show_bounds(&app, true);
    assert_eq!(wakes.get(), 1, "a paced window draws the next frame itself");
    assert_eq!(outlines(&mut devtools)[1], Rect::new(0.0, 0.0, 180.0, 40.0));

    switches.layout_bounds = false;
    devtools.tools.set_switches(switches);
    devtools.show_bounds(&app, false);
    assert!(outlines(&mut devtools).is_empty());

    switches.layout_bounds = true;
    devtools.tools.set_switches(switches);
    devtools.show_bounds(&app, false);
    assert_eq!(outlines(&mut devtools).len(), 2, "on again, they come back");

    devtools.show(&mut app, false);
    devtools.show(&mut app, true);
    assert!(
        outlines(&mut devtools).is_empty(),
        "a reopened panel waits for a walk"
    );
    devtools.show_bounds(&app, false);
    assert_eq!(
        outlines(&mut devtools).len(),
        2,
        "and the next walk shows them"
    );
}

#[test]
fn a_node_with_an_unbounded_size_lets_layout_bounds_go_idle() {
    TextSystem::bundled_only().install();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || {
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .child(
                    Element::new(Panel)
                        .width(px(f32::INFINITY))
                        .height(px(10.0)),
                )
                .child(
                    Element::new(Panel)
                        .width(px(10.0))
                        .height(pct(f32::INFINITY)),
                )
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let wakes = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&wakes);
    devtools.set_wake(move || counted.set(counted.get() + 1));
    let mut switches = devtools.tools.switches();
    switches.layout_bounds = true;
    devtools.tools.set_switches(switches);
    devtools.app.frame();
    wakes.set(0);

    devtools.show_bounds(&app, false);
    devtools.app.frame();
    devtools.show_bounds(&app, false);
    assert_eq!(
        wakes.get(),
        1,
        "an unchanged tree asks for no second redraw"
    );
}

/// The center of the overlay's text that reads `text`.
fn overlay_text(devtools: &Devtools, text: &str) -> Point {
    let bounds = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(text))
        .unwrap_or_else(|| panic!("the overlay shows {text:?}"))
        .bounds;
    Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn app_and_desktop_styles_change_the_window_but_not_the_standalone_panel() {
    let (mut app, mut devtools, _) = apps(true);
    let tab = overlay_text(&devtools, "Inspector");
    let (width, height) = app.surface_size();
    let mut frames = CpuFrames::new(width, height, false);
    frames.set_overlay(true);
    let mut buffer = vec![0; (width * height) as usize];
    let mut panel = smudge_cpu::CpuRenderer::new(width, height);
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    let mut draw = |app: &mut App, position, expected| {
        devtools.dispatch(app, InputEvent::pointer_moved(position));
        devtools.capture_app_theme(app);
        let frame = app.frame();
        let over = devtools.app.frame();
        frames.draw(&frame, Some(&over), 0, &mut buffer);
        frames.presented(&frame);
        let pixel = |at: Point| buffer[(at.y as u32 * width + at.x as u32) as usize];
        assert_eq!(pixel(OFF_PANEL), expected, "user app at {position:?}");
        assert_ne!(pixel(ON_PANEL), expected, "panel composites over the app");
        panel.render(&FrameOutput {
            damage: &whole,
            ..over
        });
        panel.pixels().to_vec()
    };

    let white = 0x00ff_ffff;
    let blue = 0x0000_00ff;
    let red = 0x00ff_0000;
    let idle = draw(&mut app, OFF_PANEL, white);
    let hovered = draw(&mut app, tab, white);
    assert!(idle != hovered, "the pointer actually changes the panel");
    app.add_stylesheet(Stylesheet::parse(
        "app.css",
        "* { background-color: blue !important }",
    ));
    assert!(draw(&mut app, OFF_PANEL, blue) == idle);
    assert!(draw(&mut app, tab, blue) == hovered);

    let hover = "*:hover { background-color: red !important }";
    let desktop = Stylesheet::parse(
        "desktop.css",
        &format!("* {{ opacity: 0 !important }} {hover}"),
    );
    app.set_desktop_stylesheets(vec![desktop]);
    assert!(draw(&mut app, OFF_PANEL, white) == idle);
    assert!(draw(&mut app, tab, white) == hovered);
    app.set_desktop_stylesheets(vec![Stylesheet::parse("desktop.css", hover)]);
    assert!(draw(&mut app, OFF_PANEL, red) == idle);
    assert!(draw(&mut app, tab, blue) == hovered);
}

fn inspecting() -> (App, Devtools) {
    let (mut app, mut devtools, _) = apps(true);
    let at = overlay_text(&devtools, "Inspector");
    click(&mut devtools, &mut app, at);
    devtools.dispatch(&mut app, InputEvent::pointer_left());
    app.frame();
    devtools.app.frame();
    devtools.inspect(&app, false, true);
    settle(&mut devtools);
    (app, devtools)
}

#[test]
fn live_shows_only_the_stylesheets_of_the_app_it_inspects() {
    let (mut app, mut devtools, _) = apps(true);
    let (mut other, _, _) = apps(false);
    app.set_frame_inspector(&devtools.app);
    let watch = |app: &mut App, path: &str| {
        let mut handle = None;
        app.configure(|_| {
            handle = Some(smudge_devtools::watch_stylesheet(
                path,
                RwSignal::new(Stylesheet::new()),
            ));
        });
        handle
    };
    let at = overlay_text(&devtools, "Live");
    click(&mut devtools, &mut app, at);
    let mut check = |app: &mut App, watched: bool| {
        app.frame();
        devtools.app.frame();
        assert_eq!(inspector_shows(&devtools, "inspected.css"), watched);
        assert!(!inspector_shows(&devtools, "other.css"));
    };
    let foreign = watch(&mut other, "other.css");
    check(&mut app, false);
    let own = watch(&mut app, "inspected.css");
    let newer = watch(&mut other, "other.css");
    check(&mut app, true);
    drop((foreign, newer));
    other.frame();
    check(&mut app, true);
    drop(own);
    check(&mut app, false);
}

fn inspector_shows(devtools: &Devtools, text: &str) -> bool {
    devtools.app.semantics_nodes().iter().any(|node| {
        node.value
            .as_deref()
            .is_some_and(|value| value.contains(text))
    })
}

fn refresh_without_damage(app: &mut App, devtools: &mut Devtools) {
    assert!(!app.needs_frame(), "the user's app is idle");
    assert!(devtools.needs_frame(app), "inspection alone needs a frame");
    assert!(app.frame().damage.is_empty());
    let woke = Rc::new(Cell::new(false));
    let signal = Rc::clone(&woke);
    devtools.set_wake(move || signal.set(true));
    devtools.inspect(app, false, false);
    assert!(woke.get(), "the panel asks to present the new information");
    settle(devtools);
    assert!(!devtools.needs_frame(app), "the inspector settles");
    woke.set(false);
    app.frame();
    devtools.inspect(app, false, false);
    assert!(!woke.get(), "an idle refresh requests no further frame");
}

#[test]
fn desktop_status_tracks_reloads_and_late_diagnostics_without_a_selection() {
    let (mut app, mut devtools) = inspecting();
    let sheet = Stylesheet::parse("active.css", "*:hover { background: var(--absent) }");
    app.set_desktop_theme_files(vec!["active.css".into()], vec![Ok(sheet)]);
    refresh_without_damage(&mut app, &mut devtools);
    assert!(inspector_shows(&devtools, "active.css"));
    assert!(!inspector_shows(&devtools, "active.css:1:"));

    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    refresh_without_damage(&mut app, &mut devtools);
    assert!(inspector_shows(&devtools, "active.css:1:"));
    assert!(inspector_shows(
        &devtools,
        "custom property has no fallback"
    ));

    devtools.dispatch(&mut app, InputEvent::pointer_left());
    app.set_desktop_theme_files(
        Vec::new(),
        vec![Err(Diagnostic {
            source: "unreadable.css".into(),
            line: 1,
            column: 1,
            message: "read error".into(),
        })],
    );
    refresh_without_damage(&mut app, &mut devtools);
    assert!(inspector_shows(&devtools, "unreadable.css:1:1: read error"));
    assert!(!inspector_shows(&devtools, "active.css"));
    assert!(!inspector_shows(
        &devtools,
        "custom property has no fallback"
    ));

    app.set_desktop_stylesheets(Vec::new());
    refresh_without_damage(&mut app, &mut devtools);
    assert!(!inspector_shows(&devtools, "unreadable.css"));
}

#[test]
fn an_overridden_hover_match_updates_the_inspector_without_repainting_the_app() {
    let (mut app, mut devtools) = inspecting();
    app.add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root { background: blue !important }",
    ));
    app.add_stylesheet(Stylesheet::parse(
        "hover.css",
        ":root:hover { background: red }",
    ));
    app.frame();
    devtools.tools.select(app.node_at(OFF_PANEL));
    devtools.inspect(&app, false, true);
    settle(&mut devtools);
    assert!(inspector_shows(&devtools, "app.css:1:"));
    assert!(!inspector_shows(&devtools, "hover.css:1:"));

    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    refresh_without_damage(&mut app, &mut devtools);
    assert!(inspector_shows(&devtools, "hover.css:1:"));

    devtools.dispatch(&mut app, InputEvent::pointer_left());
    refresh_without_damage(&mut app, &mut devtools);
    assert!(!inspector_shows(&devtools, "hover.css:1:"));
}

#[test]
fn selection_tracks_a_return_to_the_same_row_across_an_app_repaint() {
    let (mut app, mut devtools) = inspecting();
    app.remount(|| {
        Element::new(Panel)
            .style_name("outer")
            .child(Element::new(Panel).style_name("inner").height(px(20.0)))
    });
    app.frame();
    devtools.inspect(&app, false, true);
    devtools.app.frame();
    for (row, name, repaint) in [
        ("#1", "outer", false),
        ("#2", "inner", true),
        ("#1", "outer", false),
    ] {
        let at = overlay_text(&devtools, row);
        click(&mut devtools, &mut app, at);
        if repaint {
            app.set_repaint_mode(RepaintMode::Damage);
        }
        let wanted = app.needs_frame();
        assert_eq!(wanted, repaint);
        app.frame();
        devtools.app.frame();
        let refresh = devtools.refresh_needed(wanted);
        devtools.inspect(&app, false, refresh);
        devtools.app.frame();
        assert!(
            inspector_shows(&devtools, &format!("Name: {name}")),
            "{row}"
        );
    }
    assert!(!devtools.refresh_needed(false));
    assert!(!devtools.needs_frame(&app));
}

#[test]
fn picking_a_button_selects_it_and_names_where_it_was_built() {
    TextSystem::bundled_only().install();
    let pressed = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&pressed);
    let lifted = Rc::new(Cell::new(0u32));
    let released = Rc::clone(&lifted);
    let line = line!() + 10;
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            beside_panel(
                smudge_widgets::button("Save")
                    .on_press(move || counted.set(counted.get() + 1))
                    .on_pointer_up(move |_| released.set(released.get() + 1)),
            )
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let at = overlay_text(&devtools, "Inspector");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    let at = overlay_text(&devtools, "Pick");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();

    let save = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Button)
        .expect("the app shows its button");
    // Inside the button's padding, off its label, so the pick lands on the
    // button itself.
    let on_button = Point {
        x: save.bounds.x0 + 4.0,
        y: (save.bounds.y0 + save.bounds.y1) / 2.0,
    };
    click(&mut devtools, &mut app, on_button);
    app.frame();
    assert_eq!(pressed.get(), 0, "a pick does not press the button");
    assert_eq!(lifted.get(), 0, "nor does its release reach the button");
    assert_eq!(devtools.tools.selected(), Some(save.id));
    assert!(!devtools.tools.is_picking(), "a pick ends pick mode");

    devtools.inspect(&app, false, true);
    devtools.app.frame();
    let details = app.node_details(save.id).expect("the button is live");
    let padding = details.boxes.padding;
    let shown: Vec<String> = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .collect();
    assert!(
        shown
            .iter()
            .any(|text| text.starts_with(&format!("{}:{line}:", file!()))),
        "the details name where the button was built: {shown:?}"
    );
    let border = details.boxes.border;
    let size = format!("{} \u{d7} {}", border.width(), border.height());
    assert!(
        shown.contains(&size),
        "the details give its size: {shown:?}"
    );
    let highlighted = devtools.app.frame().list.items().iter().any(
        |item| matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if *rect == padding),
    );
    assert!(highlighted, "the selected button's boxes are highlighted");

    let root = app
        .node_at(Point { x: 10.0, y: 10.0 })
        .expect("the root is there");
    devtools.tools.select(Some(root));
    devtools.inspect(&app, false, true);
    let content = app
        .node_details(root)
        .expect("the root is live")
        .boxes
        .content;
    let followed = devtools.app.frame().list.items().iter().any(
        |item| matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if *rect == content),
    );
    assert!(followed, "the highlight follows the selection");

    let row = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_deref()
                .is_some_and(|text| text.trim() == "Label")
        })
        .expect("the tree lists the button's label");
    let at = Point {
        x: (row.bounds.x0 + row.bounds.x1) / 2.0,
        y: (row.bounds.y0 + row.bounds.y1) / 2.0,
    };
    click(&mut devtools, &mut app, at);
    let label = app
        .node_details(devtools.tools.selected().expect("a row selects its node"))
        .expect("the node is live");
    assert!(label.type_name.ends_with("Label"), "{}", label.type_name);
}

/// Presses "Copy as test" with `id` selected, and returns the text and the
/// image it writes.
fn copied(app: &mut App, id: smudge_core::tree::WidgetId) -> (String, Vec<u8>) {
    let mut devtools = Devtools::with(app, VIEWPORT, 1.0, true, Shortcut::default());
    static COPIES: AtomicU32 = AtomicU32::new(0);
    let own = COPIES.fetch_add(1, Ordering::Relaxed);
    devtools.copy_dir =
        std::env::temp_dir().join(format!("smudge-copy-{}-{own}", std::process::id()));
    devtools.app.frame();
    let at = overlay_text(&devtools, "Inspector");
    click(&mut devtools, app, at);
    devtools.app.frame();
    devtools.tools.select(Some(id));
    devtools.inspect(app, false, true);
    devtools.app.frame();
    let at = overlay_text(&devtools, "Copy as test");
    click(&mut devtools, app, at);
    devtools.inspect(app, false, true);
    devtools.app.frame();

    let dump = std::fs::read_to_string(devtools.copy_dir.join("panel-1.txt"))
        .expect("the dump is written");
    let png = std::fs::read(devtools.copy_dir.join("panel-1.png")).expect("the image is written");
    let _ = std::fs::remove_dir_all(&devtools.copy_dir);
    let wrote = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .any(|text| text.starts_with("Wrote ") && text.contains("panel-1.png"));
    assert!(wrote, "the panel names the files");
    (dump, png)
}

#[test]
fn copy_as_test_writes_what_a_harness_of_the_node_draws() {
    TextSystem::bundled_only().install();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || beside_panel(smudge_widgets::button("Save")),
    );
    app.frame();
    let save = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Button)
        .expect("the app shows its button");
    let (dump, png) = copied(&mut app, save.id);

    let size = save.bounds;
    let mut harness = smudge_test::Harness::new(size.width(), size.height(), 1.0, || {
        smudge_widgets::button("Save")
    });
    harness.frame();
    assert_eq!(harness.layout_dump(), dump);
    assert!(harness.png() == png, "the image matches the harness's");
}

#[test]
fn a_copied_image_keeps_the_opacity_of_an_ancestor_that_paints_nothing() {
    let child = || {
        Element::new(Panel)
            .width(px(40.0))
            .height(px(20.0))
            .background(Color::rgb(255, 0, 0))
    };
    for opacity in [0.5, 1.0] {
        TextSystem::bundled_only().install();
        let mut app = App::new(
            AppConfig {
                viewport: VIEWPORT,
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            || beside_panel(Element::new(Panel).opacity(opacity).child(child())),
        );
        app.frame();
        let id = app
            .node_at(Point { x: 680.0, y: 310.0 })
            .expect("the child is there");
        let (dump, png) = copied(&mut app, id);

        let mut composed = smudge_test::Harness::new(40.0, 20.0, 1.0, || {
            Element::new(Panel).opacity(opacity).child(child())
        });
        composed.frame();
        let mut isolated = smudge_test::Harness::new(40.0, 20.0, 1.0, child);
        isolated.frame();
        assert_eq!(isolated.layout_dump(), dump, "the text is the child alone");
        assert!(composed.png() == png, "the image is the composed child");
        assert_eq!(isolated.pixel(20, 10), Some([255, 0, 0, 255]));
        assert_eq!(isolated.png() == png, opacity == 1.0);
        if opacity < 1.0 {
            let pixel = composed.pixel(20, 10).expect("the center is inside");
            assert_eq!(pixel[0], 255);
            assert!(pixel[1].abs_diff(128) <= 1 && pixel[1] == pixel[2]);
        }
    }
}

#[test]
fn a_copied_image_keeps_the_filters_of_a_node() {
    let node = || {
        let square = |color: Color| {
            Element::new(Panel)
                .size(Size::new(20.0, 20.0))
                .background(color)
        };
        Element::new(Panel)
            .width(px(40.0))
            .height(px(20.0))
            .row()
            .filter(Filter::new().grayscale(1.0))
            .child(square(Color::rgb(255, 0, 0)))
            .child(square(Color::rgb(0, 0, 255)))
    };
    TextSystem::bundled_only().install();
    let config = AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, || beside_panel(node()));
    app.frame();
    let child = app.node_at(Point { x: 670.0, y: 310.0 });
    let child = child.expect("the child is there");
    let (_, png) = copied(&mut app, child);
    let mut gray = smudge_test::Harness::new(20.0, 20.0, 1.0, || {
        Element::new(Panel)
            .filter(Filter::new().grayscale(1.0))
            .child(
                Element::new(Panel)
                    .size(Size::new(20.0, 20.0))
                    .background(Color::rgb(255, 0, 0)),
            )
    });
    gray.frame();
    let [red, green, blue, _] = gray.pixel(10, 10).expect("the center is inside");
    assert!(red == green && green == blue && red < 255);
    assert!(gray.png() == png, "the image has the colors of the window");
}

#[test]
fn the_reactive_tab_counts_runs_a_second_where_each_effect_was_created() {
    TextSystem::bundled_only().install();
    let created = line!() + 11;
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || {
            let count = RwSignal::new(0_u32);
            let (seen, press) = (count.clone(), count);
            std::mem::forget(smudge_core::reactive::RenderEffect::new(move || seen.get()));
            beside_panel(
                smudge_widgets::button("More").on_press(move || press.update(|count| *count += 1)),
            )
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let at = overlay_text(&devtools, "Reactive");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    let start = Instant::now();
    devtools.trace(&app, start, false);

    let more = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Button)
        .expect("the app shows its button")
        .bounds;
    let more = Point {
        x: (more.x0 + more.x1) / 2.0,
        y: (more.y0 + more.y1) / 2.0,
    };
    for _ in 0..4 {
        click(&mut devtools, &mut app, more);
        app.frame();
    }
    devtools.trace(&app, start + Duration::from_secs(2), false);
    devtools.app.frame();
    let shown = devtools.app.semantics_nodes();
    let place = format!("{}:{created}:", file!());
    let row = shown
        .iter()
        .find(|node| {
            node.value
                .as_deref()
                .is_some_and(|text| text.starts_with(&place))
        })
        .unwrap_or_else(|| panic!("the effect's place is listed"))
        .bounds;
    let rate = shown
        .iter()
        .find(|node| node.bounds.y0 == row.y0 && node.bounds.x1 <= row.x0)
        .and_then(|node| node.value.clone());
    assert_eq!(rate.as_deref(), Some("2.0/s"), "four runs in two seconds");
    assert!(
        shown.iter().any(|node| node
            .value
            .as_deref()
            .is_some_and(|text| text.contains(" owners hold "))),
        "the owners are summed up"
    );
}

#[test]
fn the_focus_overlay_numbers_tab_stops_and_the_access_tab_warns() {
    TextSystem::bundled_only().install();
    let pressed = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&pressed);
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            smudge_widgets::column()
                .padding_xy(Size {
                    width: 560.0,
                    height: 100.0,
                })
                .child(
                    Element::new(Panel)
                        .width(px(40.0))
                        .height(px(40.0))
                        .role(smudge_core::semantics::Role::Button)
                        .focusable()
                        .on_press(move || counted.set(counted.get() + 1)),
                )
                .child(smudge_widgets::button("Save"))
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let mut switches = devtools.tools.switches();
    switches.focus = true;
    devtools.tools.set_switches(switches);
    devtools.observe(&app, false, true);
    devtools.app.frame();
    let badge = |devtools: &Devtools, text: &str| {
        devtools
            .app
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some(text))
            .map(|node| node.bounds)
    };
    let first = badge(&devtools, "1").expect("the first tab stop is numbered");
    assert_eq!((first.x0, first.y0), (560.0, 100.0), "at the icon button");
    assert!(
        badge(&devtools, "2").is_some(),
        "the Save button is the second"
    );

    let on_badge = Point {
        x: first.x0 + 2.0,
        y: first.y0 + 2.0,
    };
    click(&mut devtools, &mut app, on_badge);
    assert_eq!(
        pressed.get(),
        1,
        "a badge lets the press through to the app"
    );

    let at = overlay_text(&devtools, "Access");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    devtools.observe(&app, false, true);
    devtools.app.frame();
    let shown: Vec<String> = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .collect();
    for text in [
        "1 warning",
        "Focusable without a name",
        "At 560, 100, 40 \u{d7} 40",
        "\u{201c}Save\u{201d}",
    ] {
        assert!(shown.iter().any(|shown| shown == text), "{text}: {shown:?}");
    }

    let row = devtools
        .app
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.role == smudge_core::semantics::Role::ListItem
                && node.label.as_deref() == Some("Button")
        })
        .expect("the access tree lists the unnamed button");
    assert!(devtools.app.request_focus(row.id), "a row takes the focus");
    for pressed in [true, false] {
        devtools
            .app
            .handle_event(InputEvent::Key(smudge_core::input::KeyEvent {
                key: smudge_core::input::Key::Enter,
                pressed,
                repeat: false,
                modifiers: smudge_core::input::Modifiers::default(),
                text: None,
            }));
    }
    devtools.app.frame();
    assert!(
        devtools.tools.is_inspecting() && devtools.tools.selected().is_some(),
        "Enter on a row shows its node in the inspector"
    );
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
#[test]
fn access_counts_a_paragraph_whose_links_only_the_projection_adds() {
    use smudge_text::{Span, SpanStyle, rich_text};

    let (_, mut devtools, _) = apps(true);
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let link = |name: &'static str| {
        let pressed = Rc::clone(&pressed);
        Span::new(
            name,
            SpanStyle {
                link: Some(Rc::new(move || pressed.borrow_mut().push(name))),
                ..SpanStyle::default()
            },
        )
    };
    let spans = Rc::from([
        link("Guide"),
        Span::new(" and ", SpanStyle::default()),
        link("reference"),
    ]);
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || rich_text(spans),
    );
    app.frame();
    let core = app.semantics_nodes();
    assert_eq!(core.len(), 1);
    let at = overlay_text(&devtools, "Access");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    devtools.observe(&app, false, true);
    devtools.app.frame();
    assert!(inspector_shows(&devtools, "1 core widget node"));

    let mut projection = smudge_a11y::Projection::new("Links");
    let update = projection.update(
        &mut app,
        f64::from(VIEWPORT.width),
        f64::from(VIEWPORT.height),
        1.0,
        true,
    );
    let links: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == accesskit::Role::Link)
        .collect();
    let names: Vec<_> = links.iter().filter_map(|(_, node)| node.label()).collect();
    assert_eq!(names, ["Guide", "reference"]);
    for (id, _) in links {
        let (owner, index) = projection.link_target(*id).expect("the link is live");
        assert_eq!(owner, core[0].id);
        assert!(app.press_link(owner, index));
    }
    assert_eq!(*pressed.borrow(), ["Guide", "reference"]);
}

#[test]
fn a_selected_node_with_a_nan_size_lets_the_window_go_idle() {
    TextSystem::bundled_only().install();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || Element::new(Panel).child(Element::new(Panel).width(px(f32::NAN)).height(px(10.0))),
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let wakes = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&wakes);
    devtools.set_wake(move || counted.set(counted.get() + 1));
    let at = overlay_text(&devtools, "Inspector");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    let mut entries = Vec::new();
    app.visit_tree(|entry| entries.push(entry.id));
    devtools.tools.select(entries.get(1).copied());
    let refresh = devtools.refresh_needed(false);
    devtools.inspect(&app, false, refresh);
    devtools.app.frame();
    wakes.set(0);

    for _ in 0..3 {
        let refresh = devtools.refresh_needed(false);
        assert!(!refresh, "nothing the panel shows changed");
        devtools.inspect(&app, false, refresh);
        devtools.observe(&app, false, refresh);
        devtools.app.frame();
    }
    assert_eq!(wakes.get(), 0, "an idle app's redraws write nothing");
}

#[test]
fn leaving_the_inspector_tab_ends_pick_mode() {
    let (mut app, mut devtools, heard) = apps(true);
    let at = overlay_text(&devtools, "Inspector");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    let at = overlay_text(&devtools, "Pick");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    assert!(devtools.tools.is_picking());

    let at = overlay_text(&devtools, "Frames");
    click(&mut devtools, &mut app, at);
    devtools.app.frame();
    assert!(!devtools.tools.is_picking());
    let presses = heard.presses.get();
    click(&mut devtools, &mut app, OFF_PANEL);
    assert_eq!(
        heard.presses.get(),
        presses + 1,
        "the app hears its clicks again"
    );
}

#[test]
fn the_hit_testing_overlay_outlines_what_takes_a_press() {
    let (mut app, mut devtools, _) = apps(true);
    let mut switches = devtools.tools.switches();
    switches.hit_testing = true;
    devtools.tools.set_switches(switches);
    devtools.dispatch(&mut app, InputEvent::pointer_moved(OFF_PANEL));
    devtools.observe(&app, false, true);
    let whole = Rect::new(0.0, 0.0, VIEWPORT.width, VIEWPORT.height);
    let strokes: Vec<(Rect, Color)> = devtools
        .app
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::StrokeRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => Some((*rect, *color)),
            _ => None,
        })
        .collect();
    assert!(
        strokes.contains(&(whole, Color::rgb(90, 200, 120))),
        "the app's pressable root is outlined: {strokes:?}"
    );
    assert!(
        strokes.contains(&(whole, Color::rgb(80, 160, 255))),
        "and so is the hovered chain"
    );
}

#[test]
fn reading_the_app_for_every_tab_never_wakes_it() {
    TextSystem::bundled_only().install();
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || {
            let count = RwSignal::new(0u32);
            let (shown, press) = (count.clone(), count);
            beside_panel(
                smudge_widgets::button(move || format!("Count {}", shown.get()))
                    .on_press(move || press.update(|count| *count += 1)),
            )
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let mut switches = devtools.tools.switches();
    switches.layout_bounds = true;
    switches.focus = true;
    switches.hit_testing = true;
    devtools.tools.set_switches(switches);
    let wakes = Rc::new(Cell::new(0u32));
    let counted = Rc::clone(&wakes);
    app.set_wake_callback(move || counted.set(counted.get() + 1));

    let start = Instant::now();
    for (seconds, tab) in (0..).zip(["Inspector", "Reactive", "Access", "Live", "Frames"]) {
        let at = overlay_text(&devtools, tab);
        click(&mut devtools, &mut app, at);
        devtools.app.frame();
        let mut entries = Vec::new();
        app.visit_tree(|entry| entries.push(entry.id));
        devtools.tools.select(entries.last().copied());
        devtools.show_bounds(&app, false);
        devtools.inspect(&app, false, true);
        devtools.observe(&app, false, true);
        devtools.trace(&app, start + Duration::from_secs(seconds), false);
        devtools.app.frame();
    }
    assert_eq!(wakes.get(), 0, "the panel's reads leave the app asleep");
}

#[test]
fn a_middle_drag_that_began_on_the_app_stays_with_it_over_the_panel() {
    TextSystem::bundled_only().install();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (downs, moves, ups) = (Rc::clone(&heard), Rc::clone(&heard), Rc::clone(&heard));
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            let (downs, moves, ups) = (Rc::clone(&downs), Rc::clone(&moves), Rc::clone(&ups));
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .on_button_down(move |event| {
                    downs.borrow_mut().push(("down", event.button));
                    Handled::Yes
                })
                .on_button_move(move |event| moves.borrow_mut().push(("move", event.button)))
                .on_button_up(move |event| ups.borrow_mut().push(("up", event.button)))
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, true, Shortcut::default());
    devtools.app.frame();
    let on_panel = overlay_text(&devtools, "Frames");

    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(OFF_PANEL, PointerButton::Middle),
    );
    devtools.dispatch(&mut app, InputEvent::pointer_moved(on_panel));
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_up(on_panel, PointerButton::Middle),
    );
    devtools.dispatch(
        &mut app,
        InputEvent::pointer_down(on_panel, PointerButton::Secondary),
    );

    assert_eq!(
        *heard.borrow(),
        [
            ("down", PointerButton::Middle),
            ("move", PointerButton::Middle),
            ("up", PointerButton::Middle),
        ],
        "the drag stays with the app, and a press on the panel never reaches it"
    );
}

/// An app that fills the window and logs each step of a press it hears, and
/// the devtools over it, open or not, both laid out.
fn pressable(open: bool) -> (App, Devtools, Rc<RefCell<Vec<&'static str>>>) {
    TextSystem::bundled_only().install();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = |step: &'static str| {
        let heard = Rc::clone(&heard);
        move || heard.borrow_mut().push(step)
    };
    let (down, up, press, cancel) = (log("down"), log("up"), log("press"), log("cancel"));
    let mut app = App::new(
        AppConfig {
            viewport: VIEWPORT,
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            Element::new(Panel)
                .width(pct(100.0))
                .height(pct(100.0))
                .on_pointer_down(move |_| down())
                .on_pointer_up(move |_| up())
                .on_pointer_cancel(cancel)
                .on_press(press)
        },
    );
    app.frame();
    let mut devtools = Devtools::with(&mut app, VIEWPORT, 1.0, open, Shortcut::default());
    devtools.app.frame();
    (app, devtools, heard)
}

/// A press of `button` at `position`.
fn down(position: Point, button: PointerButton) -> InputEvent {
    InputEvent::pointer_down(position, button)
}

/// A release of `button` at `position`.
fn up(position: Point, button: PointerButton) -> InputEvent {
    InputEvent::pointer_up(position, button)
}

/// Clicks the button that folds the panel, and checks that the overlay alone
/// heard the click.
fn fold_panel(devtools: &mut Devtools, app: &mut App, heard: &RefCell<Vec<&'static str>>) {
    let before = heard.borrow().len();
    let hide = overlay_text(devtools, "Hide");
    devtools.dispatch(app, down(hide, PointerButton::Primary));
    devtools.dispatch(app, up(hide, PointerButton::Primary));
    devtools.app.frame();
    overlay_text(devtools, "Show");
    assert_eq!(heard.borrow().len(), before, "the app hears no panel click");
}

/// Hides or shows the panel with its key and lays the overlay out.
fn toggle(devtools: &mut Devtools, app: &mut App) {
    assert!(devtools.dispatch(app, key("d", Shortcut::default().modifiers)));
    devtools.app.frame();
}

#[test]
fn losing_the_window_focus_frees_the_pointer_from_a_press_on_the_app() {
    for hidden in [false, true] {
        let (mut app, mut devtools, heard) = pressable(!hidden);
        for button in [PointerButton::Primary, PointerButton::Middle] {
            devtools.dispatch(&mut app, down(OFF_PANEL, button));
        }
        devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
        assert_eq!(*heard.borrow(), ["down", "cancel"]);
        devtools.dispatch(&mut app, InputEvent::WindowFocus(true));
        if hidden {
            toggle(&mut devtools, &mut app);
        }
        fold_panel(&mut devtools, &mut app, &heard);
    }
}

#[test]
fn a_release_after_the_focus_was_lost_reaches_neither_side() {
    for (press, release) in [(ON_BODY, OFF_PANEL), (OFF_PANEL, ON_BODY)] {
        let (mut app, mut devtools, heard) = pressable(true);
        devtools.dispatch(&mut app, down(press, PointerButton::Primary));
        devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
        heard.borrow_mut().clear();
        devtools.dispatch(&mut app, InputEvent::WindowFocus(true));
        devtools.dispatch(&mut app, up(release, PointerButton::Primary));
        assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());

        click(&mut devtools, &mut app, OFF_PANEL);
        assert_eq!(*heard.borrow(), ["down", "press", "up"]);
        fold_panel(&mut devtools, &mut app, &heard);
    }
}

#[test]
fn a_press_the_window_system_takes_over_frees_the_pointer() {
    for late in [false, true] {
        let (mut app, mut devtools, heard) = pressable(true);
        devtools.dispatch(&mut app, down(OFF_PANEL, PointerButton::Primary));
        devtools.release_app_press(&mut app);
        assert_eq!(*heard.borrow(), ["down", "cancel"]);
        if late {
            devtools.dispatch(&mut app, up(ON_BODY, PointerButton::Primary));
            assert_eq!(heard.borrow().len(), 2, "a late release reaches no side");
        }
        fold_panel(&mut devtools, &mut app, &heard);
        heard.borrow_mut().clear();
        click(&mut devtools, &mut app, OFF_PANEL);
        assert_eq!(*heard.borrow(), ["down", "press", "up"]);
    }
}

#[test]
fn a_press_released_after_the_panel_hides_does_not_reach_the_app() {
    let (mut app, mut devtools, heard) = pressable(true);
    devtools.dispatch(&mut app, down(ON_BODY, PointerButton::Primary));
    toggle(&mut devtools, &mut app);
    devtools.dispatch(&mut app, up(ON_BODY, PointerButton::Primary));
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    click(&mut devtools, &mut app, ON_BODY);
    assert_eq!(*heard.borrow(), ["down", "press", "up"]);
}

/// The pressable app and the open devtools, with a primary press held that
/// just picked a node of the app.
fn picked() -> (App, Devtools, Rc<RefCell<Vec<&'static str>>>) {
    let (mut app, mut devtools, heard) = pressable(true);
    for label in ["Inspector", "Pick"] {
        let at = overlay_text(&devtools, label);
        click(&mut devtools, &mut app, at);
        devtools.app.frame();
    }
    devtools.dispatch(&mut app, down(OFF_PANEL, PointerButton::Primary));
    assert!(devtools.tools.selected().is_some());
    assert!(heard.borrow().is_empty());
    (app, devtools, heard)
}

#[test]
fn the_release_of_a_pick_stays_with_it_when_the_panel_hides() {
    let (mut app, mut devtools, heard) = picked();
    toggle(&mut devtools, &mut app);
    devtools.dispatch(&mut app, down(OFF_PANEL, PointerButton::Middle));
    devtools.dispatch(&mut app, up(OFF_PANEL, PointerButton::Primary));
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    devtools.dispatch(&mut app, up(OFF_PANEL, PointerButton::Middle));
    toggle(&mut devtools, &mut app);

    click(&mut devtools, &mut app, OFF_PANEL);
    assert_eq!(*heard.borrow(), ["down", "press", "up"]);
    fold_panel(&mut devtools, &mut app, &heard);
}

#[test]
fn a_pick_whose_release_never_arrives_takes_no_later_release() {
    for hide in [false, true] {
        let (mut app, mut devtools, heard) = picked();
        if hide {
            toggle(&mut devtools, &mut app);
        }
        devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
        devtools.dispatch(&mut app, InputEvent::WindowFocus(true));
        if hide {
            toggle(&mut devtools, &mut app);
        }
        click(&mut devtools, &mut app, OFF_PANEL);
        assert_eq!(*heard.borrow(), ["down", "press", "up"]);
        fold_panel(&mut devtools, &mut app, &heard);
    }
}

#[test]
fn a_pick_cancelled_with_the_focus_keeps_its_late_release() {
    let (mut app, mut devtools, heard) = picked();
    devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
    let moved = Point { x: 600.0, y: 400.0 };
    let released = Point { x: 650.0, y: 450.0 };
    devtools.dispatch(&mut app, InputEvent::pointer_moved(moved));
    devtools.dispatch(&mut app, up(released, PointerButton::Primary));
    assert_eq!(app.pointer_position(), moved);
    assert_ne!(devtools.app.pointer_position(), released);
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
}

#[test]
fn a_handoff_frees_only_the_button_that_started_it() {
    for (held, started) in [
        (PointerButton::Middle, PointerButton::Primary),
        (PointerButton::Primary, PointerButton::Middle),
    ] {
        for blur in [false, true] {
            let (mut app, mut devtools, _) = pressable(true);
            devtools.dispatch(&mut app, down(OFF_PANEL, held));
            devtools.dispatch(&mut app, down(OFF_PANEL, started));
            devtools.release_app_press(&mut app);
            devtools.dispatch(&mut app, up(ON_BODY, started));
            devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_BODY));
            assert_eq!(
                app.pointer_position(),
                ON_BODY,
                "the app keeps the pointer while {held:?} is down"
            );

            let end = if blur {
                InputEvent::WindowFocus(false)
            } else {
                up(ON_BODY, held)
            };
            devtools.dispatch(&mut app, end);
            devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
            assert_eq!(app.pointer_position(), ON_BODY);
            assert_eq!(devtools.app.pointer_position(), ON_PANEL);
        }
    }
}

#[test]
fn a_handoff_during_a_drag_frees_the_primary_button() {
    let (mut app, mut devtools, _) = pressable(true);
    devtools.dispatch(&mut app, down(OFF_PANEL, PointerButton::Primary));
    devtools.dispatch(&mut app, down(OFF_PANEL, PointerButton::Middle));
    let dragged = Point { x: 600.0, y: 400.0 };
    devtools.dispatch(&mut app, InputEvent::pointer_moved(dragged));
    devtools.release_app_press(&mut app);
    devtools.dispatch(&mut app, up(ON_BODY, PointerButton::Middle));
    devtools.dispatch(&mut app, InputEvent::pointer_moved(ON_PANEL));
    assert_eq!(devtools.app.pointer_position(), ON_PANEL);
}

/// Sends one event of a finger to whichever side holds it.
fn send_finger(devtools: &mut Devtools, app: &mut App, id: u64, down: bool, position: Point) {
    let (button, pointer) = (PointerButton::Primary, Pointer::touch(PointerId(id)));
    let event = if down {
        InputEvent::PointerDown {
            position,
            button,
            pointer,
        }
    } else {
        InputEvent::PointerUp {
            position,
            button,
            pointer,
        }
    };
    assert!(!devtools.dispatch(app, event));
    devtools.app.frame();
}

#[test]
fn each_finger_stays_with_the_side_it_came_down_on() {
    let (mut app, mut devtools, watched) = watched();
    send_finger(&mut devtools, &mut app, 1, true, ON_BODY);
    send_finger(&mut devtools, &mut app, 2, true, OFF_PANEL);
    let mut drag = |id, position| {
        let pointer = Pointer::touch(PointerId(id));
        devtools.dispatch(&mut app, InputEvent::PointerMoved { position, pointer });
        watched.drags.get()
    };
    assert_eq!(drag(1, OFF_PANEL), 0);
    assert_eq!(drag(2, ON_BODY), 1);
}

#[test]
fn hiding_the_panel_lets_go_of_the_finger_on_it() {
    let (mut app, mut devtools, heard) = apps(true);
    send_finger(&mut devtools, &mut app, 1, true, ON_BODY);
    devtools.dispatch(&mut app, key("d", Shortcut::default().modifiers));
    send_finger(&mut devtools, &mut app, 1, false, OFF_PANEL);
    send_finger(&mut devtools, &mut app, 2, true, OFF_PANEL);
    send_finger(&mut devtools, &mut app, 2, false, OFF_PANEL);
    assert_eq!(
        heard.presses.get(),
        1,
        "only the second finger was the app's"
    );
}

#[test]
fn a_finger_picks_a_node_without_pressing_it() {
    let (mut app, mut devtools, heard) = apps(true);
    for tab in ["Inspector", "Pick"] {
        let at = overlay_text(&devtools, tab);
        click(&mut devtools, &mut app, at);
        devtools.app.frame();
    }
    send_finger(&mut devtools, &mut app, 1, true, OFF_PANEL);
    send_finger(&mut devtools, &mut app, 1, false, OFF_PANEL);
    assert_eq!(heard.presses.get(), 0);
    assert!(!devtools.tools.is_picking());
    click(&mut devtools, &mut app, OFF_PANEL);
    assert_eq!(heard.presses.get(), 1);
}

#[test]
fn the_devtools_cover_the_app_under_their_panel_and_everywhere_while_they_pick() {
    let (mut app, mut devtools, _) = apps(true);
    let covers = |devtools: &Devtools| [ON_BODY, OFF_PANEL].map(|at| devtools.covers(at));
    assert_eq!(covers(&devtools), [true, false]);
    for tab in ["Inspector", "Pick"] {
        let at = overlay_text(&devtools, tab);
        click(&mut devtools, &mut app, at);
        devtools.app.frame();
    }
    assert_eq!(covers(&devtools), [true, true]);
    devtools.dispatch(&mut app, key("d", Shortcut::default().modifiers));
    assert_eq!(covers(&devtools), [false, false]);
}

#[test]
fn a_finger_on_the_panel_does_not_claim_its_id_after_the_focus_was_lost() {
    let (mut app, mut devtools, heard) = apps(true);
    send_finger(&mut devtools, &mut app, 1, true, ON_BODY);
    devtools.dispatch(&mut app, InputEvent::WindowFocus(false));
    devtools.dispatch(&mut app, InputEvent::WindowFocus(true));
    let moved = InputEvent::PointerMoved {
        position: OFF_PANEL,
        pointer: Pointer::touch(PointerId(1)),
    };
    devtools.dispatch(&mut app, moved);
    assert_eq!(devtools.app.pointer_position(), ON_BODY);
    send_finger(&mut devtools, &mut app, 1, true, OFF_PANEL);
    send_finger(&mut devtools, &mut app, 1, false, OFF_PANEL);
    assert_eq!(heard.presses.get(), 1);
}

#[test]
fn a_finger_whose_end_was_lost_on_the_panel_presses_the_app_the_next_time() {
    let (mut app, mut devtools, heard) = apps(true);
    send_finger(&mut devtools, &mut app, 1, true, ON_BODY);
    send_finger(&mut devtools, &mut app, 1, true, OFF_PANEL);
    send_finger(&mut devtools, &mut app, 1, false, OFF_PANEL);
    assert_eq!(heard.presses.get(), 1);
}

#[test]
fn a_pen_that_moves_onto_the_panel_leaves_the_app() {
    let (mut app, mut devtools, watched) = watched();
    let pointer = Pointer::pen(PointerId(9));
    let mut hover = |position| {
        devtools.dispatch(&mut app, InputEvent::PointerMoved { position, pointer });
        watched.hovers.get()
    };
    assert_eq!(hover(OFF_PANEL), 1);
    assert_eq!(hover(ON_BODY), 1);
    assert_eq!(hover(OFF_PANEL), 2, "it enters the app again");
}
