//! Later starts of an app that runs, with a window and without one.

use std::cell::RefCell;
use std::ffi::OsString;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::wayland;
use smudge_core::app::{Activation, on_activate};
use smudge_core::element::Element;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, WindowAttributes, WindowHandle};
use smudge_platform::{
    Instance, RendererChoice, RunUntil, WindowOptions, run_with, single_instance,
};

use crate::layers::{PLAIN, exit, hidden, listen_for, offer, settle, shown, strip};
use crate::linux::{Check, this};
use crate::scripted::Scripted;
use crate::server::{BACKEND, Client, Wayland, wait_for};
use crate::toplevels::fronts;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_later_start_toggles_the_strip_of_a_launcher",
        a_later_start_toggles_the_strip_of_a_launcher,
    ),
    (
        "a_later_start_brings_the_window_to_the_front",
        a_later_start_brings_the_window_to_the_front,
    ),
    (
        "a_handed_token_without_a_window_to_use_it_goes_nowhere",
        a_handed_token_without_a_window_to_use_it_goes_nowhere,
    ),
    (
        "a_later_start_reaches_an_app_without_a_window",
        a_later_start_reaches_an_app_without_a_window,
    ),
];

/// Starts the app on `compositor`, and waits until it hears of its own start.
fn first(compositor: &Scripted, name: &str) -> Client {
    let mut command = compositor.client(&this(name));
    command.env(BACKEND, "native");
    command.env("XDG_ACTIVATION_TOKEN", "of the first");
    let client = Client::start(command);
    assert_eq!(client.line().as_deref(), Some("[] None"));
    client
}

/// Starts the app once more to do `deed`, and waits until the first one, which is
/// `client`, heard of it.
fn again(compositor: &Scripted, client: &Client, name: &str, deed: &str, token: &str) {
    let mut command = compositor.client(&this(name));
    command.arg(deed).env("XDG_ACTIVATION_TOKEN", token);
    let began = Instant::now();
    let later = Client::start(command);
    assert_eq!(later.line().as_deref(), Some("forwarded"));
    assert!(later.finish());
    let heard = format!("[{deed:?}] Some({token:?})");
    assert_eq!(client.line(), Some(heard));
    let took = began.elapsed();
    assert!(took < Duration::from_secs(1), "it took {took:?}");
}

fn a_later_start_toggles_the_strip_of_a_launcher() -> Result<(), String> {
    let compositor = Scripted::start("toggles", offer(&[PLAIN]));
    let client = first(&compositor, "resident-strip");
    let strips = |wanted: usize| {
        compositor.wait("another number of strips", move |desk| {
            let shown = desk.open().filter(|one| one.picture.is_some());
            (shown.count() == wanted).then_some(())
        });
    };
    for turn in 0..3 {
        strips(0);
        again(&compositor, &client, "resident-strip", "toggle", "of a key");
        strips(1);
        shown(&compositor, turn);
        again(&compositor, &client, "resident-strip", "toggle", "of a key");
    }
    strips(0);
    assert_eq!(fronts(&compositor), [], "a strip has no use for a token");
    assert!(client.finish());
    Ok(())
}

fn a_later_start_brings_the_window_to_the_front() -> Result<(), String> {
    let compositor = Scripted::start("to-front", offer(&[PLAIN]));
    let mut client = first(&compositor, "resident-window");
    shown(&compositor, 0);
    let front = |token: &str, at: usize| (String::from(token), Some(at));
    let mut wanted = vec![front("of the first", 0)];
    assert_eq!(fronts(&compositor), wanted);

    let mut heard = |deed: &str, token: &str, at: Option<usize>| {
        again(&compositor, &client, "resident-window", deed, token);
        if let Some(at) = at {
            shown(&compositor, at);
        }
        settle(&compositor, &mut client);
        wanted.extend(at.map(|at| front(token, at)));
        assert_eq!(fronts(&compositor), wanted, "{deed}");
    };
    heard("front", "of a menu", Some(0));
    heard("other", "of another menu", None);
    heard("hide", "of a hidden one", None);
    heard("front", "of nothing", None);
    heard("show", "of a key", Some(1));
    heard("open", "of a dialog", Some(2));
    assert!(client.finish());
    Ok(())
}

