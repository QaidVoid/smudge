//! The starts of an app that reach the one that runs, and the handle of its first
//! window.

use std::cell::RefCell;
use std::ffi::OsString;
use std::rc::Rc;

use smudge_core::app::{Activation, App, AppConfig, RepaintMode, on_activate};
use smudge_core::element::show;
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_core::window::{self, SurfaceState, WindowAttributes, WindowCommand};

type Heard = Rc<RefCell<Vec<OsString>>>;

fn config() -> AppConfig {
    AppConfig {
        viewport: Size::new(200.0, 100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

fn start(name: impl Into<OsString>) -> Activation {
    Activation::new([name.into()])
}

/// Notes the first argument of each start in `heard`.
fn note(heard: &Heard) -> impl Fn(Activation) + 'static {
    let heard = Rc::clone(heard);
    move |start| heard.borrow_mut().extend(start.args)
}

#[test]
fn starts_wait_for_the_handler_and_come_once_in_their_order() {
    let heard = Heard::default();
    let mut app = App::new(config(), panel);
    let names: Vec<OsString> = (0..64).map(|one| one.to_string().into()).collect();
    for name in &names {
        assert!(app.activate(start(name)));
    }
    assert!(!app.activate(start("one too many")));

    app.configure(|_| on_activate(note(&heard)));
    assert_eq!(*heard.borrow(), names);

    app.configure(|_| on_activate(note(&heard)));
    assert_eq!(heard.borrow().len(), names.len(), "none comes twice");
    assert!(app.activate(start("later")));
    assert_eq!(heard.borrow().last(), Some(&"later".into()));
}

#[test]
fn starts_wait_while_the_scope_of_the_handler_is_gone() {
    let heard = Heard::default();
    let shows = RwSignal::new(true);
    let (view, notes) = (shows.clone(), Rc::clone(&heard));
    let mut app = App::new(config(), move || {
        panel().child(show(
            move || view.get(),
            move || {
                on_activate(note(&notes));
                panel()
            },
        ))
    });
    app.frame();
    assert!(app.activate(start("first")));
    shows.set(false);
    app.frame();
    assert!(app.activate(start("second")));
    assert_eq!(*heard.borrow(), ["first"]);

    shows.set(true);
    app.frame();
    assert_eq!(*heard.borrow(), ["first", "second"]);
}

#[test]
fn a_handler_can_replace_itself_while_starts_wait() {
    let heard = Heard::default();
    let mut app = App::new(config(), panel);
    for name in ["first", "second", "third"] {
        app.activate(start(name));
    }
    let notes = Rc::clone(&heard);
    app.configure(|_| {
        on_activate(move |start| {
            notes.borrow_mut().extend(start.args);
            on_activate(note(&notes));
        });
    });
    assert_eq!(*heard.borrow(), ["first", "second", "third"]);
}

#[test]
fn the_first_window_takes_commands_through_its_handle() {
    let own = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&own);
    let mut app = App::new(config(), move || {
        slot.replace(window::current_handle());
        panel()
    });
    let own = own.take().expect("the app runs");
    assert_eq!(own.id(), app.root_surface());
    assert_eq!(own.state(), SurfaceState::Open);
    own.focus();
    assert_eq!(
        app.take_window_commands(),
        [(app.root_surface(), WindowCommand::Focus)]
    );
    drop(app);
    assert_eq!(own.state(), SurfaceState::Closed);
}

#[test]
fn a_window_and_its_opener_have_one_handle() {
    let own = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&own);
    let mut app = App::new(config(), panel);
    let opened = app.open_surface(WindowAttributes::new(), move || {
        slot.replace(window::current_handle());
        panel()
    });
    assert_eq!(own.take().map(|own| own.id()), Some(opened.id()));
}
