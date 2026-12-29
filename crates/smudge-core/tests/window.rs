//! Window commands, window state and cursors, through the public API.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::channel::channel;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::reactive::prelude::*;
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal};
use smudge_core::semantics::Role;
use smudge_core::style::{Edges, Length, WritingDirection, px};
use smudge_core::widget::panel;
use smudge_core::window::{
    self, Capability, Cursor, Output, OutputId, ResizeEdge, TiledEdges, WindowAttributes,
    WindowCommand, WindowState,
};
use smudge_test::Harness;

/// The config of a headless app that changes nothing on its own.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 200.0,
            height: 200.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// Takes the commands of an app that has only its root surface.
fn commands(app: &mut App) -> Vec<window::WindowCommand> {
    let root = app.root_surface();
    let commands = app.take_window_commands().into_iter();
    commands
        .map(|(surface, command)| {
            assert_eq!(surface, root);
            command
        })
        .collect()
}

#[test]
fn a_press_handler_that_moves_the_window_queues_one_command() {
    let mut app = App::new(config(), || {
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .on_press(window::start_move),
        )
    });
    app.frame();

    let press = Point { x: 10.0, y: 5.0 };
    app.handle_event(InputEvent::pointer_moved(press));
    app.handle_event(InputEvent::pointer_down(press, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(press, PointerButton::Primary));

    assert_eq!(
        commands(&mut app),
        vec![window::WindowCommand::Move],
        "the press that released over the panel queued exactly one command"
    );
}

#[test]
fn taking_the_commands_empties_the_queue() {
    let mut app = App::new(config(), || {
        panel()
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(20.0))
                    .on_pointer_down(|_| window::start_resize(ResizeEdge::NorthEast)),
            )
            .child(panel().width(px(40.0)).height(px(20.0)).on_press(|| {
                window::toggle_maximize();
                window::close();
            }))
    });
    app.frame();

    let first = Point { x: 10.0, y: 5.0 };
    app.handle_event(InputEvent::pointer_down(first, PointerButton::Primary));
    let second = Point { x: 50.0, y: 10.0 };
    app.handle_event(InputEvent::pointer_moved(second));
    app.handle_event(InputEvent::pointer_down(second, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(second, PointerButton::Primary));

    assert_eq!(
        commands(&mut app),
        vec![
            window::WindowCommand::Resize(ResizeEdge::NorthEast),
            window::WindowCommand::ToggleMaximize,
            window::WindowCommand::Close,
        ],
        "the commands queue in the order their handlers ran"
    );
    assert!(
        app.take_window_commands().is_empty(),
        "taking the commands empties the queue, so a headless app keeps it \
         only until a test inspects it"
    );
}

#[test]
fn maximized_reruns_a_binding_when_the_state_changes() {
    let mut app = App::new(config(), || {
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .hidden(window::maximized),
        )
    });
    app.frame();

    let mut visible = 0;
    app.visit_nodes(|_, _, _| visible += 1);
    assert_eq!(
        visible, 2,
        "the window starts unmaximized, so the node shows"
    );

    app.set_window_state(WindowState::default().with_maximized(true));
    app.frame();

    visible = 0;
    app.visit_nodes(|_, _, _| visible += 1);
    assert_eq!(
        visible, 1,
        "the binding hid the node when the state changed"
    );
}

#[test]
fn geometry_bindings_follow_resize_and_move_independently() {
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let positions = Rc::new(RefCell::new(Vec::new()));
    let on_size = Rc::clone(&sizes);
    let on_move = Rc::clone(&positions);
    let mut app = App::new(config(), move || {
        panel()
            .child(panel().hidden(move || {
                on_size.borrow_mut().push(window::size());
                false
            }))
            .child(panel().hidden(move || {
                on_move.borrow_mut().push(window::position());
                false
            }))
    });
    app.frame();

    let size = Size {
        width: 240.0,
        height: 160.0,
    };
    let position = Some(Point { x: -40.0, y: 32.0 });
    let state = WindowState::default().with_size(size);
    app.set_window_state(state);
    app.frame();
    assert_eq!(&*sizes.borrow(), &[Size::default(), size]);
    assert_eq!(&*positions.borrow(), &[None]);

    app.set_window_state(state.with_position(position));
    app.frame();
    assert_eq!(&*sizes.borrow(), &[Size::default(), size]);
    assert_eq!(&*positions.borrow(), &[None, position]);

    app.set_window_state(state);
    app.frame();
    assert_eq!(&*positions.borrow(), &[None, position, None]);
}

#[test]
fn a_wake_observes_the_complete_window_geometry_report() {
    let mut app = App::new(config(), || panel().hidden(|| window::size().width == 0.0));
    app.frame();
    let state = WindowState::default()
        .with_size(config().viewport)
        .with_position(Some(Point { x: 12.0, y: 24.0 }))
        .with_maximized(true);
    let (send, observed) = std::sync::mpsc::channel();
    app.configure(|app| {
        let position = Memo::new(window::position);
        let maximized = Memo::new(window::maximized);
        assert_eq!((position.get(), maximized.get()), (None, false));
        let root = Owner::app_root().unwrap();
        app.set_wake_callback(move || {
            root.with(|| {
                assert_eq!(position.get(), state.position);
                assert_eq!(maximized.get(), state.maximized);
                send.send((window::size(), window::position(), window::maximized()))
                    .unwrap();
            })
        });
    });
    app.set_window_state(state);
    assert_eq!(
        observed.try_recv(),
        Ok((state.size, state.position, state.maximized))
    );
}

