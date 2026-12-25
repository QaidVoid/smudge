//! The lock that keeps the pointer in place, on a compositor that a check scripts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::process::ExitCode;

use smudge_core::element::Element;
use smudge_core::geometry::Size;
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::pct;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Cursor, WindowAttributes};
use smudge_platform::run_with;
use smudge_platform::wayland::lock;
use wayland_protocols::wp::pointer_constraints::zv1::server::zwp_locked_pointer_v1::ZwpLockedPointerV1;
use wayland_server::protocol::wl_pointer::WlPointer;
use wayland_server::protocol::wl_surface::WlSurface;

use crate::keys::{reports, skip_to};
use crate::layers::{
    PLAIN, assert_says, exit, listen_for, offer, said, settle, shown, start_with, strip,
};
use crate::linux::Check;
use crate::scripted::{Desk, Offer, Scripted};
use crate::server::Client;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_locked_pointer_tells_how_the_mouse_moves",
        a_locked_pointer_tells_how_the_mouse_moves,
    ),
    (
        "a_pointer_is_locked_once_it_is_over_the_window",
        a_pointer_is_locked_once_it_is_over_the_window,
    ),
    (
        "a_window_that_closes_lets_go_of_the_pointer",
        a_window_that_closes_lets_go_of_the_pointer,
    ),
    (
        "a_lock_hides_no_cursor_of_another_window",
        a_lock_hides_no_cursor_of_another_window,
    ),
    (
        "a_window_that_hides_lets_go_of_the_pointer",
        a_window_that_hides_lets_go_of_the_pointer,
    ),
    (
        "the_lock_of_the_session_ends_that_of_the_pointer",
        the_lock_of_the_session_ends_that_of_the_pointer,
    ),
    (
        "a_compositor_that_locks_no_pointer_is_reported_once",
        a_compositor_that_locks_no_pointer_is_reported_once,
    ),
];

fn start(compositor: &Scripted) -> Client {
    let mut client = start_with(compositor, "aims", |_| {});
    shown(compositor, 0);
    settle(compositor, &mut client);
    client
}

fn enter(serial: u32) -> impl Fn(&WlPointer, &WlSurface) {
    move |pointer, surface| pointer.enter(serial, surface, 9.0, 5.0)
}

/// Moves the mouse by `x` and `y`, which the compositor makes twice as fast.
fn slide(desk: &mut Desk, x: f64, y: f64) {
    for motion in desk.motions() {
        motion.relative_motion(0, 0, x * 2.0, y * 2.0, x, y);
    }
}

/// Returns what the clients asked of the cursor last.
fn cursor(compositor: &Scripted) -> String {
    compositor.with(|desk| desk.cursors.last().cloned().expect("a cursor"))
}

/// Returns the surfaces on which a pointer is to be locked.
fn aimed(compositor: &Scripted) -> Vec<usize> {
    compositor.with(|desk| desk.aims().map(|(at, _)| at).collect())
}

/// The compositor grants the lock late, takes it away and gives it back.
fn a_locked_pointer_tells_how_the_mouse_moves() -> Result<(), String> {
    let compositor = Scripted::start("aims", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.point(0, enter(1)));
    client.say("aim strip");
    assert_says(&client, &["strip wants true"]);
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [0]);
    assert_eq!(cursor(&compositor), "Pointer 1", "nothing is locked yet");
    for _ in 0..2 {
        compositor.with(|desk| slide(desk, 1.0, 1.0));
        assert_eq!(said(&compositor, &mut client), [""; 0]);
        compositor.with(|desk| {
            desk.aims().for_each(|(_, lock)| lock.locked());
            slide(desk, 2.5, -300.0);
        });
        assert_eq!(said(&compositor, &mut client), ["strip by 2.5 -300"]);
        assert_eq!(cursor(&compositor), "nothing 1");
        compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.unlocked()));
        assert_eq!(said(&compositor, &mut client), [""; 0]);
        assert_eq!(cursor(&compositor), "Pointer 1");
    }
    compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.locked()));
    client.say("rest strip");
    assert_says(&client, &["strip wants false"]);
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [0; 0]);
    assert_eq!(cursor(&compositor), "Pointer 1");
    compositor.with(|desk| slide(desk, 1.0, 1.0));
    assert_eq!(said(&compositor, &mut client), [""; 0]);
    assert!(client.finish());
    Ok(())
}

