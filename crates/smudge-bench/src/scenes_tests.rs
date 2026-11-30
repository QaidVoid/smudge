//! Checks the work each label scene produces before rasterization.

use smudge_core::app::{AppConfig, RepaintMode};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::semantics::{Role, SemanticsNode};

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