#[test]
fn an_equal_window_state_report_reruns_no_binding() {
    let runs = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&runs);
    let mut app = App::new(config(), move || {
        let counted = Rc::clone(&counted);
        panel().child(panel().width(px(40.0)).height(px(20.0)).hidden(move || {
            counted.set(counted.get() + 1);
            window::maximized()
        }))
    });
    app.frame();

    app.set_window_state(WindowState::default().with_maximized(true));
    app.frame();
    let after_change = runs.get();

    app.set_window_state(WindowState::default().with_maximized(true));
    app.frame();
    assert_eq!(
        runs.get(),
        after_change,
        "an equal report wakes no binding that reads the state"
    );
}

#[test]
fn a_memo_that_reads_maximized_follows_every_change() {
    let mut app = App::new(config(), || {
        let maximized = Memo::new(window::maximized);
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .hidden(move || maximized.get()),
        )
    });
    app.frame();

    let mut visible = 0;
    for maximized in [true, false, true] {
        app.set_window_state(WindowState::default().with_maximized(maximized));
        app.frame();
        visible = 0;
        app.visit_nodes(|_, _, _| visible += 1);
        assert_eq!(
            visible,
            if maximized { 1 } else { 2 },
            "the memo recomputed while no owner was current and kept \
             reading the state"
        );
    }
    assert_eq!(visible, 1);
}

#[test]
fn a_window_command_with_no_live_application_does_nothing() {
    window::close();
    window::start_move();

    let kept: Rc<RefCell<Option<Owner>>> = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&kept);
    let app = App::new(config(), move || {
        slot.replace(Some(Owner::new()));
        panel()
    });
    drop(app);
    let owner = kept.take().expect("the build closure stored its owner");
    owner.with(|| {
        window::toggle_maximize();
        window::start_resize(ResizeEdge::South);
    });
    assert!(
        !owner.with(window::maximized),
        "an owner whose application is gone reads an unmaximized window"
    );
}

/// Returns the height of the first node under the root.
fn header_height(harness: &mut Harness) -> f32 {
    let mut height = None;
    harness.app().visit_nodes(|depth, _, rect| {
        if depth == 1 && height.is_none() {
            height = Some(rect.height());
        }
    });
    height.expect("the header is visible")
}

#[test]
fn releasing_a_press_restores_hover_without_running_on_press() {
    let presses = Rc::new(Cell::new(0_u32));
    let pressed = Rc::clone(&presses);
    let hovered = Rc::new(Cell::new(false));
    let hover = Rc::clone(&hovered);
    let ups = Rc::new(Cell::new(0_u32));
    let up = Rc::clone(&ups);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let pressed = Rc::clone(&pressed);
        let hover = Rc::clone(&hover);
        let up = Rc::clone(&up);
        panel()
            .child(
                panel()
                    .width(px(100.0))
                    .height(px(40.0))
                    .pressed(|patch| patch.height(px(60.0)))
                    .on_pointer_down(|_| window::start_move())
                    .on_pointer_up(move |_| up.set(up.get() + 1))
                    .on_press(move || pressed.set(pressed.get() + 1)),
            )
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(20.0))
                    .cursor(Cursor::Pointer)
                    .on_hover(move |on| hover.set(on)),
            )
    });
    harness.frame();

    let header = Point { x: 20.0, y: 20.0 };
    harness.move_to(header);
    harness.button_down(header);
    assert_eq!(commands(harness.app()), vec![window::WindowCommand::Move]);
    harness.frame();
    assert_eq!(header_height(&mut harness), 60.0, "the press style shows");
    // The window system took the press for the move, so its release never
    // reaches the app.
    harness.app().release_press();
    assert_eq!(ups.get(), 1, "the header hears the press end");
    harness.frame();
    assert_eq!(
        header_height(&mut harness),
        40.0,
        "the pressed state, and the style it drew, ended with the press"
    );
    harness.event(InputEvent::pointer_left());

    harness.move_to(Point { x: 120.0, y: 10.0 });
    assert!(
        hovered.get(),
        "hover follows the pointer again once the press is released"
    );
    assert_eq!(harness.app().cursor(), Cursor::Pointer);

    harness.button_up(Point { x: 20.0, y: 20.0 });
    assert_eq!(
        presses.get(),
        0,
        "a press that the window system took does not count as a press"
    );
}

#[test]
fn the_release_of_a_press_the_window_system_refused_reaches_no_handler() {
    let ups = Rc::new(Cell::new(0_u32));
    let up = Rc::clone(&ups);
    let presses = Rc::new(Cell::new(0_u32));
    let pressed = Rc::clone(&presses);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let up = Rc::clone(&up);
        let pressed = Rc::clone(&pressed);
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(40.0))
                .on_pointer_down(|_| window::start_move())
                .on_pointer_up(move |_| up.set(up.get() + 1))
                .on_press(move || pressed.set(pressed.get() + 1)),
        )
    });
    harness.frame();

    let header = Point { x: 20.0, y: 20.0 };
    harness.move_to(header);
    harness.button_down(header);
    harness.app().release_press();
    assert_eq!(ups.get(), 1, "releasing the press ends it once");

    // The window system refused the move, so the release arrives after all.
    harness.button_up(header);
    assert_eq!(
        ups.get(),
        1,
        "the late release does not end the press again"
    );

    harness.button_down(header);
    harness.button_up(header);
    assert_eq!(
        (ups.get(), presses.get()),
        (2, 1),
        "the next press and release count as usual"
    );
}