fn a_pointer_is_locked_once_it_is_over_the_window() -> Result<(), String> {
    let two = Offer {
        seats: 2,
        ..offer(&[PLAIN])
    };
    let compositor = Scripted::start("aims-later", two);
    let mut client = start(&compositor);
    client.say("aim strip");
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [0; 0]);
    for (which, wanted) in [(0, vec![0]), (1, vec![0, 0])] {
        compositor.with(move |desk| desk.point_with(which, 0, enter(1)));
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor), wanted);
    }
    let locks = || {
        let all = |desk: &mut Desk| desk.aims().map(|(_, lock)| lock.clone()).collect();
        compositor.with(all)
    };
    let before: Vec<ZwpLockedPointerV1> = locks();
    compositor.with(|desk| {
        desk.point_with(0, 0, |pointer, surface| pointer.leave(2, surface));
        desk.point_with(0, 0, enter(3));
    });
    settle(&compositor, &mut client);
    assert_eq!(locks(), before, "each pointer keeps its lock");
    assert!(client.finish());
    Ok(())
}

/// The pointer goes to the window from another one that wants to lock it too.
fn a_window_that_closes_lets_go_of_the_pointer() -> Result<(), String> {
    let compositor = Scripted::start("aims-closed", offer(&[PLAIN]));
    let mut client = start(&compositor);
    compositor.with(|desk| desk.point(0, enter(1)));
    client.say("aim strip");
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [0]);
    client.say("window");
    shown(&compositor, 1);
    compositor.with(|desk| {
        desk.point(0, |pointer, surface| pointer.leave(2, surface));
        desk.point(1, enter(3));
    });
    client.say("aim window");
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [1]);
    compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.locked()));
    client.say("close");
    settle(&compositor, &mut client);
    let left = compositor.with(|desk| (desk.aims().count(), desk.motions().count()));
    assert_eq!(left, (0, 0));
    compositor.with(|desk| desk.point(0, enter(4)));
    settle(&compositor, &mut client);
    assert_eq!(aimed(&compositor), [0]);
    assert!(client.finish());
    Ok(())
}

/// The compositor takes the lock away only after the pointer is over another window.
fn a_lock_hides_no_cursor_of_another_window() -> Result<(), String> {
    let compositor = Scripted::start("aims-other", offer(&[PLAIN]));
    let mut client = start(&compositor);
    client.say("window");
    shown(&compositor, 1);
    compositor.with(|desk| desk.point(0, enter(1)));
    client.say("aim strip");
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.aims().for_each(|(_, lock)| lock.locked());
        desk.point(0, |pointer, surface| pointer.leave(2, surface));
        desk.point(1, enter(3));
    });
    settle(&compositor, &mut client);
    assert_eq!(cursor(&compositor), "Pointer 3");
    compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.unlocked()));
    settle(&compositor, &mut client);
    assert_eq!(cursor(&compositor), "Pointer 3");
    assert!(client.finish());
    Ok(())
}

fn a_window_that_hides_lets_go_of_the_pointer() -> Result<(), String> {
    for name in ["strip", "window"] {
        let compositor = Scripted::start("aims-hides", offer(&[PLAIN]));
        let mut client = start(&compositor);
        client.say("window");
        shown(&compositor, 1);
        let at = usize::from(name == "window");
        compositor.with(move |desk| desk.point(at, enter(1)));
        client.say(&format!("aim {name}"));
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor), [at]);
        compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.locked()));
        settle(&compositor, &mut client);
        assert_eq!(cursor(&compositor), "nothing 1");
        client.say(&format!("hide {name}"));
        assert_says(&client, &[&format!("{name} wants false")]);
        settle(&compositor, &mut client);
        let left = compositor.with(|desk| (desk.aims().count(), desk.motions().count()));
        assert_eq!(left, (0, 0));
        assert_eq!(cursor(&compositor), "Pointer 1", "it shows again");
        client.say(&format!("show {name}"));
        shown(&compositor, 2);
        compositor.with(|desk| desk.point(2, enter(2)));
        client.say(&format!("aim {name}"));
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor), [2]);
        assert!(client.finish());
    }
    Ok(())
}

