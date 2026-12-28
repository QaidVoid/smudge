//! The focus after nodes fade out, which ends where it does when the nodes go
//! at once.

use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::{Element, Placement, show};
use smudge_core::geometry::{Point, Rect};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const FRAME: Duration = Duration::from_millis(16);

const EMPTY: Point = Point { x: 190.0, y: 190.0 };

/// How a node goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    AtOnce,
    Rule,
    Element,
}

const WAYS: [Way; 3] = [Way::AtOnce, Way::Rule, Way::Element];

impl Way {
    fn leaves(self, node: Element<Panel>) -> Element<Panel> {
        let node = node.style_name("leaving");
        match self {
            Way::Element => node.enter(Spring::SMOOTH).exit(Spring::SMOOTH),
            _ => node,
        }
    }

    fn style(self, window: &mut Harness) {
        if self == Way::Rule {
            let sheet = Stylesheet::parse("app.css", "leaving { fade: spring(smooth); }");
            assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
            window.app().add_stylesheet(sheet);
        }
        window.settle();
    }
}

fn play(window: &mut Harness) {
    window.settle();
    for _ in 0..200 {
        if !window.app().is_animating() {
            return;
        }
        window.advance(FRAME);
    }
    panic!("the fade never ends");
}

fn control(name: &'static str) -> Element<Panel> {
    panel()
        .width(px(20.0))
        .height(px(20.0))
        .role(Role::Button)
        .accessible_label(name)
        .focusable()
}

/// Controls named "field", "file", "edit" and "note", the last three with a
/// popup each. "file" and "edit" open a trap and "note" a popup without one.
/// `dialog` shows a trap in the tree itself.
struct Stage {
    window: Harness,
    way: Way,
    file: RwSignal<bool>,
    edit: RwSignal<bool>,
    note: RwSignal<bool>,
    dialog: RwSignal<bool>,
    titles: RwSignal<bool>,
    file_disabled: RwSignal<bool>,
}

fn stage(way: Way) -> Stage {
    let [file, edit, note, dialog, file_disabled] = std::array::from_fn(|_| RwSignal::new(false));
    let titles = RwSignal::new(true);
    let inside = |name| control(name).autofocus();
    let trap = move |name| way.leaves(panel().trap_focus().child(inside(name)));
    let (f, e, n, d, t, off) = (
        file.clone(),
        edit.clone(),
        note.clone(),
        dialog.clone(),
        titles.clone(),
        file_disabled.clone(),
    );
    let mut window = Harness::new(200.0, 200.0, 1.0, move || {
        let (f, e, n, d, t, off) = (
            f.clone(),
            e.clone(),
            n.clone(),
            d.clone(),
            t.clone(),
            off.clone(),
        );
        let place = Placement::BelowRect(Rect::default());
        panel()
            .column()
            .child(control("field").autofocus())
            .child(show(
                move || t.get(),
                move || {
                    let off = off.clone();
                    panel()
                        .child(control("file").disabled(move || off.get()).overlay(
                            f.clone(),
                            place,
                            move || trap("new"),
                        ))
                        .child(control("edit").overlay(e.clone(), place, move || trap("cut")))
                },
            ))
            .child(
                control("note")
                    .overlay(n, place, move || way.leaves(panel().child(inside("undo")))),
            )
            .child(show(move || d.get(), move || trap("ok")))
    });
    way.style(&mut window);
    Stage {
        window,
        way,
        file,
        edit,
        note,
        dialog,
        titles,
        file_disabled,
    }
}

impl Stage {
    fn set(&mut self, signal: fn(&Stage) -> &RwSignal<bool>, on: bool) {
        signal(self).set(on);
        self.window.advance(FRAME);
    }

    /// Opens or closes a popup and checks that its content took the focus.
    fn open(&mut self, signal: fn(&Stage) -> &RwSignal<bool>, content: &str) {
        self.set(signal, true);
        play(&mut self.window);
        assert_eq!(self.focused().as_deref(), Some(content), "{:?}", self.way);
    }

    fn focused(&mut self) -> Option<String> {
        let nodes = self.window.app().semantics_nodes();
        nodes.into_iter().find(|node| node.focused)?.label
    }
}

/// Checks that the focus is on `expected` once everything ended, however the
/// nodes that `script` closes go.
fn ends_on(expected: Option<&str>, script: impl Fn(&mut Stage)) {
    let ends = WAYS.map(|way| {
        let mut stage = stage(way);
        script(&mut stage);
        play(&mut stage.window);
        (way, stage.focused())
    });
    let expected = expected.map(str::to_owned);
    assert_eq!(ends, WAYS.map(|way| (way, expected.clone())));
}

#[test]
fn a_popup_without_a_trap_gives_the_focus_back_as_it_closes() {
    ends_on(Some("field"), |stage| {
        stage.open(|s| &s.note, "undo");
        stage.set(|s| &s.note, false);
        assert_eq!(stage.focused().as_deref(), Some("field"));
    });
}

#[test]
fn a_popup_that_closes_under_a_trap_gives_the_focus_to_nothing_behind_it() {
    ends_on(Some("ok"), |stage| {
        stage.open(|s| &s.note, "undo");
        stage.open(|s| &s.dialog, "ok");
        stage.set(|s| &s.note, false);
    });
}

#[test]
fn focus_cleared_while_a_popup_fades_stays_cleared() {
    ends_on(None, |stage| {
        stage.open(|s| &s.file, "new");
        stage.set(|s| &s.file, false);
        assert_eq!(stage.focused().as_deref(), Some("file"));
        stage.window.click(EMPTY);
    });
    ends_on(None, |stage| {
        stage.open(|s| &s.dialog, "ok");
        stage.set(|s| &s.dialog, false);
        assert_eq!(stage.focused().as_deref(), Some("field"));
        stage.window.click(EMPTY);
    });
}

#[test]
fn a_popup_opened_again_while_it_fades_gives_back_the_focus_of_now() {
    ends_on(None, |stage| {
        stage.open(|s| &s.dialog, "ok");
        stage.set(|s| &s.dialog, false);
        stage.window.click(EMPTY);
        stage.set(|s| &s.dialog, true);
        stage.set(|s| &s.dialog, false);
    });
}

#[test]
fn a_popup_that_closes_as_the_next_one_opens_gives_nothing_back_later() {
    ends_on(Some("edit"), |stage| {
        stage.open(|s| &s.file, "new");
        stage.file.set(false);
        stage.set(|s| &s.edit, true);
        assert_eq!(stage.focused().as_deref(), Some("cut"));
        stage.set(|s| &s.edit, false);
    });
    ends_on(Some("edit"), |stage| {
        stage.open(|s| &s.file, "new");
        stage.edit.set(true);
        stage.set(|s| &s.file, false);
        assert_eq!(stage.focused().as_deref(), Some("cut"));
        stage.set(|s| &s.edit, false);
    });
}

#[test]
fn a_popup_whose_opener_is_disabled_or_gone_gives_the_focus_back_once() {
    ends_on(Some("field"), |stage| {
        stage.open(|s| &s.file, "new");
        stage.file_disabled.set(true);
        stage.set(|s| &s.file, false);
        stage.set(|s| &s.file_disabled, false);
    });
    ends_on(None, |stage| {
        stage.open(|s| &s.file, "new");
        stage.set(|s| &s.file, false);
        stage.set(|s| &s.titles, false);
    });
}