#[test]
fn a_new_press_after_a_released_press_keeps_its_own_release() {
    let ups = Rc::new(Cell::new(0_u32));
    let up = Rc::clone(&ups);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let up = Rc::clone(&up);
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(40.0))
                .on_pointer_down(|_| window::start_move())
                .on_pointer_up(move |_| up.set(up.get() + 1)),
        )
    });
    harness.frame();

    let header = Point { x: 20.0, y: 20.0 };
    harness.move_to(header);
    harness.button_down(header);
    harness.app().release_press();
    assert_eq!(ups.get(), 1);

    // The window system took the press and its release, so the next thing
    // the app hears is a new press, here on empty space, whose release over
    // the header must reach the header.
    let empty = Point { x: 150.0, y: 150.0 };
    harness.move_to(empty);
    harness.button_down(empty);
    harness.button_up(header);
    assert_eq!(ups.get(), 2, "the new press's release is heard");
}

#[test]
fn cursor_follows_the_hovered_chain_and_a_nested_setter_wins() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(200.0))
                .height(px(40.0))
                .cursor(Cursor::Pointer)
                .child(
                    panel()
                        .absolute()
                        .inset(Edges {
                            top: px(0.0),
                            right: px(50.0),
                            bottom: px(0.0),
                            left: px(100.0),
                        })
                        .cursor(Cursor::Text),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 125.0, y: 20.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "the deepest setter under the pointer wins"
    );

    harness.move_to(Point { x: 50.0, y: 20.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "over the parent alone, the parent's cursor shows"
    );

    harness.move_to(Point { x: 150.0, y: 150.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Default,
        "over no node that sets one, the default shows"
    );
}

#[test]
fn a_bound_cursor_follows_its_signal() {
    let wide = RwSignal::new(true);
    let wide_for_width = wide.clone();
    let wide_for_cursor = wide.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(move || {
                    if wide_for_width.get() {
                        Length::px(200.0)
                    } else {
                        Length::px(40.0)
                    }
                })
                .height(px(40.0))
                .cursor(move || {
                    Some(if wide_for_cursor.get() {
                        Cursor::Resize(ResizeEdge::East)
                    } else {
                        Cursor::Pointer
                    })
                }),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 150.0, y: 20.0 });
    assert_eq!(harness.app().cursor(), Cursor::Resize(ResizeEdge::East));

    wide.set(false);
    harness.frame();
    assert!(
        harness.app().cursor() == Cursor::Default,
        "the node shrank away from the pointer, so nothing under it sets a \
         cursor"
    );

    harness.move_to(Point { x: 20.0, y: 20.0 });
    assert_eq!(harness.app().cursor(), Cursor::Pointer);
}

#[test]
fn a_cursor_only_child_leaves_the_press_to_its_parent() {
    let presses = Rc::new(Cell::new(0_u32));
    let pressed = Rc::clone(&presses);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let pressed = Rc::clone(&pressed);
        panel().child(
            panel()
                .width(px(120.0))
                .height(px(40.0))
                .on_press(move || pressed.set(pressed.get() + 1))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .cursor(Cursor::Text),
                ),
        )
    });
    harness.frame();

    let over_child = Point { x: 20.0, y: 10.0 };
    harness.move_to(over_child);
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "the child that sets no handler still shows its cursor"
    );
    harness.click(over_child);
    assert_eq!(
        presses.get(),
        1,
        "a press on a child that only sets a cursor reaches the parent's \
         handler"
    );
}

#[test]
fn a_cursor_only_child_keeps_the_focus_on_its_focusable_parent() {
    let focused = Rc::new(Cell::new(false));
    let focus = Rc::clone(&focused);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(120.0))
                .height(px(40.0))
                .focusable()
                .on_focus(move |on| focus.set(on))
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .cursor(Cursor::Text),
                ),
        )
    });
    harness.frame();

    harness.click(Point { x: 20.0, y: 10.0 });
    assert!(
        focused.get(),
        "a press on a child that only sets a cursor focuses the parent"
    );
}

#[test]
fn a_disabled_node_shows_no_cursor_of_its_own() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(120.0))
                .height(px(40.0))
                .cursor(Cursor::Pointer)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .disabled(true)
                        .cursor(Cursor::Text),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 20.0, y: 10.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "a disabled node passes the cursor choice to its ancestors"
    );
}

#[test]
fn the_cursor_resets_when_the_pointer_leaves() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(40.0))
                .height(px(20.0))
                .cursor(Cursor::Pointer),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 20.0, y: 10.0 });
    assert_eq!(harness.app().cursor(), Cursor::Pointer);
    harness.event(InputEvent::pointer_left());
    assert_eq!(harness.app().cursor(), Cursor::Default);
}

#[test]
fn a_bound_cursor_of_none_falls_back_to_the_ancestor() {
    let own = RwSignal::new(true);
    let own_cursor = own.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(120.0))
                .height(px(40.0))
                .cursor(Cursor::Text)
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .cursor(move || own_cursor.get().then_some(Cursor::Pointer)),
                ),
        )
    });
    harness.frame();

    harness.move_to(Point { x: 20.0, y: 10.0 });
    assert_eq!(harness.app().cursor(), Cursor::Pointer);

    own.set(false);
    harness.frame();
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "a binding that sets no cursor leaves the choice to the ancestor"
    );
}

