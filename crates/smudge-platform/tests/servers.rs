//! Windows on real, headless window systems.
//!
//! This is a test program without the standard test runner, because the
//! event loop of a window needs the main thread: the program starts itself
//! again as the client it watches. A check whose server is not installed is
//! skipped with the reason, and fails when `SMUDGE_REQUIRE_SERVERS` is `1`.
//! A build for one window system leaves out the checks of the other one.
//! `tests/support/labwc.sh` unpacks the compositor, whose path goes into
//! `SMUDGE_LABWC`, and `tests/support/mutter.sh` a second one of another
//! family, whose path goes into `SMUDGE_MUTTER`.

#![allow(clippy::print_stdout, reason = "the results are the output")]

#[cfg(target_os = "linux")]
#[path = "support/activation.rs"]
mod activation;
#[cfg(target_os = "linux")]
#[path = "support/blur.rs"]
mod blur;
#[cfg(target_os = "linux")]
#[path = "support/data.rs"]
mod data;
#[cfg(target_os = "linux")]
#[path = "support/drags.rs"]
mod drags;
#[cfg(target_os = "linux")]
#[path = "support/first_windows.rs"]
mod first_windows;
#[cfg(target_os = "linux")]
#[path = "support/gpu.rs"]
mod gpu;
#[cfg(target_os = "linux")]
#[path = "support/hiding.rs"]
mod hiding;
#[cfg(target_os = "linux")]
#[path = "support/input_methods.rs"]
mod input_methods;
#[cfg(target_os = "linux")]
#[path = "support/instances.rs"]
mod instances;
#[cfg(target_os = "linux")]
#[path = "support/keys.rs"]
mod keys;
#[cfg(target_os = "linux")]
#[path = "support/layers.rs"]
mod layers;
#[cfg(target_os = "linux")]
#[path = "support/locks.rs"]
mod locks;
#[cfg(target_os = "linux")]
#[path = "support/own.rs"]
mod own;
#[cfg(target_os = "linux")]
#[path = "support/pens.rs"]
mod pens;
#[cfg(target_os = "linux")]
#[path = "support/pointer_locks.rs"]
mod pointer_locks;
#[cfg(target_os = "linux")]
#[path = "support/popups.rs"]
mod popups;
#[cfg(target_os = "linux")]
#[path = "support/primary.rs"]
mod primary;
#[cfg(all(target_os = "linux", feature = "a11y"))]
#[path = "support/readers.rs"]
mod readers;
#[cfg(target_os = "linux")]
#[path = "support/scripted.rs"]
mod scripted;
#[cfg(target_os = "linux")]
#[path = "support/server.rs"]
mod server;
#[cfg(target_os = "linux")]
#[path = "support/toplevels.rs"]
mod toplevels;
#[cfg(target_os = "linux")]
#[path = "support/touch.rs"]
mod touch;
#[cfg(all(target_os = "linux", not(feature = "wayland")))]
#[path = "support/no_wayland.rs"]
mod wayland;
#[cfg(target_os = "linux")]
#[path = "support/widgets.rs"]
mod widgets;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11.rs"]
mod x11;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11_exchange.rs"]
mod x11_exchange;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11_gpu.rs"]
mod x11_gpu;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11_ime.rs"]
mod x11_ime;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11_popups.rs"]
mod x11_popups;
#[cfg(all(target_os = "linux", feature = "x11"))]
#[path = "support/x11_windows.rs"]
mod x11_windows;
#[cfg(all(target_os = "linux", feature = "wayland"))]
use smudge_platform::wayland;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("skipped: these window systems run on Linux only");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Read;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::process::{Command, ExitCode};
    use std::rc::Rc;
    use std::sync::atomic::Ordering;
    use std::thread;
    use std::time::{Duration, Instant};

    use smudge_core::channel::channel;
    use smudge_core::element::IntoElement;
    use smudge_core::geometry::{Color, Size};
    use smudge_core::input::Handled;
    use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
    use smudge_core::style::{Align, px};
    use smudge_core::timer;
    use smudge_core::widget::panel;
    use smudge_core::window::{self, Capability, LayerAttributes, WindowAttributes};
    use smudge_platform::{RunUntil, WindowOptions, run_with};
    use smudge_text::label;
    use smudge_widgets::{button, column, row};

    #[cfg(feature = "a11y")]
    use crate::readers::{CHECKS as READERS, client as reader};
    use crate::server::{
        BACKEND, Client, NATIVE, ON_X11, Wayland, private, private_dir, required, wait_for,
    };

    #[cfg(feature = "x11")]
    use crate::x11::CHECKS as X11;
    #[cfg(feature = "x11")]
    use crate::x11_exchange::CHECKS as X11_EXCHANGE;
    #[cfg(feature = "x11")]
    use crate::x11_gpu::CHECKS as X11_GPU;
    #[cfg(feature = "x11")]
    use crate::x11_ime::CHECKS as X11_IME;
    #[cfg(feature = "x11")]
    use crate::x11_popups::CHECKS as X11_POPUPS;
    #[cfg(feature = "x11")]
    use crate::x11_windows::CHECKS as X11_WINDOWS;

    /// Runs the client `name`, if it is one for X11.
    #[cfg(feature = "x11")]
    fn on_x11(name: &str) -> Option<ExitCode> {
        crate::x11::client(name)
            .or_else(|| crate::x11_windows::client(name))
            .or_else(|| crate::x11_exchange::client(name))
    }

    /// The argument that makes this program a client.
    const CLIENT: &str = "--client";

    /// The title of the client's window.
    const TITLE: &str = "A window to look for";

    /// The title of the second window of a client that has two.
    const SECOND: &str = "A second window";

    /// What the later window system tests need of the compositor, all of it
    /// in one, so one version is pinned for all.
    const UNION: &[(&str, u32)] = &[
        ("xdg_wm_base", 6),
        ("wp_presentation", 1),
        ("wp_fractional_scale_manager_v1", 1),
        ("zxdg_decoration_manager_v1", 1),
        ("zwp_text_input_manager_v3", 1),
        ("xdg_activation_v1", 1),
        ("zxdg_exporter_v2", 1),
        ("wp_cursor_shape_manager_v1", 1),
        ("zwp_virtual_keyboard_manager_v1", 1),
        ("zwlr_virtual_pointer_manager_v1", 1),
        ("zwlr_layer_shell_v1", 4),
        ("ext_session_lock_manager_v1", 1),
        ("zwlr_foreign_toplevel_manager_v1", 1),
    ];

    /// A check, which returns why it could not run.
    pub(crate) type Check = fn() -> Result<(), String>;

    /// Without accessibility nobody reads a window.
    #[cfg(not(feature = "a11y"))]
    const READERS: &[(&str, Check)] = &[];

    /// Without X11 it has no server.
    #[cfg(not(feature = "x11"))]
    const X11: &[(&str, Check)] = &[];
    #[cfg(not(feature = "x11"))]
    const X11_IME: &[(&str, Check)] = &[];
    #[cfg(not(feature = "x11"))]
    const X11_WINDOWS: &[(&str, Check)] = &[];
    #[cfg(not(feature = "x11"))]
    const X11_EXCHANGE: &[(&str, Check)] = &[];
    #[cfg(not(feature = "x11"))]
    const X11_GPU: &[(&str, Check)] = &[];
    #[cfg(not(feature = "x11"))]
    const X11_POPUPS: &[(&str, Check)] = &[];

    #[cfg(not(feature = "x11"))]
    fn on_x11(_: &str) -> Option<ExitCode> {
        None
    }

    #[cfg(not(feature = "a11y"))]
    fn reader(_: &str) -> Option<ExitCode> {
        None
    }

    const CHECKS: &[(&str, Check)] = &[
        (
            "a_child_gets_no_descriptor_but_the_standard_ones",
            a_child_gets_no_descriptor_but_the_standard_ones,
        ),
        (
            "the_compositor_keeps_its_x_server_out_of_the_shared_directory",
            the_compositor_keeps_its_x_server_out_of_the_shared_directory,
        ),
        (
            "a_wayland_window_opens_presents_and_closes",
            a_wayland_window_opens_presents_and_closes,
        ),
        (
            "a_window_drops_the_zero_bytes_of_its_names",
            a_window_drops_the_zero_bytes_of_its_names,
        ),
        (
            "a_second_wayland_window_outlives_the_first",
            a_second_wayland_window_outlives_the_first,
        ),
        (
            "the_first_window_alone_uses_the_token_of_the_start",
            the_first_window_alone_uses_the_token_of_the_start,
        ),
        (
            "the_first_x11_window_uses_the_token_of_the_start",
            the_first_x11_window_uses_the_token_of_the_start,
        ),
        (
            "an_idle_wayland_window_sleeps",
            an_idle_wayland_window_sleeps,
        ),
        (
            "a_held_key_repeats_in_an_idle_wayland_window",
            a_held_key_repeats_in_an_idle_wayland_window,
        ),
        (
            "a_strip_beside_an_ordinary_window_is_refused",
            a_strip_beside_an_ordinary_window_is_refused,
        ),
        (
            "a_wayland_window_covers_the_monitor_it_asks_for",
            a_wayland_window_covers_the_monitor_it_asks_for,
        ),
        (
            "an_x11_window_opens_on_a_monitor_and_moves_to_another_one",
            an_x11_window_opens_on_a_monitor_and_moves_to_another_one,
        ),
        (
            "an_x11_app_ends_without_an_error_while_a_second_window_is_open",
            an_x11_app_ends_without_an_error_while_a_second_window_is_open,
        ),
        (
            "an_x11_window_without_winit_loads_no_library_of_the_window_system",
            an_x11_window_without_winit_loads_no_library_of_the_window_system,
        ),
        (
            "timers_go_on_while_an_animated_wayland_window_is_covered",
            timers_go_on_while_an_animated_wayland_window_is_covered,
        ),
    ];

    /// The checks of files about other things that start a client with an ordinary
    /// window. They run once more without the windowing library, as every check of
    /// [`CHECKS`] and of `hiding` does.
    const WITH_WINDOWS: &[&str] = &[
        "a_strip_docks_sleeps_and_takes_clicks",
        "the_same_keys_mean_the_same_in_a_strip_and_in_a_window",
        "an_overlay_takes_the_keyboard_and_closes_with_escape",
        "a_menu_of_a_panel_takes_the_keys_and_gives_them_back",
        "a_started_program_comes_to_the_front",
        "a_later_start_reaches_an_app_without_a_window",
        "a_dragged_wayland_window_content_reaches_another_program",
    ];

    /// Why a check says nothing about any backend.
    const NO_WINDOW: &str = "it opens no window";

    /// The checks with ordinary windows of the windowing library that do not run once
    /// more without it, each with the reason. Those about X11 are not in here.
    const NOT_NATIVE: &[(&str, &str)] = &[
        (
            "a_child_gets_no_descriptor_but_the_standard_ones",
            NO_WINDOW,
        ),
        (
            "the_compositor_keeps_its_x_server_out_of_the_shared_directory",
            NO_WINDOW,
        ),
        (
            "a_strip_beside_an_ordinary_window_is_refused",
            "the strip opens, as a_strip_opens_beside_an_ordinary_first_window checks",
        ),
        (
            "only_the_chosen_backend_asks_for_windows",
            "it starts an app on each backend",
        ),
        (
            "an_ordinary_first_window_leaves_the_app_a_connection_without_winit",
            "it starts an app on each backend",
        ),
        (
            "a_form_reads_the_same_on_both_backends",
            "it starts an app on each backend",
        ),
    ];

    /// The checks with ordinary windows that run once more on the X server beside the
    /// compositor, without the windowing library.
    const ON_NATIVE_X11: &[&str] = &[
        "a_wayland_window_opens_presents_and_closes",
        "a_window_drops_the_zero_bytes_of_its_names",
        "a_second_wayland_window_outlives_the_first",
        "an_idle_wayland_window_sleeps",
        "a_held_key_repeats_in_an_idle_wayland_window",
        "an_x11_app_ends_without_an_error_while_a_second_window_is_open",
        "an_x11_window_hides_and_comes_back_as_the_app_left_it",
        "an_x11_window_comes_back_maximized_and_over_the_screen",
        "an_x11_window_is_restored_before_the_window_manager_maximized_it",
        "a_first_x11_window_stays_hidden_until_it_is_shown",
        "a_hidden_x11_window_draws_nothing_and_its_timers_go_on",
        "a_hidden_x11_window_keeps_its_dialog_and_closes",
        "an_app_with_a_hidden_window_hears_of_a_new_monitor",
        "a_window_that_is_toggled_twice_is_maximized_no_more",
        "a_later_window_opens_maximized_and_hidden_when_its_build_asks",
        "an_x11_window_opens_on_a_monitor_and_moves_to_another_one",
        "the_first_x11_window_uses_the_token_of_the_start",
    ];

    /// Returns why the check `name` does not run without the windowing library, if
    /// it does not.
    fn not_native(name: &str) -> Option<&'static str> {
        if name.contains("x11") {
            return Some("it is about X11");
        }
        let found = NOT_NATIVE.iter().find(|(not, _)| *not == name);
        found.map(|(_, reason)| *reason)
    }

    /// Returns whether this build has what the check `name` is about: Wayland, or X11
    /// where the name says so, and the features for a screen reader and the GPU.
    fn is_built(name: &str) -> bool {
        let system = if name.contains("x11") {
            cfg!(feature = "x11")
        } else {
            cfg!(feature = "wayland") || NOT_NATIVE.contains(&(name, NO_WINDOW))
        };
        system
            && (cfg!(feature = "a11y") || !name.contains("screen_reader"))
            && (cfg!(feature = "gpu") || !name.contains("gpu"))
    }

    /// Runs every check, one after the other, and fails when one of them does. Names
    /// as the arguments pick the checks that contain one of them. Those with an ordinary
    /// window run once more with `native` before their name, and those that X11 can
    /// pass with `native-x11`.
    /// With [`CLIENT`] and a name as the arguments, the program is that client
    /// instead, which fails when its run does.
    pub(super) fn main() -> ExitCode {
        let mut names: Vec<_> = std::env::args().skip(1).collect();
        if names.first().is_some_and(|first| first == CLIENT) {
            return client(names.get(1).map_or("", String::as_str));
        }
        names.retain(|name| !name.starts_with('-'));
        let is_picked = |check: &str| {
            names.is_empty() || names.iter().any(|name| check.contains(name.as_str()))
        };
        let mut failed = 0;
        let checks = CHECKS
            .iter()
            .chain(crate::layers::CHECKS)
            .chain(crate::keys::CHECKS)
            .chain(crate::input_methods::CHECKS)
            .chain(crate::popups::CHECKS)
            .chain(crate::toplevels::CHECKS)
            .chain(crate::first_windows::CHECKS)
            .chain(crate::blur::CHECKS)
            .chain(crate::gpu::CHECKS)
            .chain(crate::hiding::CHECKS)
            .chain(crate::widgets::CHECKS)
            .chain(crate::activation::CHECKS)
            .chain(crate::instances::CHECKS)
            .chain(crate::data::CHECKS)
            .chain(crate::drags::CHECKS)
            .chain(crate::primary::CHECKS)
            .chain(crate::locks::CHECKS)
            .chain(crate::touch::CHECKS)
            .chain(crate::pens::CHECKS)
            .chain(crate::own::CHECKS)
            .chain(crate::pointer_locks::CHECKS)
            .chain(crate::server::mutter::CHECKS)
            .chain(READERS)
            .chain(X11)
            .chain(X11_WINDOWS)
            .chain(X11_EXCHANGE)
            .chain(X11_GPU)
            .chain(X11_IME)
            .chain(X11_POPUPS)
            .filter(|(name, _)| is_built(name));
        let mut count = 0;
        for (name, check) in checks.clone().filter(|(name, _)| is_picked(name)) {
            count += 1;
            failed += u32::from(!passes(name, check));
        }
        NATIVE.store(true, Ordering::Relaxed);
        let mut applies = true;
        for (name, check) in checks.clone() {
            let mut always = CHECKS.iter().chain(crate::hiding::CHECKS);
            let has_window = always.any(|(own, _)| own == name)
                || WITH_WINDOWS.contains(name)
                || NOT_NATIVE.iter().any(|(not, _)| not == name);
            let native = format!("native {name}");
            if !cfg!(feature = "wayland") || !has_window || !is_picked(&native) {
                continue;
            }
            if let Some(reason) = not_native(name) {
                println!("test {native} ... does not apply: {reason}");
                applies = false;
            } else {
                count += 1;
                failed += u32::from(!passes(&native, check));
            }
        }
        ON_X11.store(true, Ordering::Relaxed);
        for (name, check) in checks {
            let native = format!("native-x11 {name}");
            if cfg!(feature = "x11") && ON_NATIVE_X11.contains(name) && is_picked(&native) {
                count += 1;
                failed += u32::from(!passes(&native, check));
            }
        }
        println!("{count} checks, {failed} failed");
        if count == 0 && applies {
            println!("no check has a name with one of {names:?} in it");
        }
        ExitCode::from(u8::from(failed > 0))
    }

    /// Runs `check`, prints how it ended, and returns whether that is fine.
    fn passes(name: &str, check: &Check) -> bool {
        match catch_unwind(AssertUnwindSafe(check)) {
            Ok(Ok(())) => println!("test {name} ... ok"),
            Ok(Err(reason)) if !required() => println!("test {name} ... skipped: {reason}"),
            Ok(Err(reason)) => {
                println!("test {name} ... FAILED: {reason}");
                return false;
            }
            Err(_) => {
                println!("test {name} ... FAILED");
                return false;
            }
        }
        true
    }

    /// Returns this program as the client `name`.
    pub(crate) fn this(name: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().expect("the program has a path"));
        command.args([CLIENT, name]);
        command
    }

    /// A button that counts its presses, and the count.
    fn counter() -> impl IntoElement {
        let count = RwSignal::new(0_u32);
        let shown = count.clone();
        column()
            .padding(px(24.0))
            .gap(Size::new(0.0, 12.0))
            .align_items(Align::Center)
            .child(button("Count up").on_press(move || count.update(|count| *count += 1)))
            .child(label(move || format!("Clicked {} times", shown.get())))
    }

    /// Prints what each key does, and shows no change for it.
    fn key_log() -> impl IntoElement {
        panel()
            .width(px(100.0))
            .height(px(50.0))
            .on_key(|event| {
                println!("pressed {}, repeat {}", event.pressed, event.repeat);
                Handled::Yes
            })
            .autofocus()
    }

    /// Covers each monitor with a window, which prints where it is. The timer
    /// lets the run look, since a window can reach a monitor with no event.
    fn covers() -> impl IntoElement {
        let look = timer::every(Duration::from_millis(100), || {});
        Owner::on_cleanup(move || drop(look));
        assert!(!window::supports(Capability::OutputPlacement));
        for monitor in window::outputs() {
            let attributes = WindowAttributes::new().output(monitor.id).fullscreen(true);
            let _ = window::open(attributes, move || {
                RenderEffect::new(move || {
                    if let Some(on) = window::output() {
                        println!("{:?} on {:?}", monitor.name, on.name);
                    }
                });
                panel()
            });
        }
        panel()
    }

    /// Opens a window on the second monitor that moves to the first one a second
    /// after it is where it belongs, and prints the number of the monitor whose middle it is in.
    fn moves() -> impl IntoElement {
        assert!(window::supports(Capability::OutputPlacement));
        let monitors = window::outputs();
        let first = monitors[0].id;
        let attributes = WindowAttributes::new()
            .size(Size::new(200.0, 100.0))
            .output(monitors[1].id);
        let _ = window::open(attributes, move || {
            let mut moves = Some(move || window::set_output(first));
            RenderEffect::new(move || {
                let (Some(on), Some(at)) = (window::output(), window::position()) else {
                    return;
                };
                let left = on.position.x + (on.size.width - 200.0) / 2.0;
                let top = on.position.y + (on.size.height - 100.0) / 2.0;
                if (at.x - left).abs() < 2.0 && (at.y - top).abs() < 40.0 {
                    let number = monitors.iter().position(|one| one.id == on.id);
                    println!("in the middle of {number:?}");
                    if let Some(moves) = moves.take() {
                        timer::after(Duration::from_secs(1), moves);
                    }
                }
            });
            panel()
        });
        panel()
    }

    /// Asks for a surface of a desktop shell with every press, and prints what
    /// becomes of it.
    fn shell_beside() -> impl IntoElement {
        button("A strip").on_press(|| {
            let strip = WindowAttributes::new().layer(LayerAttributes::new());
            println!("{:?}", window::open(strip, panel).state());
        })
    }

    /// Runs as a client until the test closes the input.
    fn client(name: &str) -> ExitCode {
        if name == "wait" {
            println!("ready");
            let _ = std::io::stdin().read(&mut [0]);
            return ExitCode::SUCCESS;
        }
        let shell = || {
            let ended = crate::layers::client(name).or_else(|| crate::keys::client(name));
            ended
                .or_else(|| crate::input_methods::client(name))
                .or_else(|| crate::popups::client(name))
                .or_else(|| crate::toplevels::client(name))
                .or_else(|| crate::blur::client(name))
                .or_else(|| crate::widgets::client(name))
                .or_else(|| crate::activation::client(name))
                .or_else(|| crate::instances::client(name))
                .or_else(|| crate::data::client(name))
                .or_else(|| crate::drags::client(name))
                .or_else(|| crate::locks::client(name))
                .or_else(|| crate::touch::client(name))
                .or_else(|| crate::pens::client(name))
                .or_else(|| crate::own::client(name))
                .or_else(|| crate::pointer_locks::client(name))
                .or_else(|| reader(name))
                .or_else(|| on_x11(name))
        };
        if let Some(ended) = shell() {
            return ended;
        }
        let options = WindowOptions {
            window: WindowAttributes::new()
                .title(TITLE)
                .size(Size::new(200.0, 100.0)),
            on_frame: Some(Rc::new(|_, _| println!("presented"))),
            ..WindowOptions::default()
        };
        if name == "names" {
            return names(options);
        }
        if name == "windows" {
            return two_windows(options);
        }
        if name == "animates-window" || name == "animates-and-hides" {
            return animates(name == "animates-and-hides");
        }
        let fullscreen = name == "covers";
        let options = WindowOptions {
            window: options.window.fullscreen(fullscreen),
            ..options
        };
        let name = name.to_owned();
        let build = move || match name.as_str() {
            "keys" => key_log().into_any(),
            "monitors" => covers().into_any(),
            "moves" => moves().into_any(),
            "shell" => shell_beside().into_any(),
            _ => counter().into_any(),
        };
        let ended = run_with(options, build, |_| {
            let close = channel(|()| window::close());
            thread::spawn(move || {
                let _ = std::io::stdin().read(&mut [0]);
                let _ = close.send(());
            });
        });
        println!("{ended:?}");
        ExitCode::from(u8::from(ended.is_err()))
    }

    /// Moves a box in every frame, and prints every 100 milliseconds how many
    /// frames came since the last time. One that `hides` does so between the 10th
    /// and the 30th time.
    fn animates(hides: bool) -> ExitCode {
        let left = RwSignal::new(0.0);
        let shown = left.clone();
        let build = move || {
            row()
                .child(panel().width(move || px(shown.get())))
                .child(panel().size(Size::new(20.0, 20.0)).background(Color::BLACK))
        };
        let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
        let ended = run_with(attributes, build, move |app| {
            let frames = Rc::new(Cell::new(0));
            let drawn = Rc::clone(&frames);
            app.set_tick(move |_| {
                drawn.set(drawn.get() + 1);
                left.update(|left| *left = (*left + 1.0) % 100.0);
            });
            let mut count = 0;
            timer::every(Duration::from_millis(100), move || {
                count += 1;
                println!("{count} {}", frames.replace(0));
                if hides && (count == 10 || count == 30) {
                    window::set_visible(count == 30);
                }
            })
            .detach();
        });
        ExitCode::from(u8::from(ended.is_err()))
    }

    /// Hands every line of the input to `heard`, on the thread of the app.
    fn hear(heard: impl FnMut(String) + 'static) {
        let heard = channel(heard);
        thread::spawn(move || {
            let mut lines = std::io::stdin().lines().map_while(Result::ok);
            lines.all(|line| heard.send(line).is_ok())
        });
    }

    /// Shows a window whose names have zero bytes. It gets another title on the line
    /// `rename`, and closes on an empty one.
    fn names(options: WindowOptions) -> ExitCode {
        let title = |title: &str| format!("\0{title}\0");
        let options = WindowOptions {
            window: options
                .window
                .title(title(TITLE))
                .app_id("dev.smudge\0.names"),
            ..options
        };
        let ended = run_with(options, counter, move |_| {
            hear(move |line| match &*line {
                "rename" => window::set_title(title(SECOND)),
                _ => window::close(),
            });
        });
        println!("{ended:?}");
        ExitCode::from(u8::from(ended.is_err()))
    }

    /// Opens a second window on the line `open`, closes the first one on `close`, and
    /// both on an empty line.
    fn two_windows(options: WindowOptions) -> ExitCode {
        let options = WindowOptions {
            run_until: RunUntil::LastWindowCloses,
            ..options
        };
        let ended = run_with(options, counter, |_| {
            let mut second = None;
            let mut is_open = true;
            hear(move |line| {
                if line == "open" {
                    let attributes = WindowAttributes::new()
                        .title(SECOND)
                        .size(Size::new(200.0, 100.0));
                    second = Some(window::open(attributes, counter));
                    return;
                }
                if std::mem::take(&mut is_open) {
                    window::close();
                }
                if let Some(second) = second.take_if(|_| line.is_empty()) {
                    second.close();
                }
            });
        });
        println!("{ended:?}");
        ExitCode::from(u8::from(ended.is_err()))
    }

    fn a_child_gets_no_descriptor_but_the_standard_ones() -> Result<(), String> {
        let dir = private_dir("descriptors");
        let left_open = fs::File::open("/dev/null").expect("the system has it");
        rustix::io::fcntl_setfd(&left_open, rustix::io::FdFlags::empty())
            .expect("the descriptor is open");
        let child = Client::start(private(&this("wait"), &dir));
        assert_eq!(child.line().as_deref(), Some("ready"));
        let open = fs::read_dir(format!("/proc/{}/fd", child.id())).expect("the child runs");
        let mut open: Vec<_> = open
            .map(|entry| entry.expect("the child runs").file_name())
            .collect();
        open.sort();
        assert_eq!(open, ["0", "1", "2"]);
        assert!(child.finish());
        Ok(())
    }

    fn the_compositor_keeps_its_x_server_out_of_the_shared_directory() -> Result<(), String> {
        let session = Wayland::start("shared", UNION)?;
        let sockets = fs::read_dir(session.temporary().join(".X11-unix"));
        let sockets =
            sockets.map_err(|error| format!("the compositor has no X server: {error}"))?;
        assert_eq!(sockets.count(), 1);
        Ok(())
    }

    fn a_wayland_window_opens_presents_and_closes() -> Result<(), String> {
        let session = Wayland::start("window", UNION)?;
        assert_eq!(session.titles(), Vec::<String>::new());
        let client = Client::start(session.client(&this("window")));
        assert_eq!(client.line().as_deref(), Some("presented"));
        let shown = wait_for(|| Some(session.titles()).filter(|titles| !titles.is_empty()));
        assert_eq!(shown, Some(vec![String::from(TITLE)]));
        assert!(client.finish(), "the client ended with an error");
        let gone = wait_for(|| session.titles().is_empty().then_some(()));
        assert!(gone.is_some(), "the window is still there");
        Ok(())
    }

    fn a_window_drops_the_zero_bytes_of_its_names() -> Result<(), String> {
        let session = Wayland::start("names", UNION)?;
        let mut client = Client::start(session.client(&this("names")));
        for title in [TITLE, SECOND] {
            let shown = || (session.titles() == [title]).then_some(());
            assert!(wait_for(shown).is_some(), "no window called {title}");
            client.say("rename");
        }
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn a_second_wayland_window_outlives_the_first() -> Result<(), String> {
        let session = Wayland::start("windows", UNION)?;
        let mut client = Client::start(session.client(&this("windows")));
        let shows = |expected: &[&str]| {
            let mut last = Vec::new();
            let shown = wait_for(|| {
                last = session.titles();
                last.sort();
                (last == expected).then_some(())
            });
            assert!(shown.is_some(), "{last:?} instead of {expected:?}");
        };
        shows(&[TITLE]);
        client.say("open");
        shows(&[SECOND, TITLE]);
        client.say("close");
        shows(&[SECOND]);
        assert!(client.finish(), "the client ended with an error");
        shows(&[]);
        Ok(())
    }

    fn the_first_window_alone_uses_the_token_of_the_start() -> Result<(), String> {
        let session = Wayland::start("started", UNION)?;
        let requests = session.write("requests", b"");
        let file = fs::File::create(&requests).expect("the directory is writable");
        let mut command = session.client(&this("windows"));
        command
            .env("XDG_ACTIVATION_TOKEN", "a start")
            .env("WAYLAND_DEBUG", "1")
            .stderr(file);
        let mut client = Client::start(command);
        for count in [1, 2] {
            let shown = wait_for(|| (session.titles().len() == count).then_some(()));
            assert!(shown.is_some(), "a window is missing");
            if count == 1 {
                client.say("open");
            }
        }
        assert!(client.finish(), "the client ended with an error");
        let requests = fs::read_to_string(&requests).expect("the client writes it");
        let used = requests.lines().filter(|line| line.contains(".activate("));
        let used: Vec<_> = used.collect();
        assert!(
            matches!(used[..], [one] if one.contains("\"a start\"")),
            "{used:#?}"
        );
        Ok(())
    }

    fn the_first_x11_window_uses_the_token_of_the_start() -> Result<(), String> {
        let session = Wayland::start("started-x11", UNION)?;
        let mut command = session.x11_client(&this("window"))?;
        command.env("DESKTOP_STARTUP_ID", "a start");
        let client = Client::start(command);
        assert_eq!(client.line().as_deref(), Some("presented"));
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    /// Returns how often each thread of `process` went to sleep, by its number and
    /// its name.
    fn sleeps(process: &str) -> BTreeMap<String, u64> {
        let tasks = fs::read_dir(format!("{process}/task")).expect("the client runs");
        let each = tasks.flatten().filter_map(|task| {
            let name = fs::read_to_string(task.path().join("comm")).ok()?;
            let status = fs::read_to_string(task.path().join("status")).ok()?;
            let mut lines = status.lines();
            let count = lines.find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))?;
            let thread = format!("{} {}", task.file_name().display(), name.trim());
            Some((thread, count.trim().parse().ok()?))
        });
        each.collect()
    }

    fn an_idle_wayland_window_sleeps() -> Result<(), String> {
        let session = Wayland::start("idle", UNION)?;
        let client = Client::start(session.client(&this("window")));
        assert_eq!(client.line().as_deref(), Some("presented"));
        thread::sleep(Duration::from_secs(1));
        let process = format!("/proc/{}", client.id());
        let (before, started) = (busy_ticks(&process), Instant::now());
        let slept = sleeps(&process);
        thread::sleep(Duration::from_secs(10));
        let ticks = busy_ticks(&process) - before;
        let share = ticks as f64 / started.elapsed().as_secs_f64();
        println!("idle for ten seconds: {ticks} ticks, {share:.2} percent of a processor");
        assert!(share < 1.0);
        for (thread, count) in sleeps(&process) {
            let woke = count - slept.get(&thread).copied().unwrap_or(0);
            assert!(woke < 10, "{thread} woke {woke} times");
        }
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn a_held_key_repeats_in_an_idle_wayland_window() -> Result<(), String> {
        const A: u32 = 30;
        let session = Wayland::start("keys", UNION)?;
        let client = Client::start(session.client(&this("keys")));
        let next = || client.until(|line| line != "presented").1;
        let shown = wait_for(|| session.titles().first().cloned());
        assert_eq!(shown.as_deref(), Some(TITLE));
        session.key(A, true);
        assert_eq!(next().as_deref(), Some("pressed true, repeat false"));
        for _ in 0..5 {
            assert_eq!(next().as_deref(), Some("pressed true, repeat true"));
        }
        session.key(A, false);
        let ended = |line: &str| line != "presented" && !line.ends_with("repeat true");
        let (_, released) = client.until(ended);
        assert_eq!(released.as_deref(), Some("pressed false, repeat false"));
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn a_strip_beside_an_ordinary_window_is_refused() -> Result<(), String> {
        const SPACE: u32 = 57;
        const TAB: u32 = 15;
        let session = Wayland::start("shell", UNION)?;
        let client = Client::start(session.client(&this("shell")));
        let shown = wait_for(|| session.titles().first().cloned());
        assert_eq!(shown.as_deref(), Some(TITLE));
        let press = |key| [true, false].map(|down| session.key(key, down));
        press(TAB);
        let next = || client.until(|line| line != "presented").1;
        for _ in 0..2 {
            press(SPACE);
            let said = next();
            assert_eq!(said.as_deref(), Some("Failed(Unsupported(LayerShell))"));
        }
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn a_wayland_window_covers_the_monitor_it_asks_for() -> Result<(), String> {
        let session = Wayland::start("monitors", UNION)?;
        let client = Client::start(session.client(&this("monitors")));
        let mut places = BTreeMap::new();
        let (_, settled) = client.until(|line| {
            if let Some((wanted, on)) = line.split_once(" on ") {
                places.insert(wanted.to_owned(), on.to_owned());
            }
            places.len() == 2 && places.iter().all(|(wanted, on)| wanted == on)
        });
        assert!(
            settled.is_some(),
            "a window stays on another monitor: {places:?}"
        );
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn an_x11_window_opens_on_a_monitor_and_moves_to_another_one() -> Result<(), String> {
        let session = Wayland::start("moves", UNION)?;
        let client = Client::start(session.x11_client(&this("moves"))?);
        let mut before = "";
        for wanted in ["in the middle of Some(1)", "in the middle of Some(0)"] {
            let other = |line: &str| line.starts_with("in the middle") && line != before;
            let (_, first) = client.until(other);
            assert_eq!(first.as_deref(), Some(wanted));
            before = wanted;
        }
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn an_x11_window_without_winit_loads_no_library_of_the_window_system() -> Result<(), String> {
        let session = Wayland::start("libraries", UNION)?;
        let mut command = session.x11_client(&this("window"))?;
        command.env(BACKEND, "native");
        let client = Client::start(command);
        assert_eq!(client.line().as_deref(), Some("presented"));
        let maps = fs::read_to_string(format!("/proc/{}/maps", client.id()));
        let maps = maps.expect("the client runs");
        let loaded = ["libX", "libxcb", "libxkbcommon", "libwayland"];
        let loaded: Vec<_> = maps
            .lines()
            .filter(|line| loaded.iter().any(|library| line.contains(library)))
            .collect();
        assert!(loaded.is_empty(), "{loaded:#?}");
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn an_x11_app_ends_without_an_error_while_a_second_window_is_open() -> Result<(), String> {
        let session = Wayland::start("ends", UNION)?;
        let mut client = Client::start(session.x11_client(&this("first"))?);
        client.say("open dialog plain");
        let both = wait_for(|| (session.titles().len() == 2).then_some(()));
        assert!(both.is_some(), "a window is missing");
        client.say("close plain");
        assert!(client.finish(), "the client ended with an error");
        Ok(())
    }

    fn timers_go_on_while_an_animated_wayland_window_is_covered() -> Result<(), String> {
        let session = Wayland::start("covered", UNION)?;
        let client = Client::start(session.client(&this("animates-window")));
        let mut last = 0;
        let mut frames = || {
            let line = client.line().expect("the timer runs");
            let (count, frames) = line.split_once(' ').expect("two numbers");
            last += 1;
            assert_eq!(count, last.to_string(), "each once");
            frames.parse::<u32>().expect("a number of frames")
        };
        let until = |frames: &mut dyn FnMut() -> u32, wanted: fn(u32) -> bool| {
            assert!((0..100).any(|_| wanted(frames())), "it draws the same");
        };
        until(&mut frames, |frames| frames > 1);

        let cover = Client::start(session.client(&this("covers")));
        assert_eq!(cover.line().as_deref(), Some("presented"));
        until(&mut frames, |frames| frames == 0);
        let process = format!("/proc/{}", client.id());
        let (before, started) = (busy_ticks(&process), Instant::now());
        for _ in 0..20 {
            assert_eq!(frames(), 0, "it is covered");
        }
        let took = started.elapsed();
        assert!(took > Duration::from_millis(1500), "too often: {took:?}");
        let ticks = busy_ticks(&process) - before;
        assert!(ticks < 20, "it does not sleep: {ticks} ticks in {took:?}");

        assert!(cover.finish(), "the client ended with an error");
        until(&mut frames, |frames| frames > 1);
        Ok(())
    }

    /// Returns the processor time of `process` in ticks, of which Linux
    /// counts a hundred in a second.
    pub(crate) fn busy_ticks(process: &str) -> u64 {
        let stat = fs::read_to_string(format!("{process}/stat")).expect("the client runs");
        let (_, fields) = stat.rsplit_once(')').expect("the name is in brackets");
        fields
            .split_whitespace()
            .skip(11)
            .take(2)
            .map(|ticks| ticks.parse::<u64>().expect("the times are numbers"))
            .sum()
    }
}
