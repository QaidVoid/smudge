//! Ordinary windows that hide and come back.

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use wayland_server::protocol::wl_pointer::ButtonState;

use crate::data::{FILES, compositor, pipe};
use crate::keys::skip_to;
use crate::layers::{WIDE, enter, press, settle, start_with};
use crate::linux::{Check, this};
use crate::scripted::Scripted;
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};
use crate::toplevels::{fronts, still, typed};

/// A window system that an ordinary app can run on.
#[derive(Clone, Copy, PartialEq)]
enum On {
    X11,
    Wayland,
}

impl On {
    /// Starts the client `name` in `session`.
    fn start(self, session: &Wayland, name: &str) -> Result<Client, String> {
        Ok(Client::start(match self {
            On::X11 => session.x11_client(&this(name))?,
            On::Wayland => session.client(&this(name)),
        }))
    }

    /// Returns what the client says that its window can do.
    fn can(self) -> &'static str {
        match self {
            On::X11 => "plain can Maximize Minimize Fullscreen",
            On::Wayland => "plain can Maximize Minimize Fullscreen WindowMenu",
        }
    }
}

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_x11_window_hides_and_comes_back_as_the_app_left_it",
        || hides_and_comes_back(On::X11),
    ),
    (
        "an_x11_window_comes_back_maximized_and_over_the_screen",
        || comes_back_large(On::X11),
    ),
    (
        "an_x11_window_is_restored_before_the_window_manager_maximized_it",
        an_x11_window_is_restored_before_the_window_manager_maximized_it,
    ),
    ("a_first_x11_window_stays_hidden_until_it_is_shown", || {
        starts_hidden(On::X11)
    }),
    (
        "a_hidden_x11_window_draws_nothing_and_its_timers_go_on",
        || draws_nothing(On::X11),
    ),
    ("a_hidden_x11_window_keeps_its_dialog_and_closes", || {
        keeps_its_dialog(On::X11)
    }),
    (
        "a_wayland_window_hides_and_comes_back_as_the_app_left_it",
        || hides_and_comes_back(On::Wayland),
    ),
    (
        "a_wayland_window_comes_back_maximized_and_over_the_screen",
        || comes_back_large(On::Wayland),
    ),
    (
        "a_first_wayland_window_stays_hidden_until_it_is_shown",
        || starts_hidden(On::Wayland),
    ),
    (
        "a_hidden_wayland_window_draws_nothing_and_its_timers_go_on",
        || draws_nothing(On::Wayland),
    ),
    (
        "a_hidden_wayland_window_keeps_its_dialog_and_closes",
        || keeps_its_dialog(On::Wayland),
    ),
    (
        "a_wayland_window_that_hides_keeps_what_the_app_just_asked_of_it",
        a_wayland_window_that_hides_keeps_what_the_app_just_asked_of_it,
    ),
    (
        "a_later_window_opens_maximized_and_hidden_when_its_build_asks",
        a_later_window_opens_maximized_and_hidden_when_its_build_asks,
    ),
    (
        "a_window_that_is_toggled_twice_is_maximized_no_more",
        a_window_that_is_toggled_twice_is_maximized_no_more,
    ),
    (
        "an_app_with_a_hidden_window_hears_of_a_new_monitor",
        an_app_with_a_hidden_window_hears_of_a_new_monitor,
    ),
    (
        "a_late_drop_of_a_window_that_hid_leaves_the_next_drag_alone",
        a_late_drop_of_a_window_that_hid_leaves_the_next_drag_alone,
    ),
    (
        "a_wayland_window_hides_often_and_leaves_nothing_behind",
        a_wayland_window_hides_often_and_leaves_nothing_behind,
    ),
    (
        "a_wayland_window_lets_go_of_the_keys_while_it_hides",
        a_wayland_window_lets_go_of_the_keys_while_it_hides,
    ),
    (
        "a_wayland_window_lets_go_of_the_mouse_while_it_hides",
        a_wayland_window_lets_go_of_the_mouse_while_it_hides,
    ),
    (
        "a_wayland_window_comes_back_with_the_size_that_a_person_gave_it",
        a_wayland_window_comes_back_with_the_size_that_a_person_gave_it,
    ),
    (
        "a_wayland_window_takes_files_and_copies_after_it_hid",
        a_wayland_window_takes_files_and_copies_after_it_hid,
    ),
    (
        "a_wayland_window_that_hid_gets_no_files_of_an_earlier_drop",
        a_wayland_window_that_hid_gets_no_files_of_an_earlier_drop,
    ),
    (
        "the_token_of_the_start_waits_for_the_first_window_that_shows",
        the_token_of_the_start_waits_for_the_first_window_that_shows,
    ),
    (
        "a_wayland_window_comes_back_within_the_limits_that_the_app_set",
        a_wayland_window_comes_back_within_the_limits_that_the_app_set,
    ),
    (
        "a_wayland_window_opens_with_the_title_that_it_got_while_it_was_hidden",
        a_wayland_window_opens_with_the_title_that_it_got_while_it_was_hidden,
    ),
    (
        "a_wayland_window_that_the_gpu_draws_hides_and_comes_back",
        a_wayland_window_that_the_gpu_draws_hides_and_comes_back,
    ),
    (
        "a_window_stays_as_large_as_the_compositor_opens_it",
        a_window_stays_as_large_as_the_compositor_opens_it,
    ),
    ("a_screen_reader_follows_an_x11_window_that_hides", || {
        a_screen_reader_follows(On::X11)
    }),
    (
        "a_screen_reader_follows_a_wayland_window_that_hides",
        || a_screen_reader_follows(On::Wayland),
    ),
];

