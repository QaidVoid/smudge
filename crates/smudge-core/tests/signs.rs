//! How the cascade hands `mark-path` and `content` to the widgets.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::paint::PaintOp;
use smudge_core::path::{Path, PathPaint};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{MarkPath, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;

#[derive(Default)]
struct Seen {
    paths: Vec<Option<Rc<MarkPath>>>,
    contents: Vec<Option<String>>,
}

/// A dot in the middle of its box that a stylesheet replaces.
struct Dot(Rc<RefCell<Seen>>);

impl Widget for Dot {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let paint = &cx.style.paint;
        self.0.borrow_mut().paths.push(paint.mark_path().cloned());
        let middle = Point {
            x: (cx.content.x0 + cx.content.x1) / 2.0,
            y: (cx.content.y0 + cx.content.y1) / 2.0,
        };
        let own = PathPaint::filled(Path::circle(middle, 2.0), Color::BLACK);
        let shown = paint.styled_mark(cx.content, own);
        out.push(PaintOp::Path(Arc::new(shown)));
    }

    fn content_changed(&mut self, content: Option<&Rc<str>>) -> Dirty {
        let content = content.map(ToString::to_string);
        self.0.borrow_mut().contents.push(content);
        Dirty::Layout
    }
}

struct Scene {
    window: Harness,
    css: RwSignal<String>,
    seen: Rc<RefCell<Seen>>,
}

/// Two dots of 24 pixels in a box named `outer`.
fn scene() -> Scene {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let kept = Rc::clone(&seen);
    let mut window = Harness::new(48.0, 24.0, 1.0, move || {
        let dot = || {
            Element::new(Dot(Rc::clone(&kept)))
                .style_name("dot")
                .width(px(24.0))
                .height(px(24.0))
        };
        panel().style_name("outer").child(dot()).child(dot())
    });
    let css = RwSignal::new(String::new());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.frame();
    Scene { window, css, seen }
}

impl Scene {
    fn apply(&mut self, css: &str) -> bool {
        self.css.set(css.to_owned());
        let report = self.window.frame();
        self.window.assert_matches_full_repaint();
        report.layout_ran
    }

    fn ink(&self) -> Option<Rect> {
        self.window.ink_bounds()
    }
}

#[test]
fn a_path_does_not_inherit_unless_it_is_asked_to() {
    let mut scene = scene();
    let own = scene.ink();
    let outer = "outer { mark-path: path('M0 0H6V6H0Z'); }";
    scene.apply(outer);
    assert_eq!(scene.ink(), own);
    assert!(!scene.apply(&format!("{outer} dot {{ mark-path: inherit; }}")));
    assert_eq!(scene.ink(), Some(Rect::new(0.0, 0.0, 36.0, 12.0)));
    scene.apply("dot { mark-path: path('M0 0H6V6H0Z'); } dot { mark-path: initial; }");
    assert_eq!(scene.ink(), own);
    scene.apply(":root { --square: path('M0 0H6V6H0Z'); } dot { mark-path: var(--square); }");
    assert_eq!(scene.ink(), Some(Rect::new(0.0, 0.0, 36.0, 12.0)));
}

#[test]
fn the_nodes_of_a_rule_share_its_path() {
    let mut scene = scene();
    scene.seen.borrow_mut().paths.clear();
    scene.apply("dot { mark-path: path('M0 0H6V6H0Z'); }");
    let seen = scene.seen.borrow();
    let paths: Vec<_> = seen.paths.iter().flatten().collect();
    assert!(paths.len() >= 2);
    assert!(paths.iter().all(|path| Rc::ptr_eq(path, paths[0])));
}

#[test]
fn a_widget_hears_of_its_content_only_when_it_changes() {
    let mut scene = scene();
    assert!(scene.apply("dot { content: 'a'; }"));
    assert!(!scene.apply("dot { content: 'a'; mark-path: path('M0 0H6V6'); }"));
    assert!(scene.apply("dot { mark-path: path('M0 0H6V6'); }"));
    let seen = scene.seen.borrow();
    let a = Some("a".to_owned());
    assert_eq!(seen.contents, [a.clone(), a, None, None]);
}
