//! Checks the work benchmark scenes produce before rasterization.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smudge_core::app::{AppConfig, RepaintMode};
use smudge_core::geometry::{Color, PixelRect, Rect};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::reactive::{Read, Set};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::theme::ColorScheme;
use smudge_core::theme::{ColorToken, Theme};

use super::{
    App, FIELD_POINT, InputEvent, LABELS, PointerButton, Scene, Shared, WHEEL_STEP,
    step_fixed_list, step_input_with, step_scroll_with,
};

fn mount(key: &str) -> (&'static Scene, Shared, App) {
    mount_with_warmup(key, 0)
}

fn mount_with_warmup(key: &str, warmup: u32) -> (&'static Scene, Shared, App) {
    let scene = Scene::by_key(key).expect("the scene is available from the command line");
    let (build, driver) = scene.mount(warmup);
    let mut app = App::new(
        AppConfig {
            viewport: scene.viewport,
            scale: 1.0,
            clear_color: crate::CLEAR_COLOR.into(),
            repaint: RepaintMode::Damage,
        },
        build,
    );
    app.set_color_scheme(Some(ColorScheme::Dark));
    app.frame();
    (scene, driver, app)
}

fn labels(app: &App) -> Vec<SemanticsNode> {
    let labels: Vec<_> = app
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::Label)
        .collect();
    assert_eq!(labels.len(), LABELS);
    labels
}

#[test]
fn changing_all_text_widths_reflows_the_grid() {
    let (scene, driver, mut app) = mount("s10");
    scene.step(&driver, &mut app, 0);
    app.frame();
    let narrow = labels(&app);
    scene.step(&driver, &mut app, 1);
    app.frame();
    let wide = labels(&app);
    assert!(narrow.iter().zip(&wide).all(|(before, after)| {
        before.value != after.value && before.bounds.width() < after.bounds.width()
    }));
    assert!(narrow[7].bounds.y0 < wide[7].bounds.y0);
}

#[test]
fn changing_text_color_repaints_all_labels_without_layout() {
    let (scene, driver, mut app) = mount("s11");
    app.mark_pieces();
    let mut colors = Vec::new();
    for frame in 0..2 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let painted: Vec<_> = output
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs {
                    brush: smudge_core::brush::Brush::Solid(color),
                    ..
                }) => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(painted.len(), LABELS);
        assert!(!app.stats().layout_ran);
        colors.push(painted);
    }
    assert!(colors[0].iter().zip(&colors[1]).all(|(a, b)| a != b));
}

#[test]
fn changing_one_label_moves_an_unchanged_sibling_to_another_row() {
    let (scene, driver, mut app) = mount("s12");
    scene.step(&driver, &mut app, 0);
    app.frame();
    let narrow = labels(&app);
    scene.step(&driver, &mut app, 1);
    app.frame();
    let wide = labels(&app);
    assert_ne!(narrow[0].value, wide[0].value);
    assert!(narrow[0].bounds.width() < wide[0].bounds.width());
    assert!(
        narrow[1..]
            .iter()
            .zip(&wide[1..])
            .all(|(before, after)| before.value == after.value)
    );
    assert!(narrow[7].bounds.y0 < wide[7].bounds.y0);
}