#[test]
fn a_press_keeps_the_cursor_of_a_cursor_only_child_under_the_pointer() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(120.0))
                .height(px(40.0))
                .cursor(Cursor::Text)
                .on_press(|| {})
                .child(
                    panel()
                        .width(px(40.0))
                        .height(px(20.0))
                        .cursor(Cursor::Pointer),
                ),
        )
    });
    harness.frame();

    let over_child = Point { x: 20.0, y: 10.0 };
    harness.move_to(over_child);
    harness.button_down(over_child);
    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "the press lands on the parent, but the child under the pointer \
         keeps its cursor"
    );

    harness.move_to(Point { x: 180.0, y: 180.0 });
    assert_eq!(
        harness.app().cursor(),
        Cursor::Text,
        "dragged away from the pressed node, its own cursor shows"
    );
    harness.button_up(Point { x: 180.0, y: 180.0 });
}

#[test]
fn the_latest_title_and_icon_reach_the_windowing_layer_once() {
    let icon = smudge_core::image::Image::from_straight_rgba(1, 1, vec![255, 0, 0, 255])
        .expect("the buffer holds one pixel");
    let shown = icon.clone();
    let mut app = App::new(config(), move || {
        let shown = shown.clone();
        panel().child(panel().width(px(40.0)).height(px(20.0)).on_press(move || {
            window::set_title("map.map");
            window::set_title("*map.map");
            window::set_icon(Some(shown.clone()));
        }))
    });
    app.frame();
    assert_eq!(app.take_window_title(), None, "nothing set yet");

    app.handle_event(InputEvent::pointer_down(
        Point { x: 10.0, y: 10.0 },
        PointerButton::Primary,
    ));
    app.handle_event(InputEvent::pointer_up(
        Point { x: 10.0, y: 10.0 },
        PointerButton::Primary,
    ));

    assert_eq!(app.take_window_title().as_deref(), Some("*map.map"));
    assert_eq!(app.take_window_title(), None, "taking it empties it");
    let taken = app.take_window_icon().expect("an icon was set");
    assert_eq!(taken.map(|image| image.id()), Some(icon.id()));
    assert!(app.take_window_icon().is_none());
}

#[test]
fn taking_the_icon_away_reaches_the_windowing_layer() {
    let mut app = App::new(config(), || {
        window::set_icon(None);
        panel()
    });
    app.frame();

    assert!(matches!(app.take_window_icon(), Some(None)));
}

#[test]
fn bindings_follow_app_scale_but_ignore_resizes_at_the_same_scale() {
    use smudge_core::element::Element;
    use smudge_core::paint::PaintOp;
    use smudge_core::widget::{MeasureInput, PaintCx, Widget};

    struct ScaleProbe;
    impl Widget for ScaleProbe {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn measure(&mut self, input: MeasureInput) -> Option<Size> {
            Some(Size {
                width: 20.0 * input.scale,
                height: 10.0,
            })
        }
    }

    let measured_width = |app: &App| {
        app.semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::Label)
            .unwrap()
            .bounds
            .width()
    };
    let observed = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&observed);
    let mut app = App::new(
        AppConfig {
            scale: 1.5,
            ..config()
        },
        move || {
            panel()
                .row()
                .child(Element::new(ScaleProbe).role(Role::Label))
                .hidden(move || {
                    seen.borrow_mut().push(window::scale());
                    false
                })
        },
    );
    app.frame();
    assert_eq!(&*observed.borrow(), &[1.5]);

    assert_eq!(measured_width(&app), 30.0);
    app.set_wake_callback(|| panic!("redraw interrupted"));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.set_viewport(config().viewport, 2.0);
    }));
    assert!(result.is_err());
    app.set_wake_callback(|| {});
    app.frame();
    assert_eq!(measured_width(&app), 40.0);
    assert_eq!(&*observed.borrow(), &[1.5, 2.0]);

    let viewport = Size {
        width: 80.0,
        height: 40.0,
    };
    app.set_viewport(viewport, 2.0);
    app.frame();
    assert_eq!(&*observed.borrow(), &[1.5, 2.0]);
}

