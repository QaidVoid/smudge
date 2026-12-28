use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::ptr::NonNull;
use std::time::Duration;
use std::{env, process, thread};

use smudge_core::element::Element;
use smudge_core::geometry::Rect;
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, LayerAttributes, PopupPlace, WindowAttributes, WindowHandle, update_layer,
};

use super::lock::LockState;
use super::*;
use crate::handle::with_window_handles;
use crate::raw_handle::tests::{Compositor, ENDS_LOCK, Heard, Keeper, TAKEN, pointer};
use crate::renderer::RendererChoice;
use crate::window::WindowOptions;

/// Says that a check runs in the process of its own.
const SEALED: &str = "SMUDGE_TEST_SEALED";

/// How long a check takes at most.
const PATIENCE: Duration = Duration::from_secs(20);

/// Runs `check`, the body of the test `name`, in a process that sees nothing of the
/// desktop. An app connects to the session bus when it starts.
fn sealed(name: &str, check: impl FnOnce()) {
    if env::var_os(SEALED).is_some() {
        thread::spawn(|| {
            thread::sleep(PATIENCE);
            eprintln!("the check does not end");
            process::exit(3);
        });
        return check();
    }
    let nowhere = "/nonexistent";
    let output = Command::new(env::current_exe().expect("the test binary"))
        .args(["--exact", &format!("wayland::tests::{name}"), "--nocapture"])
        .env_clear()
        .env(SEALED, "1")
        .env("HOME", nowhere)
        .env("XDG_RUNTIME_DIR", nowhere)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
        .output()
        .expect("the test runs again");
    let said = String::from_utf8_lossy(&output.stdout);
    let failed = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}{failed}"
    );
}

fn attributes(role: SurfaceRole) -> WindowAttributes {
    WindowAttributes::new()
        .size(Size::new(40.0, 40.0))
        .role(role)
}

fn layer(name: &str) -> WindowAttributes {
    attributes(SurfaceRole::Layer(LayerAttributes::new().namespace(name)))
}

fn popup(grab: bool) -> WindowAttributes {
    let anchor = Rect::new(4.0, 4.0, 12.0, 12.0);
    attributes(SurfaceRole::Popup(PopupPlace::new(anchor).grab(grab)))
}

fn content() -> Element<Panel> {
    panel()
}

/// Runs `act` in the window of the calling code once `ready` says so.
fn when(ready: impl Fn() -> bool + 'static, act: impl FnOnce() + 'static) {
    let mut both = Some((ready, act));
    timer::after(Duration::from_millis(2), move || {
        let Some((ready, act)) = both.take() else {
            return;
        };
        if ready() { act() } else { when(ready, act) }
    });
}

/// Runs `act` once this many windows had a renderer that keeps their handle.
fn when_kept(count: usize, act: impl FnOnce() + 'static) {
    when(move || Keeper::taken_up().len() == count, act);
}

/// Runs `act` once this many of the renderers went.
fn when_gone(count: usize, act: impl FnOnce() + 'static) {
    when(move || Keeper::found().len() == count, act);
}

/// Runs `act` once the session is locked and this many windows, with those that
/// cover the monitors, had a renderer that keeps their handle.
fn when_covered(count: usize, act: impl FnOnce() + 'static) {
    let is_covered =
        move || lock::state() == LockState::Locked && Keeper::taken_up().len() == count;
    when(is_covered, act);
}

/// Returns the pointer that the window of the calling code lends.
fn lent() -> Option<NonNull<c_void>> {
    with_window_handles(pointer).ok()?
}

/// Runs an app that starts with `configure` until it ends, and returns what the
/// compositor heard. Every handle has to be good for as long as it was kept.
fn run(windows: usize, configure: impl FnOnce() + 'static) -> Vec<Heard> {
    Keeper::wanted();
    let (compositor, connection) = Compositor::start();
    let options = WindowOptions {
        window: layer("root"),
        renderer: RendererChoice::Cpu,
        ..WindowOptions::default()
    };
    let setup = Setup::new(options, content, |_| configure()).expect("a setup");
    let _ = catch_unwind(AssertUnwindSafe(|| {
        Prepared::on(connection, setup)
            .and_then(Prepared::run)
            .expect("the app runs to its end");
    }));
    let found = Keeper::found();
    assert_eq!(
        found,
        vec![true; windows],
        "a handle went while it was kept"
    );
    compositor.heard()
}

/// Returns what the compositor heard about the surface numbered `surface`.
fn about(heard: &[Heard], surface: usize) -> Vec<Heard> {
    let of = |one: &&Heard| match one {
        Heard::Kept(at) | Heard::RoleGone(at) | Heard::Gone(at) => *at == surface,
    };
    heard.iter().filter(of).copied().collect()
}

/// The order in which a window goes as a rule.
fn in_order(surface: usize) -> [Heard; 3] {
    [
        Heard::Kept(surface),
        Heard::RoleGone(surface),
        Heard::Gone(surface),
    ]
}

