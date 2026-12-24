//! Ordinary windows of the windowing library that hide and come back.

use std::thread;
use std::time::Duration;

use crate::linux::{Check, this};
use crate::server::screen::Picture;
use crate::server::{Client, Wayland, wait_for};
use crate::toplevels::{still, typed};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_x11_window_hides_and_comes_back_as_the_app_left_it",
        an_x11_window_hides_and_comes_back_as_the_app_left_it,
    ),
    (
        "an_x11_window_comes_back_maximized_and_over_the_screen",
        an_x11_window_comes_back_maximized_and_over_the_screen,
    ),
    (
        "a_first_x11_window_stays_hidden_until_it_is_shown",
        a_first_x11_window_stays_hidden_until_it_is_shown,
    ),
    (
        "a_hidden_x11_window_draws_nothing_and_its_timers_go_on",
        a_hidden_x11_window_draws_nothing_and_its_timers_go_on,
    ),
    (
        "a_hidden_x11_window_keeps_its_dialog_and_closes",
        a_hidden_x11_window_keeps_its_dialog_and_closes,
    ),
    (
        "a_wayland_app_says_that_it_cannot_start_hidden",
        a_wayland_app_says_that_it_cannot_start_hidden,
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
fn sees(session: &Wayland, color: [u8; 3], extent: (u32, u32)) -> [u32; 4] {
    let mut last = None;
    let seen = wait_for(|| {
        last = part(&session.pictures(), color);
        last.filter(|[left, top, right, bottom]| (right - left, bottom - top) == extent)
    });
    seen.unwrap_or_else(|| panic!("{last:?} has no extent of {extent:?}"))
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

fn an_x11_window_hides_and_comes_back_as_the_app_left_it() -> Result<(), String> {
    let session = Wayland::start("hides-x11", NEEDS)?;
    let mut client = Client::start(session.x11_client(&this("first"))?);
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
    assert_eq!(after[..2], before[..2], "this compositor keeps the place");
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

fn an_x11_window_comes_back_maximized_and_over_the_screen() -> Result<(), String> {
    let session = Wayland::start("hides-large-x11", NEEDS)?;
    let mut client = Client::start(session.x11_client(&this("first"))?);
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
    assert!(client.finish());

    let mut client = Client::start(session.x11_client(&this("first-maximized"))?);
    typed(&client, "maximized is maximized");
    client.say("hide maximized");
    lists(&session, &[]);
    client.say("show maximized");
    lists(&session, &["Settings"]);
    let large = |edges: &[u32; 4]| edges[2] - edges[0] == 1280 && edges[3] - edges[1] > 600;
    let seen = wait_for(|| part(&session.pictures(), BLUE).filter(large));
    assert!(seen.is_some(), "{:?}", part(&session.pictures(), BLUE));
    client.say("maximize maximized");
    sees(&session, BLUE, (300, 200));
    assert!(client.finish());
    Ok(())
}

fn a_first_x11_window_stays_hidden_until_it_is_shown() -> Result<(), String> {
    let session = Wayland::start("starts-hidden-x11", NEEDS)?;
    for name in ["first-hidden-last", "first-hides"] {
        let mut client = Client::start(session.x11_client(&this(name))?);
        typed(&client, "plain can Maximize Minimize Fullscreen");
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
    Ok(())
}

fn a_hidden_x11_window_draws_nothing_and_its_timers_go_on() -> Result<(), String> {
    let session = Wayland::start("hides-moving-x11", NEEDS)?;
    let client = Client::start(session.x11_client(&this("animates-and-hides"))?);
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

fn a_hidden_x11_window_keeps_its_dialog_and_closes() -> Result<(), String> {
    let session = Wayland::start("hides-beside-x11", NEEDS)?;
    let mut client = Client::start(session.x11_client(&this("first"))?);
    client.say("open dialog plain");
    lists(&session, &["Settings", "Settings"]);
    client.say("hide plain");
    lists(&session, &["Settings"]);
    client.say("show plain");
    lists(&session, &["Settings", "Settings"]);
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

fn a_wayland_app_says_that_it_cannot_start_hidden() -> Result<(), String> {
    let session = Wayland::start("starts-hidden", NEEDS)?;
    let client = Client::start(session.client(&this("first-hidden-last")));
    typed(&client, "missing Hide");
    assert!(!client.finish());
    Ok(())
}