#[test]
fn app_direction_notifies_bindings_and_mirrors_inherited_rows_once() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let observed = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&observed);
    let mut app = App::new(config(), move || {
        panel()
            .column()
            .child(
                panel().row().height(px(20.0)).child(
                    panel()
                        .width(px(30.0))
                        .height(px(20.0))
                        .role(Role::Group)
                        .accessible_label("inherited"),
                ),
            )
            .child(
                panel()
                    .row()
                    .writing_direction(LeftToRight)
                    .height(px(20.0))
                    .child(
                        panel()
                            .width(px(30.0))
                            .height(px(20.0))
                            .role(Role::Group)
                            .accessible_label("override")
                            .hidden(move || {
                                seen.borrow_mut().push(window::writing_direction());
                                false
                            }),
                    ),
            )
    });
    let positions = |app: &App| {
        ["inherited", "override"].map(|label| {
            app.semantics_nodes()
                .into_iter()
                .find(|node| node.label.as_deref() == Some(label))
                .unwrap()
                .bounds
                .x0
        })
    };

    app.frame();
    assert_eq!(&*observed.borrow(), &[LeftToRight]);
    assert_eq!(positions(&app), [0.0, 0.0]);

    app.set_wake_callback(|| panic!("redraw interrupted"));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.set_writing_direction(RightToLeft);
    }));
    assert!(result.is_err());
    app.set_wake_callback(|| {});
    app.configure(|_| assert_eq!(window::writing_direction(), RightToLeft));
    app.frame();
    assert!(app.stats().layout_ran);
    assert_eq!(&*observed.borrow(), &[LeftToRight, RightToLeft]);
    assert_eq!(positions(&app), [170.0, 0.0]);

    app.set_writing_direction(RightToLeft);
    assert!(!app.needs_frame());
    app.frame();
    assert!(!app.stats().layout_ran);
    assert_eq!(&*observed.borrow(), &[LeftToRight, RightToLeft]);

    app.remount(|| {
        panel().column().child(
            panel()
                .row()
                .child(panel().width(px(30.0)).height(px(20.0)).role(Role::Group)),
        )
    });
    app.frame();
    assert_eq!(
        app.semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::Group)
            .unwrap()
            .bounds
            .x0,
        170.0
    );
}

#[test]
fn a_bound_subtree_override_survives_layout_style_changes() {
    use WritingDirection::{LeftToRight, RightToLeft};

    let mirrored = RwSignal::new(false);
    let height = RwSignal::new(30.0);
    let direction_source = mirrored.clone();
    let height_source = height.clone();
    let mut app = App::new(config(), move || {
        panel().column().child(
            panel()
                .row()
                .writing_direction(move || {
                    if direction_source.get() {
                        RightToLeft
                    } else {
                        LeftToRight
                    }
                })
                .height(move || px(height_source.get()))
                .role(Role::Group)
                .accessible_label("row")
                .child(
                    panel()
                        .width(px(20.0))
                        .height(px(10.0))
                        .role(Role::Group)
                        .accessible_label("child"),
                ),
        )
    });
    let bounds = |app: &App, label| {
        app.semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label))
            .unwrap()
            .bounds
    };

    app.set_writing_direction(RightToLeft);
    app.frame();
    assert_eq!(bounds(&app, "child").x0, 0.0);
    mirrored.set(true);
    app.frame();
    assert!(app.stats().layout_ran);
    assert_eq!(bounds(&app, "child").x0, 180.0);
    assert_eq!(bounds(&app, "row").height(), 30.0);

    height.set(35.0);
    app.frame();
    assert_eq!(bounds(&app, "row").height(), 35.0);
    assert_eq!(bounds(&app, "child").x0, 180.0);

    mirrored.set(true);
    app.frame();
    assert!(!app.stats().layout_ran);
}

#[test]
fn a_panicking_direction_handler_leaves_descendant_layout_and_wakes_current() {
    use WritingDirection::RightToLeft;
    use smudge_core::element::Element;
    use smudge_core::paint::PaintOp;
    use smudge_core::widget::{PaintCx, Widget};

    struct Root;
    impl Widget for Root {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn writing_direction_changed(&mut self, direction: WritingDirection) {
            if direction == RightToLeft {
                panic!("widget interrupted");
            }
        }
    }

    let mut app = App::new(config(), || {
        Element::new(Root).column().child(panel().row().child(
            panel().width(px(30.)).role(Role::Label).hidden(|| {
                window::writing_direction();
                false
            }),
        ))
    });
    app.frame();
    let wakes = Rc::new(Cell::new(0));
    let seen = wakes.clone();
    app.set_wake_callback(move || {
        seen.set(seen.get() + 1);
        panic!("redraw interrupted");
    });
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.set_writing_direction(RightToLeft);
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"widget interrupted"));
    assert_eq!(wakes.get(), 1);
    app.set_wake_callback(|| {});
    app.configure(|_| assert_eq!(window::writing_direction(), RightToLeft));
    app.frame();
    let leaf = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .unwrap();
    assert_eq!(leaf.bounds.x0, 170.);
}

#[test]
fn minimizing_and_the_window_menu_reach_the_windowing_layer() {
    let mut app = App::new(config(), || {
        panel()
            .width(px(40.0))
            .height(px(20.0))
            .on_press(window::minimize)
            .on_context_menu(|_| window::show_menu())
    });
    app.set_capabilities([Capability::Minimize, Capability::WindowMenu]);
    app.frame();

    let at = Point { x: 10.0, y: 5.0 };
    app.handle_event(InputEvent::pointer_moved(at));
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Secondary));

    assert_eq!(
        commands(&mut app),
        vec![
            window::WindowCommand::Minimize,
            window::WindowCommand::ShowMenu(at),
        ]
    );
}

