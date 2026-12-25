//! The shapes and the signs that widgets draw, replaced by stylesheets.

use std::rc::Rc;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Point, Rect};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{SemanticsNode, SortDirection};
use smudge_core::style::WritingDirection::{self, RightToLeft};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_core::window::{Capability, WindowState};
use smudge_test::{FrameReport, Harness};
use smudge_text::{TextSystem, label};
use smudge_widgets::dock::{DockLayout, DockNode, DockPanel, dock};
use smudge_widgets::{
    Column, WindowButton, checkbox, collapsible, dropdown, menu_bar, menu_item, number_field,
    submenu, table, title_bar, window_button,
};

/// A square in the upper left quarter of its box.
const CORNER: &str = "path('M0 0h6v6h-6z')";

type Build = fn() -> AnyElement;

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

/// A window that shows `build`'s element ten pixels from its corner, with
/// `css` in the stylesheet of the app.
fn scene(css: &str, build: impl Fn() -> AnyElement + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 200.0, 1.0, move || {
        panel()
            .padding(px(10.0))
            .align_items(Align::Start)
            .child(build())
    });
    window.app().set_reduced_motion(true);
    window
        .app()
        .set_capabilities([Capability::Minimize, Capability::Maximize]);
    let css = RwSignal::new(css.to_owned());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.settle();
    Scene { window, css }
}

impl Scene {
    /// Adds `rules` to the stylesheet and returns what the next frame did.
    fn add(&mut self, rules: &str) -> FrameReport {
        self.css.update(|css| css.push_str(rules));
        let report = self.window.frame();
        self.window.assert_matches_full_repaint();
        report
    }

    fn turn(&mut self, direction: WritingDirection) {
        self.window.app().set_writing_direction(direction);
        self.window.settle();
    }

    fn marked(&self, x: u32, y: u32) -> bool {
        let [r, g, b, _] = self.window.pixel(x, y).expect("inside the window");
        r.min(b).saturating_sub(g) > 128
    }

    /// The columns and rows with magenta ink, or `None` without any.
    fn ink(&self) -> Option<Rect> {
        let mut ink: Option<Rect> = None;
        for (x, y) in (0..200).flat_map(|y| (0..320).map(move |x| (x, y))) {
            if self.marked(x, y) {
                let (x, y) = (x as f32, y as f32);
                let pixel = Rect::new(x, y, x + 1.0, y + 1.0);
                ink = Some(ink.map_or(pixel, |ink| ink.union(pixel)));
            }
        }
        ink
    }

    fn size(&self) -> (f32, f32) {
        let ink = self.ink().expect("something shows");
        (ink.width(), ink.height())
    }

    /// How many pixels of ink the left and the right half of it hold.
    fn halves(&self) -> (usize, usize) {
        let ink = self.ink().expect("something shows");
        let middle = (ink.x0 + ink.x1) / 2.0;
        let mut halves = (0, 0);
        for (x, y) in (0..200).flat_map(|y| (0..320).map(move |x| (x, y))) {
            if self.marked(x, y) {
                if (x as f32) + 0.5 < middle {
                    halves.0 += 1;
                } else if (x as f32) + 0.5 > middle {
                    halves.1 += 1;
                }
            }
        }
        halves
    }

    fn semantics(&mut self) -> Vec<(Option<String>, Option<String>)> {
        let said = |node: SemanticsNode| (node.label, node.value);
        let nodes = self.window.app().semantics_nodes();
        nodes.into_iter().map(said).collect()
    }
}

fn section(open: bool) -> AnyElement {
    let open = RwSignal::new(open);
    collapsible(open, label("More"), || label("Inside")).into_any()
}

fn sorted(direction: SortDirection) -> AnyElement {
    let columns = vec![Column::new("Name", 80.0, 40.0, Align::Start, true)];
    let view = table(columns, || Rc::from([0]), |row| *row, |_, _| label("cell"));
    view.sort().set(Some((0, direction)));
    view.width(px(200.0)).height(px(80.0)).into_any()
}