#[test]
fn a_settings_frame_changes_only_the_first_slider() {
    let (scene, driver, mut app) = mount("s13");
    let mut previous = app.semantics_nodes();
    let kinds = [
        Role::CheckBox,
        Role::Switch,
        Role::Slider,
        Role::Group,
        Role::SpinButton,
        Role::ProgressBar,
    ];
    let controls: Vec<_> = previous
        .iter()
        .filter(|node| kinds.contains(&node.role))
        .collect();
    assert_eq!(controls.len(), 50);
    for (row, node) in controls.iter().enumerate() {
        assert_eq!(node.role, kinds[row % kinds.len()]);
        let y0 = row as f32 * 40.0;
        let y1 = y0 + 40.0;
        assert!(node.bounds.y0 >= y0 && node.bounds.y1 <= y1);
        assert!(!node.bounds.is_empty());
        assert!(previous.iter().any(|label| label.role == Role::Label
            && label.value == node.label
            && label.bounds.y0 >= y0
            && label.bounds.y1 <= y1
            && label.bounds.x1 <= node.bounds.x0));
    }
    let live = controls[2].id;
    for (frame, value) in [(0, 50.0), (1, 75.0), (2, 25.0), (0, 50.0)] {
        scene.step(&driver, &mut app, frame);
        app.frame();
        let current = app.semantics_nodes();
        assert_eq!(current.len(), previous.len());
        let changed: Vec<_> = previous
            .iter()
            .zip(&current)
            .filter_map(|(before, after)| {
                assert_eq!(before.id, after.id);
                (before.range != after.range
                    || before.checked != after.checked
                    || before.selected != after.selected
                    || before.value != after.value)
                    .then_some(after)
            })
            .collect();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].id, live);
        assert_eq!(
            changed[0].range.expect("the slider reports a value").value,
            value
        );
        previous = current;
    }
}

#[test]
fn settings_hover_advances_every_ten_frames_and_wraps() {
    let (scene, driver, mut app) = mount("s13");
    let hover = Theme::dark().color(ColorToken::SURFACE_HOVER);
    for (frame, row) in [
        (0, 0),
        (1, 0),
        (9, 0),
        (10, 1),
        (11, 1),
        (490, 49),
        (499, 49),
        (500, 0),
    ] {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let highlights: Vec<Rect> = output
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::FillRect {
                    rect,
                    brush: smudge_core::brush::Brush::Solid(color),
                    ..
                }) if *color == hover => Some(*rect),
                _ => None,
            })
            .collect();
        assert_eq!(
            highlights.len(),
            1,
            "one row is highlighted at frame {frame}"
        );
        assert_eq!(highlights[0].y0, row as f32 * 40.0);
        assert_eq!(highlights[0].height(), 40.0);
    }
}

fn synthetic_time(epoch: Instant, microseconds: &Cell<u64>) -> Instant {
    epoch + Duration::from_micros(microseconds.get())
}

fn synthetic_latency(driver: &Shared, end: Instant) -> u128 {
    let start = driver
        .borrow_mut()
        .take_injection()
        .expect("the scripted event starts a sample");
    end.duration_since(start).as_micros()
}

#[test]
fn wheel_latency_includes_handling_but_not_repeat_rewind() {
    for reset_cost in [0, 40] {
        let (_, driver, mut app) = mount("s5");
        let epoch = Instant::now();
        let time = Cell::new(0);
        let mut dispatched = 0;
        step_scroll_with(
            &driver,
            &mut app,
            0,
            || synthetic_time(epoch, &time),
            |app, event| {
                let cost = match (&event, dispatched) {
                    (InputEvent::PointerMoved { .. }, 0) => reset_cost,
                    (InputEvent::Wheel { delta }, 1) if delta.y < 0.0 => reset_cost,
                    (InputEvent::Wheel { delta }, 2) if delta.y == WHEEL_STEP => 13,
                    unexpected => panic!("unexpected event: {unexpected:?}"),
                };
                dispatched += 1;
                app.handle_event(event);
                time.set(time.get() + cost);
            },
        );
        assert_eq!(dispatched, 3);
        app.frame();
        time.set(time.get() + 7);
        assert_eq!(synthetic_latency(&driver, synthetic_time(epoch, &time)), 20);
        step_fixed_list(&driver, &mut app, 1);
        assert!(driver.borrow_mut().take_injection().is_none());
    }
}