#[test]
fn what_code_asks_of_a_window_reaches_the_windowing_layer_in_order() {
    use window::WindowCommand;

    let mut app = App::new(config(), panel);
    app.set_capabilities([
        Capability::Fullscreen,
        Capability::Position,
        Capability::Level,
        Capability::TaskbarExclusion,
    ]);
    let corner = Point { x: -40.0, y: 8.0 };
    let (small, large) = (Size::new(200.0, 100.0), Size::new(800.0, 600.0));
    app.configure(|_| {
        window::set_resizable(true);
        window::set_min_size(Some(small));
        window::set_max_size(None);
        window::set_size(large);
        window::set_fullscreen(true);
        window::set_position(corner);
        window::set_level(window::WindowLevel::AlwaysOnTop);
        window::set_taskbar(false);
        window::request_attention();
    });
    assert_eq!(
        commands(&mut app),
        [
            WindowCommand::SetResizable(true),
            WindowCommand::SetMinSize(Some(small)),
            WindowCommand::SetMaxSize(None),
            WindowCommand::SetSize(large),
            WindowCommand::SetFullscreen(true),
            WindowCommand::SetPosition(corner),
            WindowCommand::SetLevel(window::WindowLevel::AlwaysOnTop),
            WindowCommand::SetTaskbar(false),
            WindowCommand::RequestAttention,
        ]
    );
}

#[test]
fn a_command_that_the_window_system_cannot_do_warns_once() {
    if std::env::var_os("SMUDGE_TEST_WARNS").is_none() {
        let name = "a_command_that_the_window_system_cannot_do_warns_once";
        let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", "--nocapture", name])
            .env("SMUDGE_TEST_WARNS", "1")
            .output()
            .expect("the test runs again");
        assert!(output.status.success(), "{output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(said.matches("minimizing a window").count(), 1, "{said}");
        assert_eq!(said.matches("covering a screen").count(), 1, "{said}");
        return;
    }
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        window::minimize();
        window::set_fullscreen(true);
        window::set_fullscreen(false);
        window::minimize();
    });
    assert_eq!(commands(&mut app), []);
}

#[test]
fn a_window_state_reruns_only_the_readers_of_what_changed() {
    let runs = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&runs);
    let mut app = App::new(config(), move || {
        let (fullscreen, tiled, resizable) = (Rc::clone(&seen), Rc::clone(&seen), seen);
        panel()
            .child(panel().hidden(move || {
                fullscreen
                    .borrow_mut()
                    .push(format!("fullscreen {}", window::fullscreen()));
                false
            }))
            .child(panel().hidden(move || {
                let edges = window::tiled();
                tiled
                    .borrow_mut()
                    .push(format!("tiled {} {}", edges.top, edges.left));
                false
            }))
            .child(panel().hidden(move || {
                resizable
                    .borrow_mut()
                    .push(format!("resizable {}", window::resizable()));
                false
            }))
    });
    app.frame();
    assert_eq!(
        *runs.borrow(),
        ["fullscreen false", "tiled false false", "resizable true"],
        "a window that reports nothing floats and can be resized"
    );

    let tiled = TiledEdges {
        left: true,
        ..TiledEdges::default()
    };
    let steps = [
        (WindowState::default().with_tiled(tiled), "tiled false true"),
        (
            WindowState::default()
                .with_tiled(tiled)
                .with_fullscreen(true),
            "fullscreen true",
        ),
        (
            WindowState::default()
                .with_tiled(tiled)
                .with_fullscreen(true)
                .with_resizable(false),
            "resizable false",
        ),
    ];
    for (state, expected) in steps {
        runs.borrow_mut().clear();
        app.set_window_state(state);
        app.frame();
        assert_eq!(*runs.borrow(), [expected]);
    }
}

#[test]
fn the_title_reads_as_it_opened_and_as_code_or_the_window_system_change_it() {
    let shown = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&shown);
    let mut app = App::new(config(), move || {
        panel()
            .width(px(40.0))
            .height(px(20.0))
            .on_press(|| window::set_title("From code"))
            .child(panel().hidden(move || {
                seen.borrow_mut().push(window::title());
                false
            }))
    });
    app.set_window_title("Opened");
    app.frame();
    assert_eq!(
        app.take_window_title(),
        None,
        "a title the windowing layer reports does not go back to it"
    );

    let at = Point { x: 10.0, y: 5.0 };
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
    app.frame();
    assert_eq!(app.take_window_title().as_deref(), Some("From code"));

    app.set_window_title("From code");
    app.frame();
    assert_eq!(*shown.borrow(), ["", "Opened", "From code"]);
}

#[test]
fn a_window_opened_by_code_reads_the_title_it_opened_with() {
    let shown = Rc::new(RefCell::new(String::new()));
    let seen = Rc::clone(&shown);
    let mut app = App::new(config(), panel);
    app.open_surface(WindowAttributes::new().title("Second"), move || {
        *seen.borrow_mut() = window::title();
        panel()
    });
    app.frame();
    assert_eq!(*shown.borrow(), "Second");
}

#[test]
fn a_window_system_without_minimizing_and_menus_is_not_asked_for_them() {
    let mut app = App::new(config(), || {
        panel().width(px(60.0)).height(px(60.0)).on_press(|| {
            window::minimize();
            window::show_menu();
            window::toggle_maximize();
        })
    });
    app.frame();
    let click = |app: &mut App| {
        let at = Point { x: 10.0, y: 10.0 };
        app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
        app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
        commands(app)
    };
    assert_eq!(click(&mut app), [WindowCommand::ToggleMaximize]);
    app.set_capabilities([Capability::Minimize, Capability::WindowMenu]);
    assert_eq!(
        click(&mut app),
        [
            WindowCommand::Minimize,
            WindowCommand::ShowMenu(Point { x: 10.0, y: 10.0 }),
            WindowCommand::ToggleMaximize,
        ]
    );
}