fn open(attributes: WindowAttributes) -> WindowHandle {
    window::open(attributes, content)
}

#[test]
fn a_window_that_closes_goes_after_who_keeps_its_handle() {
    sealed(
        "a_window_that_closes_goes_after_who_keeps_its_handle",
        || {
            let heard = run(2, || {
                let other = open(layer("other"));
                when_kept(2, move || other.close());
                when_gone(1, window::quit);
            });
            assert_eq!(about(&heard, 1), in_order(1));
            assert_eq!(about(&heard, 0), in_order(0));
        },
    );
}

#[test]
fn a_window_that_the_compositor_takes_goes_after_who_keeps_its_handle() {
    sealed(
        "a_window_that_the_compositor_takes_goes_after_who_keeps_its_handle",
        || {
            let heard = run(2, || {
                open(layer(TAKEN));
                when_gone(1, window::quit);
            });
            assert_eq!(about(&heard, 1), in_order(1));
        },
    );
}

#[test]
fn a_window_that_opens_again_lends_its_new_surface() {
    sealed("a_window_that_opens_again_lends_its_new_surface", || {
        let heard = run(2, || {
            when_kept(1, || {
                assert_eq!(lent(), Some(Keeper::taken_up()[0]));
                update_layer(|layer| layer.namespace("again"));
            });
            when_kept(2, || {
                assert_eq!(lent(), Some(Keeper::taken_up()[1]));
                window::quit();
            });
        });
        assert_eq!(about(&heard, 0), in_order(0));
        assert_eq!(about(&heard, 1), in_order(1));
    });
}

#[test]
fn a_window_lends_nothing_while_it_hides_and_its_new_surface_after_that() {
    sealed(
        "a_window_lends_nothing_while_it_hides_and_its_new_surface_after_that",
        || {
            let heard = run(3, || {
                let ordinary = attributes(SurfaceRole::Toplevel(ToplevelKind::Normal));
                window::open(ordinary, || {
                    when_kept(2, || {
                        assert_eq!(lent(), Some(Keeper::taken_up()[1]));
                        window::set_visible(false);
                    });
                    when_gone(1, || {
                        assert!(with_window_handles(|_| ()).is_err());
                        window::set_visible(true);
                    });
                    when_kept(3, || {
                        assert_eq!(lent(), Some(Keeper::taken_up()[2]));
                        window::quit();
                    });
                    content()
                });
            });
            assert_eq!(about(&heard, 1), in_order(1));
            assert_eq!(about(&heard, 2), in_order(2));
        },
    );
}

#[test]
fn a_cover_goes_after_who_keeps_its_handle_when_the_app_unlocks() {
    sealed(
        "a_cover_goes_after_who_keeps_its_handle_when_the_app_unlocks",
        || {
            let heard = run(2, || {
                lock::lock(|_| content()).expect("the compositor has a lock");
                when_covered(2, || lock::unlock().expect("the session is locked"));
                when_gone(1, window::quit);
            });
            assert_eq!(about(&heard, 1), in_order(1));
        },
    );
}

#[test]
fn a_cover_goes_after_who_keeps_its_handle_when_the_compositor_ends_the_lock() {
    sealed(
        "a_cover_goes_after_who_keeps_its_handle_when_the_compositor_ends_the_lock",
        || {
            let heard = run(3, || {
                lock::lock(|_| content()).expect("the compositor has a lock");
                when_covered(2, || {
                    open(layer(ENDS_LOCK));
                });
                when_gone(1, || {
                    assert_eq!(lock::state(), LockState::Ended);
                    window::quit();
                });
            });
            assert_eq!(about(&heard, 1), in_order(1));
        },
    );
}

#[test]
fn a_menu_goes_after_who_keeps_its_handle_when_another_one_opens() {
    sealed(
        "a_menu_goes_after_who_keeps_its_handle_when_another_one_opens",
        || {
            let heard = run(3, || {
                open(popup(true));
                when_kept(2, || {
                    open(popup(true));
                });
                when_kept(3, window::quit);
            });
            assert_eq!(about(&heard, 1), in_order(1));
        },
    );
}

#[test]
fn a_popup_that_goes_with_its_parent_leaves_the_kept_handle_good() {
    sealed(
        "a_popup_that_goes_with_its_parent_leaves_the_kept_handle_good",
        || {
            let heard = run(3, || {
                let parent = window::open(layer("parent"), || {
                    open(popup(false));
                    content()
                });
                when_kept(3, move || parent.close());
                when_gone(2, window::quit);
            });
            let [Heard::RoleGone(2), Heard::Kept(2), Heard::Gone(2)] = about(&heard, 2)[..] else {
                panic!("{heard:?}");
            };
        },
    );
}

#[test]
fn a_panic_leaves_the_handle_good_for_who_keeps_it() {
    sealed("a_panic_leaves_the_handle_good_for_who_keeps_it", || {
        let heard = run(1, || when_kept(1, || panic!("on purpose")));
        assert_eq!(heard.first(), Some(&Heard::Kept(0)));
    });
}