#[test]
fn click_latency_includes_all_three_events_but_not_clearing_the_field() {
    for reset_cost in [0, 40] {
        let (_, driver, mut app) = mount("s9");
        let epoch = Instant::now();
        let time = Rc::new(Cell::new(0));
        let setter = driver.borrow_mut().texts.pop().expect("mounted field");
        setter(String::from("previous repeat"));
        app.frame();
        let reset_time = time.clone();
        driver.borrow_mut().register_text(Box::new(move |value| {
            assert!(value.is_empty());
            setter(value);
            reset_time.set(reset_time.get() + reset_cost);
        }));
        let mut dispatched = 0;
        step_input_with(
            &driver,
            &mut app,
            0,
            || synthetic_time(epoch, &time),
            |app, event| {
                let cost = match (&event, dispatched) {
                    (InputEvent::PointerMoved { position, .. }, 0) if *position == FIELD_POINT => {
                        13
                    }
                    (
                        InputEvent::PointerDown {
                            position,
                            button: PointerButton::Primary,
                            ..
                        },
                        1,
                    ) if *position == FIELD_POINT => 17,
                    (
                        InputEvent::PointerUp {
                            position,
                            button: PointerButton::Primary,
                            ..
                        },
                        2,
                    ) if *position == FIELD_POINT => 19,
                    unexpected => panic!("unexpected event: {unexpected:?}"),
                };
                dispatched += 1;
                app.handle_event(event);
                time.set(time.get() + cost);
            },
        );
        assert_eq!(dispatched, 3);
        app.frame();
        assert!(app.semantics_nodes().iter().any(|node| {
            node.role == Role::TextInput && node.focused && node.value.as_deref() == Some("")
        }));
        time.set(time.get() + 7);
        assert_eq!(synthetic_latency(&driver, synthetic_time(epoch, &time)), 56);
    }
}

#[test]
fn key_latency_includes_synchronous_press_handling() {
    let (scene, driver, mut app) = mount("s9");
    scene.step(&driver, &mut app, 0);
    app.frame();
    assert!(driver.borrow_mut().take_injection().is_some());
    let epoch = Instant::now();
    let time = Cell::new(40);
    let mut dispatched = 0;
    step_input_with(
        &driver,
        &mut app,
        1,
        || synthetic_time(epoch, &time),
        |app, event| {
            let InputEvent::Key(key) = &event else {
                panic!("unexpected event: {event:?}");
            };
            assert!(key.pressed);
            assert_eq!(key.text.as_deref(), Some("b"));
            dispatched += 1;
            app.handle_event(event);
            time.set(time.get() + 13);
        },
    );
    assert_eq!(dispatched, 1);
    app.frame();
    assert!(app.semantics_nodes().iter().any(|node| {
        node.role == Role::TextInput && node.focused && node.value.as_deref() == Some("b")
    }));
    time.set(time.get() + 7);
    assert_eq!(synthetic_latency(&driver, synthetic_time(epoch, &time)), 20);
    assert!(driver.borrow_mut().take_injection().is_none());
}

#[test]
fn streaming_code_pushes_twenty_bytes_per_frame_and_resets_each_repeat() {
    let (scene, driver, mut app) = mount("s14");
    assert_eq!(scene.viewport.width, 1280.0);
    assert_eq!(scene.viewport.height, 800.0);
    let line = "let value = 123456;\n";
    assert!(line.is_ascii());
    assert_eq!(line.len(), 20);
    let source = driver
        .borrow()
        .code
        .as_ref()
        .expect("the streaming scene mounted")
        .source
        .clone();
    for _ in 0..2 {
        for frame in 0..2_000 {
            let before = std::time::Instant::now();
            scene.step(&driver, &mut app, frame);
            if frame < 1_999 {
                let injected = driver
                    .borrow_mut()
                    .take_injection()
                    .expect("every code-line push reports its latency start");
                assert!(injected >= before && injected <= std::time::Instant::now());
                assert!(driver.borrow_mut().take_injection().is_none());
            }
            if [0, 30, 129, 999, 1_999].contains(&frame) {
                assert_eq!(
                    source.text(),
                    format!("```rust\n{}", line.repeat(frame as usize + 1))
                );
                app.frame();
                let mut last_line = None;
                app.visit_nodes(|_, kind, rect| {
                    if kind.rsplit("::").next() == Some("RichText") {
                        last_line = Some(rect);
                    }
                });
                let last_line = last_line.expect("the streamed code is rendered");
                assert!(last_line.y1 > 0.0 && last_line.y1 <= 800.0);
                if frame >= 129 {
                    assert!(last_line.y1 >= 736.0, "the view follows its end");
                }
            }
        }
        let complete = format!("```rust\n{}", line.repeat(2_000));
        for frame in [2_000, 2_001, 3_000] {
            scene.step(&driver, &mut app, frame);
            assert!(driver.borrow_mut().take_injection().is_none());
            assert_eq!(source.text(), complete);
        }
        app.handle_event(super::InputEvent::pointer_moved(super::Point {
            x: 640.0,
            y: 400.0,
        }));
        app.handle_event(super::InputEvent::Wheel {
            delta: super::Point { x: 0.0, y: -400.0 },
        });
        app.frame();
    }
}