#[test]
fn an_effect_hears_each_change_of_the_activity_once_and_without_a_frame() {
    use window::Activity::{Active, Paused, Stopped};
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&heard);
    let mut app = App::new(config(), move || {
        RenderEffect::new(move || log.borrow_mut().push(window::activity()));
        panel()
    });
    app.frame();
    for activity in [Active, Paused, Paused, Stopped, Paused, Active] {
        app.set_activity(activity);
    }
    assert_eq!(
        heard.take(),
        [Active, Paused, Stopped, Paused, Active],
        "an app starts in front"
    );
    app.frame();
    assert_eq!(heard.take(), []);

    app.set_activity(Paused);
    let log = Rc::clone(&heard);
    let other = app.open_surface(WindowAttributes::new(), move || {
        RenderEffect::new(move || log.borrow_mut().push(window::activity()));
        panel()
    });
    assert_eq!(heard.take(), [Paused, Paused], "a new surface knows it");
    app.surface_mut(other.id())
        .expect("it is open")
        .set_activity(Stopped);
    assert_eq!(heard.take(), [Stopped, Stopped], "all surfaces hear it");
    assert_eq!(window::activity(), Active, "nothing stopped without an app");
}

#[test]
fn an_effect_reacts_to_a_message_without_a_frame() {
    let seen = Rc::new(Cell::new(0));
    let (log, count) = (Rc::clone(&seen), RwSignal::new(0));
    let written = count.clone();
    let mut app = App::new(config(), move || {
        RenderEffect::new(move || log.set(count.get()));
        panel()
    });
    app.frame();
    let mut sender = None;
    app.configure(|_| sender = Some(channel(move |value| written.set(value))));
    let sent = sender.expect("the setup ran").send(7);
    assert!(sent.is_ok());
    assert!(app.has_waiting_work());
    app.run_waiting_work();
    assert_eq!(seen.get(), 7);
}

#[test]
fn the_screen_stays_on_until_the_last_request_ends() {
    let mut app = App::new(config(), panel);
    let mut requests = Vec::new();
    app.configure(|_| requests.extend([window::inhibit_idle(), window::inhibit_idle()]));
    assert!(app.idle_inhibited());
    requests.pop();
    assert!(app.idle_inhibited(), "the first one still asks");
    requests.pop();
    assert!(!app.idle_inhibited());
}

#[test]
fn the_lowest_live_limit_of_the_frame_rate_counts() {
    let mut app = App::new(config(), panel);
    assert_eq!(app.frame_rate_limit(), None);
    let mut limits = Vec::new();
    app.configure(|_| limits.extend([60.0, 30.0, 90.0].map(window::limit_frame_rate)));
    assert_eq!(app.frame_rate_limit(), Some(30.0));
    limits.remove(1);
    assert_eq!(app.frame_rate_limit(), Some(60.0));
    limits.clear();
    assert_eq!(app.frame_rate_limit(), None);
}

#[test]
fn a_frame_rate_without_a_meaning_limits_nothing() {
    let mut app = App::new(config(), panel);
    let mut limits = Vec::new();
    app.configure(|_| {
        let rates = [f32::NAN, 0.0, -0.0, -60.0, f32::INFINITY, f32::NEG_INFINITY];
        limits.extend(rates.map(window::limit_frame_rate));
    });
    assert_eq!(app.frame_rate_limit(), None);
    app.configure(|_| limits.push(window::limit_frame_rate(f32::MIN_POSITIVE)));
    assert_eq!(app.frame_rate_limit(), Some(1.0), "the app still draws");
}

#[test]
fn effects_of_one_scope_keep_the_screen_on_each_for_itself() {
    let states = [RwSignal::new(true), RwSignal::new(true)];
    let follows = states.clone();
    let mut page = None;
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        let scope = Owner::new();
        scope.with(|| {
            for state in follows {
                let awake = Cell::new(None);
                RenderEffect::new(move || awake.set(state.get().then(window::inhibit_idle)));
            }
        });
        page = Some(scope);
    });
    app.frame();
    assert!(app.idle_inhibited());
    states[1].set(false);
    app.frame();
    assert!(app.idle_inhibited(), "the first effect still asks");
    states[0].set(false);
    app.frame();
    assert!(!app.idle_inhibited());
    states[1].set(true);
    app.frame();
    assert!(app.idle_inhibited());
    page.expect("the setup ran").cleanup();
    assert!(!app.idle_inhibited(), "a closed page asks for nothing");
}

#[test]
fn a_link_is_answered_once_in_the_scope_that_opened_it() {
    let answers = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(), panel);
    let mut scopes = Vec::new();
    app.configure(|_| scopes.extend([Owner::new(), Owner::new()]));
    for (scope, url) in scopes.iter().zip(["https://a.example", "MAILTO:b@example"]) {
        let answers = Rc::clone(&answers);
        scope.with(|| {
            window::open_url(url, move |opened| {
                answers
                    .borrow_mut()
                    .push((url, opened, Owner::current().is_some()));
            });
        });
    }
    let mut requests = app.take_url_requests();
    assert_eq!(app.take_url_requests().len(), 0);
    let urls: Vec<_> = requests.iter().map(|request| request.url()).collect();
    assert_eq!(urls, ["https://a.example", "MAILTO:b@example"]);

    scopes[0].cleanup();
    let mail = requests.pop().expect("two links");
    mail.answer(Err(window::OpenUrlError::NoApp));
    let gone = requests.pop().expect("two links");
    gone.answer(Ok(()));
    assert_eq!(
        answers.take(),
        [("MAILTO:b@example", Err(window::OpenUrlError::NoApp), true)],
        "a scope that is gone hears nothing"
    );
}

