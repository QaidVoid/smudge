//! What a pen does to the widgets, which is what a mouse does.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, text_area};
use smudge_widgets::{ContextMenuExt, ScrollExt, column, menu, menu_item, row, scroll, slider};

type Log = Rc<RefCell<Vec<String>>>;

/// The widgets of the check, each in a row of 50 pixels.
struct Page {
    harness: Harness,
    log: Log,
    volume: RwSignal<f64>,
    offset: RwSignal<f32>,
}

fn say(log: &Log, what: impl Into<String>) {
    log.borrow_mut().push(what.into());
}

fn drags(log: &Log) -> Element<Panel> {
    let (took, ended) = (Rc::clone(log), Rc::clone(log));
    let part = || panel().width(px(100.0)).height(px(50.0));
    let source = part()
        .drag_source(|| 7_u32)
        .on_drag_end(move |took| say(&ended, format!("drag ended {took}")));
    let target = part().drop_target(
        |_: &u32| true,
        move |number, at| say(&took, format!("dropped {number} at {at:?}")),
    );
    row().gap(px(0.0)).child(source).child(target)
}

fn menus(log: &Log) -> Element<Panel> {
    let (from_bar, from_menu) = (Rc::clone(log), Rc::clone(log));
    let item = |log: &Log, name: &'static str| {
        let log = Rc::clone(log);
        menu_item(name, move || say(&log, name))
    };
    let file = menu("File", move || vec![item(&from_bar, "Open")]);
    let area = panel().width(px(100.0)).height(px(50.0));
    row()
        .gap(px(0.0))
        .child(file.width(px(100.0)).height(px(50.0)))
        .child(area.context_menu(move || vec![item(&from_menu, "Rename")]))
}

impl Page {
    fn new() -> Page {
        TextSystem::bundled_only().install();
        let log = Log::default();
        let (volume, offset) = (RwSignal::new(0.0), RwSignal::new(0.0));
        let shown = (volume.clone(), offset.clone(), Rc::clone(&log));
        let harness = Harness::new(200.0, 400.0, 1.0, move || {
            let (volume, offset, log) = &shown;
            let text = RwSignal::new(String::from("one two three"));
            let long = panel().height(px(500.0));
            let list = scroll(long).offset(offset.clone());
            column()
                .gap(px(0.0))
                .child(text_area(text).width(px(200.0)).height(px(50.0)))
                .child(slider(volume.clone(), 0.0..=100.0, 1.0).height(px(50.0)))
                .child(list.width(px(200.0)).height(px(50.0)))
                .child(drags(log))
                .child(menus(log))
        });
        let mut page = Page {
            harness,
            log,
            volume,
            offset,
        };
        page.harness.settle();
        page
    }

    /// Presses `button` of `pointer` at the first of `places`, goes through the others
    /// and releases it at the last one. A pen comes near before and goes away after.
    fn stroke(&mut self, pointer: Pointer, button: PointerButton, places: &[(f32, f32)]) {
        let point = |&(x, y): &(f32, f32)| Point { x, y };
        let moved = |position| InputEvent::PointerMoved { position, pointer };
        let first = point(&places[0]);
        self.harness.event(moved(first));
        self.harness.event(InputEvent::PointerDown {
            position: first,
            button,
            pointer,
        });
        self.harness.settle();
        for place in &places[1..] {
            self.harness.event(moved(point(place)));
            self.harness.settle();
        }
        self.harness.event(InputEvent::PointerUp {
            position: point(&places[places.len() - 1]),
            button,
            pointer,
        });
        if pointer != Pointer::MOUSE {
            self.harness.event(InputEvent::PointerLeft { pointer });
        }
        self.harness.settle();
    }

    /// Returns the bytes that are selected in the text.
    fn selected(&mut self) -> (usize, usize) {
        let nodes = self.harness.app().semantics_nodes();
        let mut each = nodes.iter().filter_map(|node| node.text_selection);
        let selection = each.next().expect("a text field");
        (selection.anchor.byte, selection.focus.byte)
    }

    /// Taps with `pointer` on what is called `name`.
    fn choose(&mut self, pointer: Pointer, name: &str) {
        let nodes = self.harness.app().semantics_nodes();
        let mut each = nodes.iter();
        let node = each.find(|node| node.label.as_deref() == Some(name));
        let bounds = node.unwrap_or_else(|| panic!("no {name}")).bounds;
        let middle = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        self.stroke(pointer, PointerButton::Primary, &[middle]);
    }
}

/// Uses each widget with `pointer`, and tells what came of it.
fn uses_them_all(pointer: Pointer) -> Vec<String> {
    let mut page = Page::new();
    let primary = PointerButton::Primary;
    let mut told = Vec::new();

    page.stroke(
        pointer,
        primary,
        &[(4.0, 14.0), (30.0, 14.0), (190.0, 14.0)],
    );
    told.push(format!("dragged over {:?}", page.selected()));
    page.harness.advance(std::time::Duration::from_secs(2));
    for _ in 0..2 {
        page.stroke(pointer, primary, &[(12.0, 14.0)]);
    }
    told.push(format!("tapped twice on {:?}", page.selected()));

    page.stroke(
        pointer,
        primary,
        &[(10.0, 75.0), (100.0, 75.0), (150.0, 90.0)],
    );
    told.push(format!("volume {}", page.volume.get()));

    page.stroke(pointer, primary, &[(100.0, 145.0), (100.0, 105.0)]);
    told.push(format!("pulled to {}", page.offset.get()));
    page.stroke(
        pointer,
        primary,
        &[(196.0, 103.0), (196.0, 115.0), (196.0, 125.0)],
    );
    told.push(format!("scrolled to {}", page.offset.get()));

    page.stroke(
        pointer,
        primary,
        &[(20.0, 175.0), (40.0, 175.0), (150.0, 180.0)],
    );
    page.stroke(pointer, primary, &[(20.0, 225.0)]);
    page.choose(pointer, "Open");
    page.stroke(pointer, PointerButton::Secondary, &[(150.0, 225.0)]);
    page.choose(pointer, "Rename");
    told.extend(page.log.take());
    told
}

#[test]
fn a_pen_uses_the_widgets_as_a_mouse_does() {
    let by_mouse = uses_them_all(Pointer::MOUSE);
    assert_eq!(by_mouse[0], "dragged over (0, 13)");
    assert_eq!(by_mouse[1], "tapped twice on (0, 3)");
    assert_ne!(by_mouse[2], "volume 0");
    assert_eq!(by_mouse[3], "pulled to 0");
    assert_ne!(by_mouse[4], "scrolled to 0");
    let rest = [
        "dropped 7 at Point { x: 50.0, y: 30.0 }",
        "drag ended true",
        "Open",
        "Rename",
    ];
    assert_eq!(by_mouse[5..], rest);
    let pen = Pointer::pen(PointerId(3)).with_pressure(0.4);
    assert_eq!(uses_them_all(pen), by_mouse);
    assert_eq!(uses_them_all(Pointer::eraser(PointerId(4))), by_mouse);
}