/// An app that asks behind the lock of the session has the pointer after it only
/// if it still asks.
fn the_lock_of_the_session_ends_that_of_the_pointer() -> Result<(), String> {
    for still in [false, true] {
        let compositor = Scripted::start("aims-behind", offer(&[PLAIN]));
        let mut client = start(&compositor);
        compositor.with(|desk| desk.point(0, enter(1)));
        client.say("aim strip");
        settle(&compositor, &mut client);
        compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.locked()));
        client.say("lock");
        skip_to(&client, "strip wants false");
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor), [0; 0]);
        client.say("aim strip");
        if !still {
            client.say("rest strip");
        }
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor), [0; 0]);
        client.say("unlock");
        settle(&compositor, &mut client);
        compositor.with(|desk| desk.point(0, enter(2)));
        settle(&compositor, &mut client);
        assert_eq!(aimed(&compositor).len(), usize::from(still));
        assert!(client.finish());
    }
    Ok(())
}

fn a_compositor_that_locks_no_pointer_is_reported_once() -> Result<(), String> {
    for (constraints, what) in [
        (false, "cannot lock the pointer"),
        (true, "does not tell how a locked pointer moves"),
    ] {
        let few = Offer {
            constraints,
            motions: false,
            ..offer(&[PLAIN])
        };
        let compositor = Scripted::start("aims-not", few);
        let errors = compositor.write("errors", b"");
        let file = File::create(&errors).expect("the directory is writable");
        let mut client = start_with(&compositor, "aims", |command| {
            command.stderr(file);
        });
        shown(&compositor, 0);
        client.say("window");
        shown(&compositor, 1);
        for (at, name) in ["strip", "window"].into_iter().enumerate() {
            compositor.with(move |desk| desk.point(at, enter(1)));
            client.say(&format!("aim {name}"));
            settle(&compositor, &mut client);
            compositor.with(|desk| desk.aims().for_each(|(_, lock)| lock.locked()));
            settle(&compositor, &mut client);
            let hides = cursor(&compositor) == "nothing 1";
            assert_eq!(hides, constraints, "{name}");
            compositor.with(move |desk| {
                desk.point(at, |pointer, surface| pointer.leave(2, surface));
            });
        }
        assert_eq!(reports(&errors, what), 1);
        assert!(client.finish());
    }
    Ok(())
}

thread_local! {
    static WISHES: RefCell<HashMap<&'static str, RwSignal<bool>>> = RefCell::default();
    static SCOPES: RefCell<HashMap<&'static str, Owner>> = RefCell::default();
    static APP: RefCell<Option<Owner>> = const { RefCell::new(None) };
    static CLOSES: RefCell<Option<window::WindowHandle>> = const { RefCell::new(None) };
}

/// The content of the window `name`, which tells how a locked pointer moves.
fn aims(name: &'static str) -> Element<Panel> {
    let wish = RwSignal::new(false);
    WISHES.with_borrow_mut(|all| all.insert(name, wish.clone()));
    let scope = Owner::current().expect("a window has a scope");
    SCOPES.with_borrow_mut(|all| all.insert(name, scope));
    let (wants, mut before) = (wish.clone(), false);
    RenderEffect::new(move || {
        let wants = wants.get();
        if std::mem::replace(&mut before, wants) != wants {
            println!("{name} wants {wants}");
        }
    });
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .cursor(Cursor::Pointer)
        .lock_pointer(wish)
        .on_pointer_motion(move |by| println!("{name} by {} {}", by.x, by.y))
}

fn follow(line: &str) -> bool {
    let within = |act: &dyn Fn()| {
        let app = APP.with_borrow(|app| app.clone().expect("the app runs"));
        app.with(act);
    };
    let wish = |name: &str, wanted| WISHES.with_borrow(|all| all[name].set(wanted));
    let turn = |name: &str, visible| {
        let scope = SCOPES.with_borrow(|all| all[name].clone());
        scope.with(|| window::set_visible(visible));
    };
    match line.split_once(' ').unwrap_or((line, "")) {
        ("aim", name) => wish(name, true),
        ("rest", name) => wish(name, false),
        ("hide", name) => turn(name, false),
        ("show", name) => turn(name, true),
        ("window", _) => within(&|| {
            let attributes = WindowAttributes::new().size(Size::new(300.0, 200.0));
            CLOSES.set(Some(window::open(attributes, || aims("window"))));
        }),
        ("close", _) => CLOSES.take().expect("a window").close(),
        ("lock", _) => within(&|| lock::lock(|_| panel()).expect("a lock")),
        ("unlock", _) => lock::unlock().expect("a locked session"),
        _ => return false,
    }
    true
}

/// Runs the client `name`, if it is the one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let build = || {
        APP.set(Owner::current());
        aims("strip")
    };
    (name == "aims").then(|| exit(run_with(strip(), build, |_| listen_for(follow))))
}
