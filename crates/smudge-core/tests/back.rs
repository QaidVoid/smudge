//! The system's back action: what it reaches, and in which order.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::animation::Spring;
use smudge_core::element::{Layer, Placement, show};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::{
    self, BackEdge, BackProgress, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes,
};
use smudge_test::Harness;

type Log = Rc<RefCell<Vec<&'static str>>>;

fn note(log: &Log, text: &'static str) -> impl FnMut() + 'static {
    let log = Rc::clone(log);
    move || log.borrow_mut().push(text)
}

#[test]
fn without_a_handler_the_action_stays_with_the_system() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, panel);
    harness.frame();
    assert!(!harness.app().takes_back());
    assert!(!harness.app().go_back());
}

#[test]
fn the_newest_handler_gets_the_action_first() {
    let log = Log::default();
    let (page, menu) = (RwSignal::new(false), RwSignal::new(false));
    let mut harness = Harness::new(100.0, 100.0, 1.0, {
        let (log, page, menu) = (Rc::clone(&log), page.clone(), menu.clone());
        move || {
            window::on_back(note(&log, "app"));
            let (shows, close) = (page.clone(), page);
            panel()
                .overlay_in(Layer::Popup, menu, Placement::Below, || {
                    panel().width(px(10.0)).height(px(10.0))
                })
                .child(show(
                    move || shows.get(),
                    move || {
                        let mut heard = note(&log, "page");
                        let close = close.clone();
                        panel().on_back(move || {
                            heard();
                            close.set(false);
                        })
                    },
                ))
        }
    });
    harness.frame();
    menu.set(true);
    harness.frame();
    page.set(true);
    harness.frame();

    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["page"]);
    harness.frame();
    assert!(harness.app().go_back());
    assert!(!menu.get(), "the menu opened before the page");
    assert_eq!(log.take(), [""; 0]);
    harness.frame();
    assert!(harness.app().go_back());
    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["app", "app"]);
}

#[test]
fn a_handler_goes_with_the_scope_that_added_it() {
    let page = RwSignal::new(true);
    let shows = page.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        panel().child(show(
            move || shows.get(),
            || {
                window::on_back(|| {});
                panel()
            },
        ))
    });
    harness.frame();
    assert!(harness.app().takes_back());
    page.set(false);
    harness.frame();
    assert!(!harness.app().takes_back());
}

#[test]
fn a_dialog_closes_unless_something_inside_it_takes_the_action() {
    let log = Log::default();
    let (open, inner) = (RwSignal::new(true), RwSignal::new(true));
    let mut harness = Harness::new(100.0, 100.0, 1.0, {
        let (log, open, inner) = (Rc::clone(&log), open.clone(), inner.clone());
        move || {
            panel().overlay_in(Layer::Dialog, open, Placement::Cover, move || {
                let (inner, log) = (inner.clone(), Rc::clone(&log));
                panel().child(
                    panel()
                        .hidden(move || !inner.get())
                        .on_back(note(&log, "inside")),
                )
            })
        }
    });
    harness.frame();
    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["inside"]);
    assert!(open.get());
    inner.set(false);
    harness.frame();
    assert!(harness.app().go_back());
    assert_eq!(log.take(), [""; 0], "a hidden element is passed over");
    assert!(!open.get());
    assert!(
        !harness.app().takes_back(),
        "a dialog that closes is gone at once"
    );
}

#[test]
fn a_tooltip_a_toast_and_a_floating_panel_leave_the_action_alone() {
    for layer in [Layer::Tooltip, Layer::Toast, Layer::Floating] {
        let open = RwSignal::new(true);
        let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
            panel().overlay_in(layer, open, Placement::BottomRight, || {
                panel().width(px(10.0)).height(px(10.0))
            })
        });
        harness.frame();
        assert!(!harness.app().takes_back(), "{layer:?}");
    }
}