fn a_handed_token_without_a_window_to_use_it_goes_nowhere() -> Result<(), String> {
    let mut offer = offer(&[PLAIN]);
    offer.tokens = false;
    let compositor = Scripted::start("no-front", offer);
    let mut client = first(&compositor, "resident-window");
    shown(&compositor, 0);
    again(
        &compositor,
        &client,
        "resident-window",
        "front",
        "of a menu",
    );
    settle(&compositor, &mut client);
    assert!(client.finish());

    let compositor = Scripted::start("bad-tokens", crate::layers::offer(&[PLAIN]));
    let mut client = first(&compositor, "resident-window");
    shown(&compositor, 0);
    for deed in ["long", "empty"] {
        again(&compositor, &client, "resident-window", deed, "of a menu");
        settle(&compositor, &mut client);
    }
    assert_eq!(fronts(&compositor).len(), 1, "only the one of the start");
    again(
        &compositor,
        &client,
        "resident-window",
        "zeros",
        "of a menu",
    );
    settle(&compositor, &mut client);
    let last = fronts(&compositor).pop();
    assert_eq!(last, Some((String::from("of a menu"), Some(0))));
    assert!(client.finish());
    Ok(())
}

fn a_later_start_reaches_an_app_without_a_window() -> Result<(), String> {
    let session = Wayland::start("resident", &[("xdg_wm_base", 1)])?;
    let client = Client::start(session.client(&this("resident-hidden")));
    assert_eq!(client.line().as_deref(), Some("[] None"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(session.titles(), Vec::<String>::new());
    let later = |deed: &str, titles: &[&str]| {
        let mut command = session.client(&this("resident-hidden"));
        let began = Instant::now();
        command.arg(deed);
        let later = Client::start(command);
        assert_eq!(later.line().as_deref(), Some("forwarded"));
        assert!(began.elapsed() < Duration::from_secs(1));
        assert_eq!(client.line(), Some(format!("[{deed:?}] None")));
        let there = wait_for(|| (session.titles() == titles).then_some(()));
        assert!(there.is_some(), "{:?} after {deed}", session.titles());
    };
    later("show", &["Resident"]);
    later("hide", &[]);
    later("show", &["Resident"]);
    assert!(client.finish());
    Ok(())
}

thread_local! {
    /// The strip or the dialog, while it is open.
    static OPEN: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
}

/// Does what a start asks for.
fn follow(own: &WindowHandle, start: &Activation) {
    let deed = start.args.first().and_then(|one| one.to_str());
    let token = start.token.as_deref().unwrap_or_default();
    match deed {
        Some("toggle") => match OPEN.take() {
            Some(open) => open.close(),
            None => OPEN.set(Some(window::open(strip(), panel))),
        },
        Some("front") => wayland::focus_with(own, token),
        Some("long") => wayland::focus_with(own, &"x".repeat(5000)),
        Some("empty") => wayland::focus_with(own, ""),
        Some("zeros") => wayland::focus_with(own, &format!("\0{token}\0")),
        Some("hide") => window::set_visible(false),
        Some("show") => {
            window::set_visible(true);
            if !token.is_empty() {
                wayland::focus_with(own, token);
            }
        }
        Some("open") => {
            let dialog = window::open(WindowAttributes::new(), panel);
            wayland::focus_with(&dialog, token);
            OPEN.set(Some(dialog));
        }
        _ => {}
    }
}

/// Says and does what each start asks for.
fn resident() -> Element<Panel> {
    let own = window::current_handle().expect("the app has a window");
    on_activate(move |start| {
        println!("{:?} {:?}", start.args, start.token);
        follow(&own, &start);
    });
    panel()
}

/// Runs the client `name`, if it is one of this file.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    let options = match name {
        "resident-strip" => hidden(RendererChoice::Cpu),
        "resident-window" | "resident-hidden" => WindowOptions {
            window: WindowAttributes::new()
                .title("Resident")
                .visible(name == "resident-window"),
            run_until: RunUntil::Quit,
            renderer: RendererChoice::Cpu,
            ..WindowOptions::default()
        },
        _ => return None,
    };
    let args: Vec<OsString> = std::env::args_os().skip(3).collect();
    let app_id = name.replace("resident-", "a.");
    match single_instance(&app_id, args) {
        Ok(Instance::Primary(_guard)) => Some(exit(run_with(options, resident, |_| {
            listen_for(|_| false);
        }))),
        Ok(Instance::Forwarded) => {
            println!("forwarded");
            Some(ExitCode::SUCCESS)
        }
        Err(error) => {
            println!("{error}");
            Some(ExitCode::FAILURE)
        }
    }
}