#[test]
fn the_transcript_paints_bundled_color_glyphs_in_initial_and_streamed_replies() {
    fn has_emoji(app: &mut App) -> bool {
        app.frame().list.items().iter().any(|item| {
            matches!(
                item,
                DisplayItem::Op(PaintOp::Glyphs { run, .. })
                    if run.font.data.as_ref().as_ref() == super::AGENT_COLOR_FONT
                        && run.glyphs.iter().any(|glyph| glyph.id == 1)
            )
        })
    }

    let (scene, driver, mut app) = mount("s15");
    app.mark_pieces();
    assert!(
        (0..5).any(|_| has_emoji(&mut app)),
        "initial replies paint emoji"
    );
    driver
        .borrow()
        .agent
        .as_ref()
        .expect("the transcript mounted")
        .entries
        .set(std::rc::Rc::from([]));
    for _ in 0..5 {
        assert!(
            !has_emoji(&mut app),
            "clearing the initial replies removes their emoji"
        );
    }
    scene.step(&driver, &mut app, super::AGENT_ENTRY_FRAMES);
    assert!(
        (0..5).any(|_| has_emoji(&mut app)),
        "new replies paint emoji"
    );
}

#[test]
fn the_agent_transcript_keeps_few_rows_mounted_while_its_newest_reply_grows() {
    let (scene, driver, mut app) = mount("s15");
    let reply = |id: u64| {
        let driver = driver.borrow();
        let agent = driver.agent.as_ref().expect("the agent scene mounted");
        agent.entries.read(|entries| {
            entries.iter().find_map(|(key, entry)| match entry {
                super::AgentEntry::Reply(source) if *key == id => Some(source.text().len()),
                _ => None,
            })
        })
    };
    let text = |id: u64| {
        let driver = driver.borrow();
        let agent = driver.agent.as_ref().expect("the agent scene mounted");
        agent.entries.read(|entries| {
            entries.iter().find_map(|(key, entry)| match entry {
                super::AgentEntry::Reply(source) if *key == id => Some(source.text()),
                _ => None,
            })
        })
    };
    let last_initial = reply(4_997).expect("entry 4,997 is a reply");
    let mut first_step = None;
    let mut peak = 0;
    for frame in 0..300 {
        scene.step(&driver, &mut app, frame);
        if frame == 0 {
            first_step = text(4_997);
        }
        app.frame();
        let mounted = app
            .semantics_nodes()
            .iter()
            .filter(|node| node.role == Role::ListItem)
            .count();
        peak = peak.max(mounted);
    }
    assert!(peak > 0 && peak < 50, "{peak} rows were mounted at once");
    assert_eq!(reply(4_997), Some(last_initial + 120 * 20));
    assert_eq!(reply(5_000), Some(120 * 20));
    assert_eq!(reply(5_001), Some(60 * 20));
    assert_eq!(reply(5_002), None);
    scene.step(&driver, &mut app, 0);
    app.frame();
    let entries = {
        let driver = driver.borrow();
        let agent = driver.agent.as_ref().expect("the agent scene mounted");
        agent.entries.read(|entries| entries.len())
    };
    assert_eq!(entries, 5_000);
    assert_eq!(text(4_997), first_step);
}