#[test]
fn a_link_that_could_reach_into_the_device_is_refused() {
    let refused = [
        "",
        "example.com",
        "https:",
        "file:///etc/hosts",
        "content://contacts/people",
        "javascript:alert(1)",
        "intent://scan#Intent;end",
        "tel:123",
        " https://example.com",
        "https:\n",
        "https://example.com ",
        "https://example.com/a b",
        "https://example.com/\u{0}",
        "https://exam\tple.com",
        "https://example.com/\u{a0}",
    ];
    let answers = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        for url in refused {
            let answers = Rc::clone(&answers);
            window::open_url(url, move |opened| answers.borrow_mut().push((url, opened)));
        }
    });
    assert_eq!(answers.take(), [], "the answer comes after the call");
    assert_eq!(app.take_url_requests().len(), 0);
    assert_eq!(
        answers.take(),
        refused.map(|url| (url, Err(window::OpenUrlError::Scheme)))
    );
}

#[test]
fn a_link_opened_in_the_answer_to_a_refused_one_is_handed_out_with_it() {
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        window::open_url("file:///a", |_| {
            window::open_url("file:///b", |_| {
                window::open_url("https://c.example", |_| {})
            });
        });
    });
    let requests = app.take_url_requests();
    let urls: Vec<_> = requests.iter().map(|request| request.url()).collect();
    assert_eq!(urls, ["https://c.example"]);
}

#[test]
fn a_refused_link_that_always_opens_another_does_not_hold_the_app_up() {
    fn again(count: Rc<Cell<u32>>) {
        window::open_url("file:///a", move |_| {
            count.set(count.get() + 1);
            assert!(count.get() < 10_000, "the app never gets on");
            again(count);
        });
    }
    let count = Rc::new(Cell::new(0));
    let mut app = App::new(config(), panel);
    let counted = Rc::clone(&count);
    app.configure(|_| again(counted));
    assert_eq!(app.take_url_requests().len(), 0);
    let first = count.get();
    app.take_url_requests();
    assert!(count.get() > first, "the rest is answered the next time");
}

#[test]
fn a_link_that_nobody_answers_is_unavailable() {
    let answers = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(), panel);
    let mut scopes = Vec::new();
    app.configure(|_| scopes.extend([Owner::new(), Owner::new()]));
    for (name, scope) in ["kept", "gone"].into_iter().zip(&scopes) {
        let answers = Rc::clone(&answers);
        scope.with(|| {
            window::open_url("https://example.com", move |opened| {
                answers.borrow_mut().push((name, opened));
            });
        });
    }
    scopes[1].cleanup();
    drop(app.take_url_requests());
    assert_eq!(
        answers.take(),
        [("kept", Err(window::OpenUrlError::Unavailable))]
    );
}

fn monitor(name: &str, x: f32) -> Output {
    let mut output = Output::new(OutputId::unique());
    output.name = Some(name.to_owned());
    output.position = Point { x, y: 0.0 };
    output.size = Size::new(1920.0, 1080.0);
    output
}

#[test]
fn a_reader_of_the_monitors_reruns_once_for_each_change() {
    let seen: Rc<RefCell<Vec<Vec<Option<String>>>>> = Rc::default();
    let log = Rc::clone(&seen);
    let mut app = App::new(config(), move || {
        RenderEffect::new(move || {
            let names = window::outputs().into_iter().map(|output| output.name);
            log.borrow_mut().push(names.collect());
        });
        panel()
    });
    app.frame();
    assert_eq!(seen.take(), [vec![]], "nothing told the app of a monitor");

    let (left, right) = (monitor("left", 0.0), monitor("right", 1920.0));
    app.set_outputs(vec![left.clone(), right.clone()]);
    app.frame();
    let both = vec![Some("left".to_owned()), Some("right".to_owned())];
    assert_eq!(seen.take(), [both]);
    app.set_outputs(vec![left.clone(), right]);
    app.frame();
    assert_eq!(seen.take(), Vec::<Vec<_>>::new());
    app.set_outputs(vec![left]);
    app.frame();
    assert_eq!(seen.take(), [vec![Some("left".to_owned())]]);
}

#[test]
fn a_window_reports_its_monitor_once_when_another_one_goes_away() {
    let seen: Rc<RefCell<Vec<Option<Output>>>> = Rc::default();
    let log = Rc::clone(&seen);
    let mut app = App::new(config(), move || {
        RenderEffect::new(move || log.borrow_mut().push(window::output()));
        panel()
    });
    let (left, right) = (monitor("left", 0.0), monitor("right", 1920.0));
    app.set_outputs(vec![left.clone(), right.clone()]);
    app.set_output(Some(right.id));
    app.frame();
    assert_eq!(seen.take().last(), Some(&Some(right)));

    app.set_outputs(vec![left.clone()]);
    app.set_output(Some(left.id));
    app.frame();
    assert_eq!(seen.take(), [Some(left)]);
}

#[test]
fn a_window_asks_for_a_monitor_by_its_name() {
    let goal = OutputId::unique();
    let mut app = App::new(config(), panel);
    app.configure(|_| window::set_output(goal));
    assert_eq!(commands(&mut app), [WindowCommand::MoveTo(goal)]);
}