#[test]
fn a_stylesheet_replaces_the_shape_of_every_mark() {
    let marks: [(&str, Build); 5] = [
        ("checkbox mark", || {
            checkbox("", RwSignal::new(true)).into_any()
        }),
        ("dropdown > mark", || {
            dropdown(|| vec!["One".to_owned()], RwSignal::new(0)).into_any()
        }),
        ("number-stepper.up mark", || {
            number_field("Copies", RwSignal::new(1.0), 0.0..=9.0, 1.0).into_any()
        }),
        ("window-button.minimize mark", || {
            window_button(WindowButton::Minimize).into_any()
        }),
        ("window-button.close mark", || {
            window_button(WindowButton::Close).into_any()
        }),
    ];
    for (name, build) in marks {
        let ink = format!(
            "{name} {{ width: 12px; height: 12px; color: #ff00ff !important; opacity: 1; stroke-width: 2px; }}"
        );
        let mut scene = scene(&ink, build);
        assert!(scene.ink().is_some(), "{name} draws its own shape");
        let report = scene.add(&format!(
            "{name} {{ mark-path: path('M2 2V10'); stroke-linecap: butt; }}"
        ));
        assert!(!report.layout_ran, "{name}");
        assert_eq!(scene.size(), (2.0, 8.0), "{name} is a stroked line");
        scene.add(&format!("{name} {{ width: 24px; height: 12px; }}"));
        let ink = scene.ink().unwrap();
        assert_eq!(ink.height(), 8.0, "{name} stretches with its box");
        scene.add(&format!("{name} {{ mark-path: {CORNER} fill; }}"));
        assert_eq!(scene.size(), (12.0, 6.0), "{name} fills on demand");
        scene.add(&format!("{name} {{ mark-path: path(''); }}"));
        assert_eq!(scene.ink(), None, "{name} draws nothing");
    }
}

#[test]
fn a_stylesheet_tells_the_two_symbols_of_a_maximize_button_apart() {
    let css = format!(
        ".maximize mark {{ color: #ff00ff !important; mark-path: {CORNER} fill; }}
         title-bar.maximized .maximize mark {{ mark-path: path('M0 0H12V3H0Z') fill; }}"
    );
    let mut scene = scene(&css, || title_bar().into_any());
    assert_eq!(scene.size(), (6.0, 6.0));
    let state = WindowState::default().with_maximized(true);
    scene.window.app().set_window_state(state);
    scene.window.settle();
    assert_eq!(scene.size(), (12.0, 3.0));
}

#[test]
fn a_stylesheet_replaces_the_triangle_of_a_section_by_its_state() {
    let css = format!(
        "disclosure {{ color: #ff00ff; mark-path: {CORNER}; }}
         collapsible-header:expanded > disclosure {{ mark-path: path('M0 0H12V3H0Z'); }}"
    );
    assert_eq!(scene(&css, || section(false)).size(), (6.0, 6.0));
    assert_eq!(scene(&css, || section(true)).size(), (12.0, 3.0));

    let mut line = scene(&css, || section(false));
    line.add("disclosure { mark-path: path('M6 0V12') stroke; stroke-linecap: butt; stroke-width: 4px; }");
    assert_eq!(
        line.size(),
        (4.0, 12.0),
        "a line in place of a filled shape"
    );
}

#[test]
fn a_stylesheet_replaces_the_marks_of_a_sorted_column_by_direction() {
    let css = format!(
        "table-sort-arrow {{ color: #ff00ff; width: 12px; height: 12px; }}
         table-sort-arrow.ascending {{ mark-path: {CORNER}; }}
         table-sort-arrow.descending {{ mark-path: path('M0 0H12V3H0Z'); }}"
    );
    let up = scene(&css, || sorted(SortDirection::Ascending));
    assert_eq!(up.size(), (6.0, 6.0));
    let down = scene(&css, || sorted(SortDirection::Descending));
    assert_eq!(down.size(), (12.0, 3.0));
}

#[test]
fn the_triangle_of_a_closed_section_points_to_the_key_that_opens_it() {
    let mut closed = scene("disclosure { color: #ff00ff; }", || section(false));
    let (left, right) = closed.halves();
    assert!(left > right, "its base is on the left: {left} {right}");
    closed.turn(RightToLeft);
    assert_eq!(closed.halves(), (right, left), "it is mirrored");
    closed.turn(WritingDirection::LeftToRight);
    assert_eq!(closed.halves(), (left, right));

    let flag = "disclosure { color: #ff00ff; mark-path: path('M0 0H12V3H3V12H0Z'); }";
    let mut closed = scene(flag, || section(false));
    let (left, right) = closed.halves();
    assert!(left > right);
    closed.turn(RightToLeft);
    assert_eq!(
        closed.halves(),
        (right, left),
        "a new shape is mirrored too"
    );

    let mut open = scene("disclosure { color: #ff00ff; }", || section(true));
    let before = open.halves();
    open.turn(RightToLeft);
    assert_eq!(open.halves(), before, "an open one points down");
}

fn menu() -> AnyElement {
    menu_bar()
        .menu("Edit", || {
            vec![submenu("More", || vec![menu_item("Deep", || {})])]
        })
        .into_any()
}

/// Opens the menu of [`menu`], whose submenu sign is magenta.
fn opened(css: &str) -> Scene {
    let mut scene = scene(
        &format!("menu-arrow {{ color: #ff00ff; font-size: 40px; }} {css}"),
        menu,
    );
    scene.window.click(Point { x: 20.0, y: 20.0 });
    scene.window.settle();
    scene
}