fn scattered_fills(app: &mut App) -> Vec<(Rect, Color)> {
    app.frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => Some((*rect, *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn scattered_boxes_stay_in_place_and_fifty_change_color_each_step() {
    let initial = {
        let (scene, _driver, mut app) = mount("s16");
        assert_eq!(scene.viewport.width, 1920.0);
        assert_eq!(scene.viewport.height, 1080.0);
        scattered_fills(&mut app)
    };
    assert_eq!(initial.len(), 500);
    let mut quadrants = [0; 4];
    for (index, &(rect, _)) in initial.iter().enumerate() {
        assert_eq!(rect.width(), 20.0);
        assert_eq!(rect.height(), 20.0);
        assert!(rect.x0 >= 0.0 && rect.y0 >= 0.0);
        assert!(rect.x1 <= 1920.0 && rect.y1 <= 1080.0);
        assert!(
            initial[..index]
                .iter()
                .all(|&(other, _)| rect.intersect(other).is_empty())
        );
        let quadrant = usize::from(rect.x0 >= 960.0) + 2 * usize::from(rect.y0 >= 540.0);
        quadrants[quadrant] += 1;
    }
    assert!(quadrants.into_iter().all(|count| count >= 50));

    let (scene, driver, mut app) = mount("s16");
    let mut previous = scattered_fills(&mut app);
    assert_eq!(previous, initial);
    let mut changed_once = [false; 500];
    for frame in (0..23).chain(0..13) {
        scene.step(&driver, &mut app, frame);
        let current = scattered_fills(&mut app);
        assert_eq!(current.len(), 500);
        let mut changed = 0;
        for (index, (&(prev_rect, prev_color), &(rect, color))) in
            previous.iter().zip(&current).enumerate()
        {
            assert_eq!(rect, prev_rect);
            if color != prev_color {
                changed += 1;
                changed_once[index] = true;
            }
        }
        assert_eq!(changed, 50, "frame {frame}");
        assert!(!app.stats().layout_ran);
        previous = current;
    }
    assert!(changed_once.into_iter().all(|changed| changed));
}

#[test]
fn a_large_static_tree_repaints_its_label_and_splices_at_the_front_every_tenth_measurement() {
    let (scene, driver, mut app) = mount_with_warmup("s17", 3);
    assert_eq!(scene.viewport.width, 1280.0);
    assert_eq!(scene.viewport.height, 800.0);
    let mut mounted = 0;
    let mut labels = 0;
    app.visit_nodes(|depth, kind, rect| {
        assert!(depth <= 1);
        assert!(!rect.is_empty());
        mounted += 1;
        labels += usize::from(kind.rsplit("::").next() == Some("Label"));
    });
    assert_eq!(mounted, 100_000);
    assert_eq!(labels, 1);

    let initial = app.frame().list.items().to_vec();
    let [
        front @ DisplayItem::Op(PaintOp::FillRect { .. }),
        DisplayItem::Op(PaintOp::Glyphs {
            origin,
            brush: smudge_core::brush::Brush::Solid(color),
            run: initial_ink,
        }),
        tail @ ..,
    ] = initial.as_slice()
    else {
        panic!("the first two operations are the front fill and label glyphs");
    };
    assert!(!initial_ink.glyphs.is_empty());
    assert_eq!(tail.len(), 99_997);
    for (index, item) in tail.iter().enumerate() {
        let DisplayItem::Op(PaintOp::FillRect { rect, .. }) = item else {
            panic!("tail item {index} paints a box");
        };
        let x = (index % 400) as f32 * 3.0;
        let y = 50.0 + (index / 400) as f32 * 3.0;
        assert_eq!(*rect, Rect::new(x, y, x + 3.0, y + 3.0));
    }

    let mut ink = *color;
    let mut shadow = false;
    for frame in (0..13).chain(0..23) {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let items = output.list.items();
        let toggled = matches!(frame, 2 | 12 | 22);
        shadow ^= toggled;
        assert_eq!(items.len(), 99_999 + usize::from(shadow), "step {frame}");
        let items = if shadow {
            assert!(matches!(items[0], DisplayItem::Op(PaintOp::Shadow { .. })));
            &items[1..]
        } else {
            items
        };
        assert_eq!(&items[0], front);
        let DisplayItem::Op(PaintOp::Glyphs {
            origin: place,
            brush: smudge_core::brush::Brush::Solid(color),
            run,
        }) = &items[1]
        else {
            panic!("the label follows the front fill");
        };
        assert_ne!(*color, ink, "step {frame}");
        assert_eq!(place, origin);
        assert!(Arc::ptr_eq(run, initial_ink));
        ink = *color;
        assert!(&items[2..] == tail, "the emitted tail stays intact");
        assert!(!app.stats().layout_ran, "step {frame}");
        assert_eq!(app.stats().nodes_painted, 1 + u32::from(toggled));
    }
}

/// Leaves out the photo grids, which decode 200 files for each frame.
#[cfg(not(target_family = "wasm"))]
#[test]
fn banded_raster_matches_serial_pixels_in_every_scene() {
    const WARMUP: u32 = 30;
    let scenes = Scene::all().iter();
    for scene in scenes.filter(|scene| !scene.key.starts_with("s34")) {
        for scale in [1.0, 2.0] {
            let (build, driver) = scene.mount(WARMUP);
            let mut app = App::new(
                AppConfig {
                    viewport: scene.viewport,
                    scale,
                    clear_color: crate::CLEAR_COLOR.into(),
                    repaint: RepaintMode::Damage,
                },
                build,
            );
            app.set_color_scheme(Some(ColorScheme::Dark));
            let (width, height) = app.surface_size();
            let mut serial = smudge_cpu::CpuRenderer::new(width, height);
            let mut banded = smudge_cpu::CpuRenderer::new(width, height);
            for _ in 0..crate::MOUNT_FRAME_CAP {
                let frame = app.frame();
                serial.render_with_workers(&frame, 1);
                banded.render_with_workers(&frame, 4);
                if app.stats().nodes_painted == 0 {
                    break;
                }
            }
            for index in 0..=u64::from(WARMUP) + 10 {
                scene.step(&driver, &mut app, index);
                let frame = app.frame();
                serial.render_with_workers(&frame, 1);
                let workers = banded.render_with_workers(&frame, 4);
                if index == u64::from(WARMUP) || index == u64::from(WARMUP) + 10 {
                    let first_difference = serial
                        .pixels()
                        .iter()
                        .zip(banded.pixels())
                        .position(|(expected, actual)| expected != actual);
                    assert_eq!(
                        first_difference, None,
                        "{} at {scale}x, frame {index}, with {workers} workers",
                        scene.key
                    );
                    if scene.key == "s1" {
                        assert_eq!(workers, 4, "large damage must exercise all four bands");
                    }
                }
            }
        }
    }
}

#[test]
fn a_sample_repaints_the_live_chart_with_one_path() {
    let (scene, driver, mut app) = mount("s18");
    for frame in 0..3 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let paths = output
            .list
            .items()
            .iter()
            .filter(|item| matches!(item, DisplayItem::Op(PaintOp::Path(_))));
        assert_eq!(paths.count(), 1);
        assert_eq!(output.damage.len(), 1);
        assert_eq!(app.stats().nodes_painted, 1);
    }
}

#[test]
fn the_long_scroll_view_lists_the_rows_in_view_at_rest_and_while_it_scrolls() {
    let (scene, driver, mut app) = mount("s22");
    let mut drawn = Vec::new();
    for frame in 0..4 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let texts = output.list.items().iter().filter_map(|item| match item {
            DisplayItem::Op(op @ PaintOp::Glyphs { .. }) => Some(op.bounds().y0 as i64),
            _ => None,
        });
        drawn.push(texts.collect::<Vec<_>>());
        let scrolls = output.damage.iter().any(|rect| rect.height > 700);
        assert_eq!(scrolls, frame % 2 == 0);
    }
    assert!(drawn.iter().all(|rows| (30..40).contains(&rows.len())));
    assert_eq!(drawn[0], drawn[1]);
    assert_ne!(drawn[1], drawn[2]);
}

#[test]
fn the_text_scroll_scene_moves_all_lines_but_the_new_one() {
    let (scene, driver, mut app) = mount("s21");
    for frame in 0..4 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        assert!(output.damage.iter().any(|rect| rect.height > 700));
        if frame == 0 {
            continue;
        }
        let moves = output.list.moves().expect("the text moves by whole pixels");
        assert!(
            moves
                .copies
                .iter()
                .all(|copy| (copy.dx, copy.dy) == (0, -24))
        );
        let text = moves.raster.iter().filter(|rect| rect.x < 1000);
        assert_eq!(text.map(|rect| rect.height).max(), Some(24));
    }
}