/// The colors of a window, first and after it was painted, as blue, green and red.
const BLUE: [u8; 3] = [255, 0, 0];
const RED: [u8; 3] = [0, 0, 255];

/// What the checks need of the compositor.
const NEEDS: &[(&str, u32)] = &[
    ("zwlr_foreign_toplevel_manager_v1", 1),
    ("zwlr_screencopy_manager_v1", 1),
];

/// Returns the edges of the part of the monitor on the left that has the `color`.
fn part(pictures: &[Picture], color: [u8; 3]) -> Option<[u32; 4]> {
    pictures[0].bounds(|pixel| pixel == color)
}

/// Waits until the monitor on the left shows `color` in a part of this extent, and
/// returns its edges.
///
/// It takes no picture before the compositor lists a window. A busy compositor can
/// hear of the first picture of an X11 window before it knows whose it is, and
/// some versions then never show the window.
#[track_caller]
fn sees(session: &Wayland, color: [u8; 3], extent: (u32, u32)) -> [u32; 4] {
    let listed = wait_for(|| (!session.titles().is_empty()).then_some(()));
    assert!(listed.is_some(), "the compositor lists no window");
    let mut last = None;
    let seen = wait_for(|| {
        last = part(&session.pictures(), color);
        last.filter(|[left, top, right, bottom]| (right - left, bottom - top) == extent)
    });
    assert!(seen.is_some(), "{last:?} has no extent of {extent:?}");
    seen.unwrap_or_default()
}

/// Waits until a maximized window fills the monitor on the left but for its title bar.
fn fills(session: &Wayland) {
    let listed = wait_for(|| (!session.titles().is_empty()).then_some(()));
    assert!(listed.is_some(), "the compositor lists no window");
    let large = |edges: &[u32; 4]| edges[2] - edges[0] == 1280 && edges[3] - edges[1] > 600;
    let seen = wait_for(|| part(&session.pictures(), BLUE).filter(large));
    assert!(seen.is_some(), "{:?}", part(&session.pictures(), BLUE));
}

/// Waits until the monitors change no more, and checks that a part of this extent is
/// blue then.
fn stays(session: &Wayland, extent: (u32, u32)) {
    sees(session, BLUE, extent);
    let last = part(&still(session), BLUE).expect("the window shows");
    let [left, top, right, bottom] = last;
    assert_eq!((right - left, bottom - top), extent, "at {last:?}");
}

/// Waits until the compositor lists the windows `titles`.
fn lists(session: &Wayland, titles: &[&str]) {
    let mut last = Vec::new();
    let listed = wait_for(|| {
        last = session.titles();
        last.sort();
        (last == titles).then_some(())
    });
    assert!(listed.is_some(), "{last:?} instead of {titles:?}");
}