#[test]
fn a_binding_follows_the_gesture_until_it_ends() {
    let open = RwSignal::new(true);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut harness = Harness::new(100.0, 100.0, 1.0, {
        let (open, seen) = (open.clone(), Rc::clone(&seen));
        move || {
            panel().overlay_in(Layer::Dialog, open, Placement::Cover, move || {
                let seen = Rc::clone(&seen);
                panel().opacity(move || {
                    let pulled = window::back_progress().map_or(0.0, |back| back.progress);
                    seen.borrow_mut().push(pulled);
                    1.0 - pulled / 2.0
                })
            })
        }
    });
    harness.frame();
    for progress in [Some(0.0), Some(0.4), Some(7.0), None] {
        let progress = progress.map(|progress| BackProgress::new(progress, Some(BackEdge::Left)));
        harness.app().set_back_progress(progress);
        harness.frame();
    }
    assert_eq!(seen.take(), [0.0, 0.0, 0.4, 1.0, 0.0]);
    assert!(open.get(), "a gesture that is let go of closes nothing");

    let progress = BackProgress::new(0.8, None);
    harness.app().set_back_progress(Some(progress));
    harness.app().go_back();
    harness.frame();
    assert!(!open.get());
    harness.app().set_back_progress(None);
}

#[test]
fn each_surface_takes_the_action_unless_a_modal_dialog_blocks_it() {
    let log = Log::default();
    let (first, second) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        window::on_back(note(&first, "first"));
        panel()
    });
    let app = harness.app();
    let role = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    let dialog = app.open_surface(WindowAttributes::new().role(role), move || {
        window::on_back(note(&second, "dialog"));
        panel()
    });
    assert!(!app.takes_back() && !app.go_back(), "the dialog blocks it");
    {
        let mut surface = app.surface_mut(dialog.id()).expect("it is open");
        assert!(surface.takes_back() && surface.go_back());
    }
    assert_eq!(log.take(), ["dialog"]);
    app.set_surface_state(dialog.id(), SurfaceState::Closed);
    assert!(app.takes_back() && app.go_back());
    assert_eq!(log.take(), ["first"]);
}

#[test]
fn a_dialog_that_opens_again_while_it_fades_is_the_newest() {
    let log = Log::default();
    let (open, page, inner) = (
        RwSignal::new(true),
        RwSignal::new(false),
        RwSignal::new(true),
    );
    let mut harness = Harness::new(100.0, 100.0, 1.0, {
        let (log, open, page) = (Rc::clone(&log), open.clone(), page.clone());
        let inner = inner.clone();
        move || {
            let dialog = Rc::clone(&log);
            panel()
                .overlay_in(Layer::Dialog, open, Placement::Cover, move || {
                    let (inner, log) = (inner.clone(), Rc::clone(&dialog));
                    panel().exit(Spring::SMOOTH).child(show(
                        move || inner.get(),
                        move || {
                            window::on_back(note(&log, "older inside"));
                            panel().on_back(note(&log, "inside"))
                        },
                    ))
                })
                .child(show(
                    move || page.get(),
                    move || panel().on_back(note(&log, "page")),
                ))
        }
    });
    harness.frame();
    open.set(false);
    harness.frame();
    page.set(true);
    harness.frame();
    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["page"], "the dialog is closed");
    open.set(true);
    harness.frame();

    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["inside"], "what is in the dialog comes along");
    inner.set(false);
    harness.frame();
    assert!(harness.app().go_back());
    assert!(!open.get(), "the dialog opened after the page");
    harness.frame();
    assert!(harness.app().go_back());
    assert_eq!(log.take(), ["page"]);
}

#[test]
fn what_comes_back_while_it_fades_brings_the_handlers_of_its_scope() {
    for overlay in [false, true] {
        let log = Log::default();
        let (first, second) = (RwSignal::new(true), RwSignal::new(false));
        let mut harness = Harness::new(100.0, 100.0, 1.0, {
            let (log, first, second) = (Rc::clone(&log), first.clone(), second.clone());
            move || {
                let page = |name| {
                    let log = Rc::clone(&log);
                    move || {
                        window::on_back(note(&log, name));
                        panel().exit(Spring::SMOOTH)
                    }
                };
                let root = panel().child(show(move || second.get(), page("second")));
                if overlay {
                    root.overlay_in(Layer::Floating, first, Placement::Below, page("first"))
                } else {
                    root.child(show(move || first.get(), page("first")))
                }
            }
        });
        harness.frame();
        first.set(false);
        harness.frame();
        second.set(true);
        harness.frame();
        assert!(harness.app().go_back());
        first.set(true);
        harness.frame();
        assert!(harness.app().go_back());
        assert_eq!(log.take(), ["second", "first"], "overlay: {overlay}");
    }
}