#[test]
fn the_sign_of_a_submenu_points_to_the_key_that_opens_it() {
    let mut scene = opened("");
    let point = |scene: &Scene| {
        let ink = scene.ink().expect("the sign shows");
        let row = ((ink.y0 + ink.y1) / 2.0) as u32;
        let first = (ink.x0 as u32..ink.x1 as u32)
            .find(|&x| scene.marked(x, row))
            .expect("the sign crosses its middle");
        first as f32 - ink.x0 > ink.width() / 4.0
    };
    assert!(point(&scene), "the tip is on the right");
    scene.turn(RightToLeft);
    assert!(!point(&scene), "the tip is on the left");
}

#[test]
fn a_stylesheet_replaces_the_sign_of_a_submenu() {
    let mut scene = opened("");
    let (own, said) = (scene.size(), scene.semantics());
    assert!(
        said.iter()
            .any(|(_, value)| value.as_deref() == Some("\u{203a}"))
    );
    let report = scene.add("menu-arrow { content: '\u{203a}\u{203a}\u{203a}'; }");
    assert!(report.layout_ran);
    assert!(scene.size().0 > own.0 * 2.0);
    assert_eq!(scene.semantics(), said, "it reads as before");
    let report = scene.add("menu-arrow { content: ''; }");
    assert!(report.layout_ran);
    assert_eq!(scene.ink(), None);
    assert_eq!(scene.semantics(), said);
    scene.add("menu-arrow { content: initial; }");
    assert_eq!(scene.size(), own);
}

/// A dock with the panel `One` floating.
fn docked() -> AnyElement {
    let mut layout = DockLayout::new(DockNode::Group {
        panels: vec!["One".into(), "Two".into()],
        active: "Two".into(),
    })
    .expect("a layout");
    layout
        .float("One", Rect::new(40.0, 40.0, 240.0, 160.0))
        .expect("the panel floats");
    dock(RwSignal::new(layout), |key: &str| {
        DockPanel::new(key.to_owned(), || label("Content"))
    })
    .width(px(300.0))
    .height(px(180.0))
    .into_any()
}

#[test]
fn a_stylesheet_replaces_the_cross_and_the_grip_of_a_dock() {
    for (name, own) in [
        ("dock-floating dock-close > label", "\u{d7}"),
        ("dock-grip > label", "\u{22ee}"),
    ] {
        let mut scene = scene(&format!("{name} {{ color: #ff00ff; }}"), docked);
        let (size, said) = (scene.size(), scene.semantics());
        assert!(said.iter().any(|(_, value)| value.as_deref() == Some(own)));
        let label = Some("Close One".to_owned());
        assert!(said.iter().any(|(name, _)| *name == label));
        assert!(
            scene
                .add(&format!("{name} {{ content: 'WW'; }}"))
                .layout_ran
        );
        assert!(scene.size().0 > size.0 * 2.0, "{name}");
        assert_eq!(scene.semantics(), said, "{name} reads as before");
        scene.add(&format!("{name} {{ content: ''; }}"));
        assert_eq!(scene.ink(), None, "{name}");
        assert_eq!(scene.semantics(), said, "{name}");
    }
}

#[test]
fn content_leaves_the_text_of_the_app_alone() {
    let mut scene = scene("label { color: #ff00ff; }", || label("Mail").into_any());
    let before = scene.window.png();
    scene.add("label { content: 'x'; }");
    assert_eq!(scene.window.png(), before);
}

#[test]
fn a_desktop_theme_brings_its_own_signs_while_the_app_runs() {
    let ink = "checkbox mark { color: #ff00ff !important; }";
    let mut scene = scene(ink, || checkbox("", RwSignal::new(true)).into_any());
    let own = scene.window.png();
    let sizes = [
        ("M0 0h6v6h-6z", (6.0, 6.0)),
        ("M0 0h12v3h-12z", (12.0, 3.0)),
    ];
    for (data, size) in sizes {
        let theme = format!("mark {{ mark-path: path('{data}') fill; }}");
        let theme = Stylesheet::parse("theme.css", &theme);
        scene.window.app().set_desktop_stylesheets(vec![theme]);
        assert!(!scene.window.frame().layout_ran);
        scene.window.assert_matches_full_repaint();
        assert_eq!(scene.size(), size);
    }
    scene.window.app().set_desktop_stylesheets(Vec::new());
    scene.window.frame();
    assert_eq!(scene.window.png(), own);
}

#[test]
fn a_huge_shape_still_draws_a_frame() {
    let mut far = String::from("M0 0");
    while far.len() < 4070 {
        far.push_str("L999999 -999999-999999 999999");
    }
    let arcs = format!("M0 0{}", "a4e5 1 45 1112 3".repeat(255));
    for data in [far, arcs] {
        let mut scene = scene("", || checkbox("", RwSignal::new(true)).into_any());
        scene.add(&format!("mark {{ mark-path: path('{data}'); }}"));
        scene.add("mark { width: 12000px; height: 12000px; }");
        scene.add("mark { stroke-width: 900000px; stroke-linejoin: miter; }");
    }
}