/// Waits until the compositor lists the windows `plain` and `dialog` of the client,
/// which has built both.
///
/// It hides them and shows them again, one after the other, whenever that takes long.
/// The compositor hears of the first picture of an X11 window on one socket and whose
/// picture it is on another. Up to wlroots 0.20.2 it never shows a window whose picture
/// comes first, and never asks for another picture of it. That is likely while it is
/// busy with another new window.
pub(crate) fn lists_both(session: &Wayland, client: &mut Client) {
    let comes = |count: usize| {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            if session.titles() == vec!["Settings"; count] {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    };
    for _ in 0..20 {
        if comes(2) {
            return;
        }
        client.say("hide plain");
        client.say("hide dialog");
        lists(session, &[]);
        client.say("show plain");
        if comes(1) {
            client.say("show dialog");
        }
    }
    lists(session, &["Settings", "Settings"]);
}

/// Checks for a while that no monitor shows a window.
fn stays_away(session: &Wayland) {
    for _ in 0..30 {
        assert_eq!(session.titles(), Vec::<String>::new());
        let pictures = session.pictures();
        let shows = pictures
            .iter()
            .any(|one| one.bounds(|pixel| pixel == BLUE || pixel == RED).is_some());
        assert!(!shows, "it is on a monitor");
        thread::sleep(Duration::from_millis(50));
    }
}

fn hides_and_comes_back(on: On) -> Result<(), String> {
    let session = Wayland::start("hides", NEEDS)?;
    let mut client = on.start(&session, "first")?;
    let before = sees(&session, BLUE, (300, 200));
    client.say("hide plain");
    client.say("hide plain");
    lists(&session, &[]);
    client.say("paint plain");
    client.say("title plain Sound");
    client.say("size plain 330 230");
    stays_away(&session);
    client.say("show plain");
    client.say("show plain");
    lists(&session, &["Sound"]);
    let after = sees(&session, RED, (330, 230));
    if on == On::X11 {
        assert_eq!(after[..2], before[..2], "this compositor keeps the place");
    }
    assert_eq!(part(&still(&session), BLUE), None);

    client.say("hide plain");
    client.say("show plain");
    client.say("hide plain");
    lists(&session, &[]);
    stays_away(&session);
    client.say("show plain");
    sees(&session, RED, (330, 230));
    typed(&client, "plain focused true");
    session.key(30, true);
    session.key(30, false);
    typed(&client, "plain key 'a'");
    assert!(client.finish());
    Ok(())
}

fn comes_back_large(on: On) -> Result<(), String> {
    let session = Wayland::start("hides-large", NEEDS)?;
    let mut client = on.start(&session, "first")?;
    sees(&session, BLUE, (300, 200));
    client.say("cover plain true");
    sees(&session, BLUE, (1280, 720));
    client.say("hide plain");
    lists(&session, &[]);
    client.say("show plain");
    sees(&session, BLUE, (1280, 720));
    client.say("cover plain false");
    sees(&session, BLUE, (300, 200));

    client.say("hide plain");
    lists(&session, &[]);
    client.say("cover plain true");
    client.say("show plain");
    sees(&session, BLUE, (1280, 720));
    client.say("cover plain false");
    sees(&session, BLUE, (300, 200));

    for both in ["hide plain cover", "cover plain hide"] {
        client.say(both);
        lists(&session, &[]);
        client.say("show plain");
        sees(&session, BLUE, (1280, 720));
        client.say("cover plain false");
        sees(&session, BLUE, (300, 200));
    }
    for both in ["hide plain maximize", "maximize plain hide"] {
        client.say(both);
        lists(&session, &[]);
        client.say("show plain");
        fills(&session);
        client.say("maximize plain");
        sees(&session, BLUE, (300, 200));
    }
    client.say("maximize plain");
    fills(&session);
    client.say("hide plain");
    lists(&session, &[]);
    client.say("show plain maximize");
    stays(&session, (300, 200));
    client.say("hide plain");
    lists(&session, &[]);
    client.say("maximize plain");
    client.say("show plain");
    fills(&session);
    assert!(client.finish());

    for name in ["first-hides-covers", "first-covers-hides"] {
        let mut client = on.start(&session, name)?;
        typed(&client, on.can());
        stays_away(&session);
        client.say("show plain");
        sees(&session, BLUE, (1280, 720));
        client.say("cover plain false");
        sees(&session, BLUE, (300, 200));
        assert!(client.finish());
    }

    let mut client = on.start(&session, "first-maximized")?;
    typed(&client, "maximized is maximized");
    client.say("hide maximized");
    lists(&session, &[]);
    client.say("show maximized");
    lists(&session, &["Settings"]);
    fills(&session);
    client.say("maximize maximized");
    sees(&session, BLUE, (300, 200));
    assert!(client.finish());
    Ok(())
}

/// Sends `signal` to the compositor of `session`, whose X server goes on.
fn signal(session: &Wayland, signal: &str) {
    let config = session.temporary().with_file_name("compositor");
    let config = config.to_str().expect("a path of the test");
    let mut signalled = 0;
    for entry in fs::read_dir("/proc").expect("the list of processes") {
        let path = entry.expect("a process").path();
        let arguments = fs::read_to_string(path.join("cmdline")).unwrap_or_default();
        if arguments.split('\0').any(|argument| argument == config) {
            let process = path.file_name().expect("a number");
            let sent = Command::new("kill").arg(signal).arg(process).status();
            assert!(sent.expect("kill runs").success());
            signalled += 1;
        }
    }
    assert!(signalled > 0, "the compositor does not run");
}

fn an_x11_window_is_restored_before_the_window_manager_maximized_it() -> Result<(), String> {
    let session = Wayland::start("hides-early", NEEDS)?;
    let mut client = On::X11.start(&session, "first")?;
    sees(&session, BLUE, (300, 200));
    client.say("maximize plain");
    fills(&session);
    client.say("hide plain");
    lists(&session, &[]);
    signal(&session, "-STOP");
    client.say("show plain");
    client.say("later maximize plain");
    let (_, asked) = client.until(|line| line == "later");
    client.say("later title plain Sound");
    let (_, told) = client.until(|line| line == "later");
    signal(&session, "-CONT");
    assert!(asked.is_some() && told.is_some(), "the app goes on");
    lists(&session, &["Sound"]);
    stays(&session, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn starts_hidden(on: On) -> Result<(), String> {
    let session = Wayland::start("starts-hidden", NEEDS)?;
    for name in ["first-hidden-last", "first-hides"] {
        let mut client = on.start(&session, name)?;
        if name == "first-hidden-last" {
            typed(&client, "2 monitors");
        }
        typed(&client, on.can());
        stays_away(&session);
        client.say("show plain");
        sees(&session, BLUE, (300, 200));
        client.say("hide plain");
        lists(&session, &[]);
        client.say("show plain");
        sees(&session, BLUE, (300, 200));
        client.say("close plain");
        let ended = wait_for(|| client.has_ended().then_some(()));
        assert!(ended.is_some(), "the last window closed");
        assert!(client.finish());
    }
    for name in ["first-hidden-fixed", "first-fixed"] {
        let client = on.start(&session, name)?;
        let (_, built) = client.until(|line| line.starts_with("fixed builds"));
        let built = built.expect("the app builds");
        assert_eq!(
            built,
            "fixed builds 300x200 at 1, maximized false, resizable false"
        );
        assert!(client.finish());
    }
    Ok(())
}

fn draws_nothing(on: On) -> Result<(), String> {
    let session = Wayland::start("hides-moving", NEEDS)?;
    let client = on.start(&session, "animates-and-hides")?;
    let frames: Vec<u32> = (1..=40)
        .map(|at| {
            let line = client.line().expect("the timer runs");
            let (count, frames) = line.split_once(' ').expect("two numbers");
            assert_eq!(count, at.to_string());
            frames.parse().expect("a number of frames")
        })
        .collect();
    assert!(frames[5..10].iter().all(|frames| *frames > 0), "{frames:?}");
    assert_eq!(frames[11..30], [0; 19], "{frames:?}");
    assert!(frames[35..].iter().all(|frames| *frames > 0), "{frames:?}");
    Ok(())
}

fn keeps_its_dialog(on: On) -> Result<(), String> {
    let session = Wayland::start("hides-beside", NEEDS)?;
    let mut client = on.start(&session, "first")?;
    client.say("open dialog plain");
    let (_, built) = client.until(|line| line.starts_with("dialog focused"));
    assert!(built.is_some(), "the dialog is not built");
    lists_both(&session, &mut client);
    client.say("hide plain");
    lists(&session, &["Settings"]);
    client.say("show plain");
    lists_both(&session, &mut client);
    client.say("hide plain");
    client.say("hide dialog");
    lists(&session, &[]);
    assert!(!client.has_ended(), "both are only hidden");
    client.say("close plain");
    let ended = wait_for(|| client.has_ended().then_some(()));
    assert!(ended.is_some(), "the first window closed");
    assert!(client.finish());
    Ok(())
}

/// Returns how many entries the directory `name` of the client has in `/proc`.
fn counts(client: &Client, name: &str) -> usize {
    let entries = fs::read_dir(format!("/proc/{}/{name}", client.id()));
    entries.expect("the client runs").count()
}

/// Returns how many kilobytes of memory the client uses.
fn memory(client: &Client) -> u64 {
    let status = fs::read_to_string(format!("/proc/{}/status", client.id()));
    let status = status.expect("the client runs");
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let line = line.expect("the memory in use");
    let number = line.trim().trim_end_matches(" kB");
    number.parse().expect("a number")
}

/// Hides the window `plain` and shows it again, `times` times.
fn turns(session: &Wayland, client: &mut Client, times: usize) {
    for _ in 0..times {
        client.say("hide plain");
        lists(session, &[]);
        client.say("show plain");
        sees(session, BLUE, (300, 200));
    }
}

fn a_wayland_window_hides_often_and_leaves_nothing_behind() -> Result<(), String> {
    let session = Wayland::start("hides-often", NEEDS)?;
    let mut client = On::Wayland.start(&session, "first")?;
    sees(&session, BLUE, (300, 200));
    turns(&session, &mut client, 5);
    let before = (counts(&client, "fd"), counts(&client, "task"));
    let used = memory(&client);
    turns(&session, &mut client, 20);
    let same = wait_for(|| {
        let now = (counts(&client, "fd"), counts(&client, "task"));
        (now.0 <= before.0 && now.1 <= before.1).then_some(())
    });
    assert!(
        same.is_some(),
        "more descriptors or threads than {before:?}"
    );
    let more = memory(&client).saturating_sub(used);
    println!("{more} kB more after twenty times");
    assert!(more < 4096, "{more} kB more");
    client.say("paint plain");
    sees(&session, RED, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_wayland_window_lets_go_of_the_keys_while_it_hides() -> Result<(), String> {
    const A: u32 = 30;
    let session = Wayland::start("hides-keys", NEEDS)?;
    let mut client = On::Wayland.start(&session, "first")?;
    typed(&client, "plain focused false");
    typed(&client, "plain focused true");
    session.modifiers([1, 0, 0], 0);
    session.key(A, true);
    typed(&client, "plain key 'A'");
    typed(&client, "plain key 'A'");
    client.say("hide plain");
    typed(&client, "plain focused false");
    lists(&session, &[]);
    session.modifiers([0, 0, 0], 0);
    client.say("show plain");
    typed(&client, "plain focused true");
    session.key(A, false);
    thread::sleep(Duration::from_secs(1));
    client.say("title plain Sound");
    client.say("cover plain true");
    let (keys, _) = client.until(|line| line == "plain is fullscreen");
    let keys: Vec<_> = keys.iter().filter(|line| line.contains("key")).collect();
    assert_eq!(keys, Vec::<&String>::new());
    session.key(A, true);
    session.key(A, false);
    typed(&client, "plain key 'a'");
    assert!(client.finish());
    Ok(())
}

/// Waits until a window of `compositor` shows a picture, and returns its number.
fn window(compositor: &Scripted) -> usize {
    compositor.wait("no window", |desk| {
        let shows = |one: &crate::scripted::Surface| {
            one.alive && one.toplevel.is_some() && one.picture.is_some()
        };
        desk.surfaces.iter().position(shows)
    })
}

/// Waits until `compositor` has no window.
fn no_window(compositor: &Scripted) {
    compositor.wait("a window", |desk| {
        let mut all = desk.surfaces.iter();
        (!all.any(|one| one.alive && one.toplevel.is_some())).then_some(())
    });
}

fn a_wayland_window_lets_go_of_the_mouse_while_it_hides() -> Result<(), String> {
    const LEFT: u32 = 0x110;
    let compositor = compositor("hides-mouse", 1);
    let mut client = start_with(&compositor, "hides-files", |_| {});
    let first = window(&compositor);
    compositor.with(move |desk| {
        desk.point(first, enter(1, 5.0, 6.0));
        desk.point(first, press(LEFT, ButtonState::Pressed));
    });
    skip_to(&client, "down");
    client.say("hide");
    no_window(&compositor);
    client.say("show");
    let again = window(&compositor);
    assert_ne!(first, again);
    compositor.with(move |desk| {
        desk.point(again, enter(2, 5.0, 6.0));
        desk.point(again, press(LEFT, ButtonState::Released));
    });
    client.say("copy one");
    let (before, _) = client.until(|line| line.starts_with("copied"));
    assert!(!before.contains(&String::from("clicked")), "{before:?}");
    compositor.with(move |desk| {
        desk.point(again, press(LEFT, ButtonState::Pressed));
        desk.point(again, press(LEFT, ButtonState::Released));
    });
    skip_to(&client, "clicked");
    assert!(client.finish());
    Ok(())
}

fn a_wayland_window_comes_back_with_the_size_that_a_person_gave_it() -> Result<(), String> {
    let compositor = compositor("hides-resized", 1);
    let mut client = start_with(&compositor, "hides-files", |_| {});
    let first = window(&compositor);
    let shows = |at: usize, size: (i32, i32)| {
        compositor.wait("another size", move |desk| {
            let picture = desk.surfaces[at].picture.as_ref()?;
            (picture.size == size).then_some(())
        });
    };
    shows(first, (200, 100));
    compositor.with(move |desk| desk.tell(first, (340, 250), &[]));
    shows(first, (340, 250));
    client.say("hide");
    no_window(&compositor);
    client.say("show");
    let again = window(&compositor);
    shows(again, (340, 250));
    compositor.with(move |desk| desk.tell(again, (300, 220), &[]));
    shows(again, (300, 220));
    compositor.with(move |desk| desk.tell(again, (640, 480), &[State::Fullscreen]));
    shows(again, (640, 480));
    client.say("hide");
    no_window(&compositor);
    client.say("show");
    shows(window(&compositor), (300, 220));
    assert!(client.finish());
    Ok(())
}

fn a_window_stays_as_large_as_the_compositor_opens_it() -> Result<(), String> {
    for (state, how) in [
        (State::Fullscreen, "plain is fullscreen"),
        (State::Maximized, "plain is maximized"),
    ] {
        let compositor = compositor("opens-large", 1);
        compositor.with(move |desk| desk.starts = ((640, 480), vec![state]));
        let mut client = start_with(&compositor, "first", |_| {});
        skip_to(&client, how);
        for _ in 0..2 {
            let at = window(&compositor);
            settle(&compositor, &mut client);
            let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
            let undone = trace.iter().any(|one| one.starts_with("unset_"));
            assert!(!undone, "{trace:#?}");
            client.say("hide plain");
            no_window(&compositor);
            client.say("show plain");
        }
        assert!(client.finish());
    }
    Ok(())
}

/// The compositor answers none of the requests, so nothing but the app knows them.
fn a_wayland_window_that_hides_keeps_what_the_app_just_asked_of_it() -> Result<(), String> {
    let asks = |compositor: &Scripted, client: &mut Client, what: &str| {
        no_window(compositor);
        client.say("show plain");
        let at = window(compositor);
        let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
        assert!(trace.iter().any(|one| one.starts_with(what)), "{trace:#?}");
    };
    for name in ["first-hides-covers", "first-covers-hides"] {
        let compositor = compositor("hides-covering", 1);
        let mut client = start_with(&compositor, name, |_| {});
        settle(&compositor, &mut client);
        asks(&compositor, &mut client, "set_fullscreen");
        assert!(client.finish());
    }
    let compositor = compositor("hides-asking", 1);
    let mut client = start_with(&compositor, "first", |_| {});
    for (both, what) in [
        ("hide plain maximize", "set_maximized"),
        ("maximize plain hide", "set_maximized"),
        ("hide plain cover", "set_fullscreen"),
        ("cover plain hide", "set_fullscreen"),
    ] {
        window(&compositor);
        settle(&compositor, &mut client);
        client.say(both);
        asks(&compositor, &mut client, what);
    }
    assert!(client.finish());
    Ok(())
}

fn a_later_window_opens_maximized_and_hidden_when_its_build_asks() -> Result<(), String> {
    for name in ["hides-maximizes", "maximizes-hides"] {
        let compositor = compositor("builds-large", 1);
        let mut client = start_with(&compositor, "first", |_| {});
        let first = window(&compositor);
        client.say(&format!("open {name}"));
        settle(&compositor, &mut client);
        let shows = move |desk: &crate::scripted::Desk| {
            let mut all = desk.surfaces.iter().enumerate();
            let other = all.find(|(at, one)| {
                *at != first && one.alive && one.toplevel.is_some() && one.picture.is_some()
            });
            other.map(|(_, one)| one.trace.clone())
        };
        assert_eq!(
            compositor.with(move |desk| shows(desk)),
            None,
            "{name} starts hidden"
        );
        client.say(&format!("show {name}"));
        let trace = compositor.wait("no window", shows);
        let asked = trace.iter().rfind(|one| one.ends_with("set_maximized"));
        let asked = asked.map(String::as_str);
        assert_eq!(asked, Some("set_maximized"), "{name}: {trace:#?}");
        assert!(client.finish());
    }
    Ok(())
}

/// The compositor answers neither request, so nothing but the app knows the first.
fn a_window_that_is_toggled_twice_is_maximized_no_more() -> Result<(), String> {
    let compositor = compositor("toggles", 1);
    let mut client = start_with(&compositor, "first", |_| {});
    let at = window(&compositor);
    settle(&compositor, &mut client);
    for _ in 0..3 {
        client.say("maximize plain");
    }
    settle(&compositor, &mut client);
    let trace = compositor.with(move |desk| desk.surfaces[at].trace.clone());
    let asked = trace.iter().filter(|one| one.ends_with("set_maximized"));
    let asked: Vec<&str> = asked.map(String::as_str).collect();
    let turns = ["set_maximized", "unset_maximized", "set_maximized"];
    assert_eq!(asked, turns);
    assert!(client.finish());
    Ok(())
}

fn an_app_with_a_hidden_window_hears_of_a_new_monitor() -> Result<(), String> {
    let compositor = compositor("hides-monitors", 1);
    let client = start_with(&compositor, "first-hidden-last", |_| {});
    typed(&client, "1 monitors");
    compositor.with(|desk| desk.plug(WIDE));
    typed(&client, "2 monitors");
    assert!(client.finish());
    Ok(())
}

fn a_late_drop_of_a_window_that_hid_leaves_the_next_drag_alone() -> Result<(), String> {
    let compositor = compositor("hides-hover", 1);
    let mut client = start_with(&compositor, "hides-files", |_| {});
    let first = window(&compositor);
    settle(&compositor, &mut client);
    compositor.with(move |desk| desk.drag(first, &[FILES], (5.0, 6.0)));
    skip_to(&client, "window hears of []");
    let mut early = pipe(&compositor);
    compositor.with(|desk| desk.let_go());
    settle(&compositor, &mut client);
    client.say("hide");
    no_window(&compositor);
    client.say("show");
    let again = window(&compositor);
    settle(&compositor, &mut client);
    compositor.with(move |desk| desk.drag(again, &[FILES], (7.0, 8.0)));
    skip_to(&client, "window hears of []");
    let mut late = pipe(&compositor);
    let sent = early.write_all(b"file:///tmp/early.txt\r\n");
    sent.expect("the app reads");
    drop(early);
    thread::sleep(Duration::from_millis(300));
    let sent = late.write_all(b"file:///tmp/late.txt\r\n");
    sent.expect("the app reads");
    drop(late);
    let (heard, last) = client.until(|line| line.contains("late.txt"));
    assert!(last.is_some(), "{heard:#?}");
    assert_eq!(heard, Vec::<String>::new());
    assert!(client.finish());
    Ok(())
}

fn a_wayland_window_takes_files_and_copies_after_it_hid() -> Result<(), String> {
    let compositor = compositor("hides-files", 1);
    let mut client = start_with(&compositor, "hides-files", |_| {});
    let first = window(&compositor);
    settle(&compositor, &mut client);
    compositor.with(move |desk| desk.drag(first, &[FILES], (5.0, 6.0)));
    skip_to(&client, "window hears of []");
    client.say("hide");
    no_window(&compositor);
    compositor.with(|desk| desk.drag_off());
    drop(pipe(&compositor));
    client.say("show");
    let again = window(&compositor);
    settle(&compositor, &mut client);
    compositor.with(move |desk| {
        desk.focus(0, 5, again);
        desk.drag(again, &[FILES], (7.0, 8.0));
    });
    skip_to(&client, "window hears of []");
    let mut writer = pipe(&compositor);
    let sent = writer.write_all(b"file:///tmp/a.txt\r\n");
    sent.expect("the app reads");
    drop(writer);
    compositor.with(|desk| desk.let_go());
    skip_to(&client, "window gets [\"a.txt\"] at 7 8");
    client.say("copy ある日");
    skip_to(&client, "copied true");
    client.say("paste");
    skip_to(&client, "pasted ある日");
    assert!(client.finish());
    Ok(())
}

fn a_wayland_window_that_hid_gets_no_files_of_an_earlier_drop() -> Result<(), String> {
    let compositor = compositor("hides-drops", 1);
    let mut client = start_with(&compositor, "hides-files", |_| {});
    let first = window(&compositor);
    settle(&compositor, &mut client);
    let drops = |client: &Client, at: usize| {
        compositor.with(move |desk| desk.drag(at, &[FILES], (5.0, 6.0)));
        skip_to(client, "window hears of []");
        let writer = pipe(&compositor);
        compositor.with(|desk| desk.let_go());
        writer
    };
    let mut early = drops(&client, first);
    settle(&compositor, &mut client);
    client.say("hide");
    no_window(&compositor);
    client.say("show");
    let again = window(&compositor);
    settle(&compositor, &mut client);
    let sent = early.write_all(b"file:///tmp/early.txt\r\n");
    sent.expect("the app reads");
    drop(early);
    let mut late = drops(&client, again);
    let sent = late.write_all(b"file:///tmp/late.txt\r\n");
    sent.expect("the app reads");
    drop(late);
    let (_, got) = client.until(|line| line.starts_with("window gets"));
    assert_eq!(got.as_deref(), Some("window gets [\"late.txt\"] at 5 6"));
    assert!(client.finish());
    Ok(())
}

fn the_token_of_the_start_waits_for_the_first_window_that_shows() -> Result<(), String> {
    let compositor = compositor("hides-token", 1);
    let mut client = start_with(&compositor, "first-hidden", |command| {
        command.env("XDG_ACTIVATION_TOKEN", "of the start");
    });
    settle(&compositor, &mut client);
    assert_eq!(fronts(&compositor), []);
    for _ in 0..2 {
        client.say("show plain");
        window(&compositor);
        settle(&compositor, &mut client);
        let tokens: Vec<_> = fronts(&compositor).into_iter().map(|one| one.0).collect();
        assert_eq!(tokens, ["of the start"]);
        client.say("hide plain");
        no_window(&compositor);
    }
    assert!(client.finish());
    Ok(())
}

fn a_wayland_window_comes_back_within_the_limits_that_the_app_set() -> Result<(), String> {
    let session = Wayland::start("hides-limits", NEEDS)?;
    let mut client = On::Wayland.start(&session, "first")?;
    sees(&session, BLUE, (300, 200));
    client.say("least plain 280 180");
    client.say("hide plain");
    lists(&session, &[]);
    client.say("least plain 400 260");
    client.say("show plain");
    sees(&session, BLUE, (400, 260));
    assert!(client.finish());
    Ok(())
}

/// A compositor can choose the place of a window by its title before it shows.
fn a_wayland_window_opens_with_the_title_that_it_got_while_it_was_hidden() -> Result<(), String> {
    let compositor = compositor("hides-title", 1);
    let mut client = start_with(&compositor, "first", |_| {});
    window(&compositor);
    client.say("hide plain");
    no_window(&compositor);
    client.say("title plain Sound");
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.silent = true);
    client.say("show plain");
    let title = compositor.wait("no window opens", |desk| {
        let asks = |one: &&crate::scripted::Surface| {
            one.alive && one.toplevel.is_some() && one.trace.iter().any(|said| said == "commit")
        };
        let toplevel = desk.surfaces.iter().find(asks)?.toplevel.as_ref()?;
        Some(toplevel.title.clone())
    });
    assert_eq!(title, "Sound");
    compositor.with(|desk| desk.silent = false);
    drop(client);
    Ok(())
}

/// Starts a client that draws on a graphics card, in a session that shows that.
/// Returns why there is none when no card can do both.
fn on_a_card() -> Result<(Wayland, Client), String> {
    let mut why = String::from("there is no graphics card");
    for node in 128..136 {
        let card = format!("/dev/dri/renderD{node}");
        if !Path::new(&card).exists() {
            continue;
        }
        let session = match Wayland::start_on("hides-gpu", NEEDS, Some(&card)) {
            Ok(session) => session,
            Err(reason) => {
                why = reason;
                continue;
            }
        };
        let mut command = session.client(&this("first"));
        command.env("SMUDGE_RENDERER", "gpu");
        let mut client = Client::start(command);
        let opened = wait_for(|| {
            let ended = client.has_ended();
            (ended || session.titles() == ["Settings"]).then_some(!ended)
        });
        if opened == Some(true) {
            return Ok((session, client));
        }
        let (said, _) = client.until(|_| false);
        why = said.last().cloned().unwrap_or(why);
    }
    Err(why)
}

fn a_wayland_window_that_the_gpu_draws_hides_and_comes_back() -> Result<(), String> {
    let (session, mut client) = match on_a_card() {
        Ok(started) => started,
        Err(reason) => {
            println!("skipped: {reason}");
            return Ok(());
        }
    };
    sees(&session, BLUE, (300, 200));
    turns(&session, &mut client, 5);
    let before = (counts(&client, "fd"), counts(&client, "task"));
    let used = memory(&client);
    turns(&session, &mut client, 20);
    let mut after = before;
    let same = wait_for(|| {
        after = (counts(&client, "fd"), counts(&client, "task"));
        (after.0 <= before.0 && after.1 <= before.1).then_some(())
    });
    let more = memory(&client).saturating_sub(used);
    println!("{more} kB more after twenty times on the graphics card");
    assert!(
        same.is_some(),
        "{after:?} descriptors and threads after {before:?}"
    );
    client.say("hide plain");
    lists(&session, &[]);
    client.say("paint plain");
    client.say("show plain");
    sees(&session, RED, (300, 200));
    assert!(client.finish());
    Ok(())
}

/// Asks the object at `path` of `name` on the bus at `address`, and returns the
/// answer as text.
fn asks(session: &Wayland, address: &str, at: (&str, &str), method: &str, rest: &[&str]) -> String {
    let mut ask = Command::new("/usr/bin/gdbus");
    ask.args(["call", "--address", address, "--dest", at.0]);
    ask.args(["--object-path", at.1, "--method", method])
        .args(rest);
    let answer = session.client(&ask).output().expect("the tool runs");
    String::from_utf8(answer.stdout).expect("text")
}

/// Returns the objects in `answer`, each by its owner and its path.
fn objects(answer: &str) -> Vec<(String, String)> {
    let quoted: Vec<_> = answer.split('\'').skip(1).step_by(2).collect();
    let (pairs, _) = quoted.as_chunks();
    let owned = |[name, path]: &[&str; 2]| (String::from(*name), String::from(*path));
    pairs.iter().map(owned).collect()
}

/// Checks that a window is in the tree of a screen reader only while it shows.
///
/// The bus for the readers runs in a sandbox, because it would outlive the program
/// that starts it otherwise.
fn a_screen_reader_follows(on: On) -> Result<(), String> {
    const LAUNCHER: &str = "/usr/libexec/at-spi-bus-launcher";
    const TREE: &str = "org.a11y.atspi.Accessible.GetChildren";
    const STATUS: (&str, &str) = ("org.a11y.Bus", "/org/a11y/bus");
    for tool in [LAUNCHER, "/usr/bin/gdbus"] {
        if !Path::new(tool).exists() {
            println!("skipped: {tool} is missing");
            return Ok(());
        }
    }
    let session = Wayland::start("hides-read", NEEDS)?;
    let bus = session.temporary().with_file_name("bus");
    let address = format!("unix:path={}", bus.display());
    let mut launcher = Command::new("/usr/bin/bwrap");
    launcher.args(["--dev-bind", "/", "/", "--unshare-pid", "--die-with-parent"]);
    launcher.args([LAUNCHER, "--launch-immediately"]);
    let mut launcher = session.client(&launcher);
    launcher.env("GSETTINGS_BACKEND", "memory");
    let _launcher = Client::start(launcher);
    let readers = wait_for(|| {
        let answer = asks(&session, &address, STATUS, "org.a11y.Bus.GetAddress", &[]);
        answer.split('\'').nth(1).map(str::to_owned)
    });
    let readers = readers.ok_or("no bus for screen readers")?;
    let inside = session.temporary();
    let inside = inside
        .parent()
        .expect("a directory")
        .to_str()
        .expect("text");
    assert!(
        readers.contains(inside),
        "{readers} is a bus of someone else"
    );
    let enabled = ["org.a11y.Status", "IsEnabled", "<true>"];
    asks(
        &session,
        &address,
        STATUS,
        "org.freedesktop.DBus.Properties.Set",
        &enabled,
    );

    let mut client = on.start(&session, "first")?;
    let root = ("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root");
    let apps = || objects(&asks(&session, &readers, root, TREE, &[]));
    let (app, path) = wait_for(|| apps().pop()).ok_or("no app in the tree")?;
    let windows = || objects(&asks(&session, &readers, (&app, &path), TREE, &[]));
    let named = |object: &(String, String)| {
        let name = ["org.a11y.atspi.Accessible", "Name"];
        let at = (object.0.as_str(), object.1.as_str());
        let answer = asks(
            &session,
            &readers,
            at,
            "org.freedesktop.DBus.Properties.Get",
            &name,
        );
        answer.split('\'').nth(1).unwrap_or_default().to_owned()
    };
    let parts = |window: &(String, String)| {
        let at = (window.0.as_str(), window.1.as_str());
        let parts = objects(&asks(&session, &readers, at, TREE, &[]));
        parts.iter().map(named).collect::<Vec<_>>()
    };
    let one = || {
        let found = wait_for(|| {
            let mut all = windows();
            let only = all.pop().filter(|_| all.is_empty())?;
            (parts(&only) == ["Pad"]).then_some(only)
        });
        found.unwrap_or_else(|| panic!("{:?} are the windows", windows()))
    };
    let before = one();
    client.say("hide plain");
    let gone = wait_for(|| windows().is_empty().then_some(()));
    assert!(gone.is_some(), "{:?} are still there", windows());
    client.say("show plain");
    assert_ne!(one(), before);
    assert!(client.finish());
    Ok(())
}
