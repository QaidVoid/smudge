//! Checks the work the label and settings scenes produce before rasterization.

use smudge_core::app::{AppConfig, RepaintMode};
use smudge_core::geometry::Rect;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::theme::{ColorToken, Theme};

use super::{App, LABELS, Scene, Shared};

fn mount(key: &str) -> (&'static Scene, Shared, App) {
    let scene = Scene::by_key(key).expect("the scene is available from the command line");
    let (build, driver) = scene.mount();
    let mut app = App::new(
        AppConfig {
            viewport: scene.viewport,
            scale: 1.0,
            clear_color: crate::CLEAR_COLOR,
            repaint: RepaintMode::Damage,
        },
        build,
    );
    app.set_theme(Theme::dark());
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
    let mut colors = Vec::new();
    for frame in 0..2 {
        scene.step(&driver, &mut app, frame);
        let output = app.frame();
        let painted: Vec<_> = output
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs(run)) => Some(run.color),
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
                DisplayItem::Op(PaintOp::FillRect { rect, color, .. }) if *color == hover => {
                    Some(*rect)
                }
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