/// Steps `key` through `frames` frames and returns the damage of each after
/// the first `settle`, in pixels.
fn damage(key: &str, settle: u64, frames: u64) -> Vec<PixelRect> {
    let (scene, driver, mut app) = mount(key);
    (0..frames)
        .filter_map(|frame| {
            scene.step(&driver, &mut app, frame);
            let output = app.frame();
            assert!(!output.full);
            let union = output.damage.iter().copied().reduce(PixelRect::union);
            (frame >= settle).then(|| union.expect("the step changes pixels"))
        })
        .collect()
}

#[test]
fn a_blink_changes_only_the_caret() {
    for rect in damage("s30", 1, 8) {
        assert!(rect.x >= 20 && rect.x + rect.width <= 40, "{rect:?}");
        assert!(rect.y >= 24 && rect.y + rect.height <= 60, "{rect:?}");
    }
}

#[test]
fn typing_into_the_area_changes_one_line() {
    let (scene, driver, mut app) = mount("s31");
    let mut before: Vec<Arc<GlyphRun>> = Vec::new();
    for frame in 0..130 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let runs: Vec<Arc<GlyphRun>> = output
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs { run, .. }) => Some(run.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(runs.len(), 10);
        if frame > 0 {
            let changed: Vec<_> = (0..10).filter(|&at| runs[at] != before[at]).collect();
            assert_eq!(changed, [5], "frame {frame}");
            for rect in output.damage {
                assert!(rect.x >= 20 && rect.y >= 20, "{rect:?}");
                assert!(rect.x + rect.width <= 1224, "{rect:?}");
                assert!(rect.y + rect.height <= 324, "{rect:?}");
            }
        }
        before = runs;
    }
}

#[test]
fn the_spinner_changes_only_its_corner() {
    for rect in damage("s32", 0, 8) {
        assert!(
            rect.x + rect.width <= 40 && rect.y + rect.height <= 40,
            "{rect:?}"
        );
    }
}

#[test]
fn the_long_text_moves_by_one_line_per_frame() {
    let (scene, driver, mut app) = mount("s33");
    let mut tops = Vec::new();
    for frame in 0..4 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let union = output.damage.iter().copied().reduce(PixelRect::union);
        assert!(union.is_some_and(|rect| rect.height > 700));
        tops.extend(output.list.items().iter().find_map(|item| match item {
            DisplayItem::PushOffset(delta) => Some(delta.y),
            _ => None,
        }));
    }
    assert_eq!(tops, [-24.0, -48.0, -72.0, -96.0]);
}

#[cfg(feature = "images")]
#[test]
fn a_grid_of_display_images_holds_less_than_half_of_the_previews() {
    let retained = |key| {
        let (scene, driver, mut app) = mount(key);
        scene.step(&driver, &mut app, 0);
        app.frame();
        super::photos::retained(&driver)
    };
    let (display, preview) = (retained("s34"), retained("s34-preview"));
    assert!(display * 2 <= preview, "{display} of {preview} bytes");
}
