//! Notifications for `check/reminders.sh`, which writes what the app shall do to
//! one file, presses the screen, and reads the answer from another one.

use std::fs::{self, File};
use std::io::Write;

use smudge::notify::{self, Channel, Importance, Notification, NotifyError, Schedule};
use smudge::prelude::*;

const FOLDER: &str = "/data/data/dev.smudge.consumer/cache";

/// Tells of each tap, and does at a press what the file says.
pub(crate) fn view() -> impl IntoElement + 'static {
    notify::channels(&[
        Channel::new("nameless", ""),
        Channel::new("other", "Other notes").importance(Importance::Quiet),
    ]);
    notify::on_tap(|id| tell(&format!("tapped {id}")));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(Color::rgb(24, 40, 80))
        .on_press(|| {
            let wish = fs::read_to_string(format!("{FOLDER}/wish")).unwrap_or_default();
            carry_out(&wish.split_whitespace().collect::<Vec<_>>());
        })
}

fn carry_out(wish: &[&str]) {
    let answer = |answer: Result<(), NotifyError>| tell(&format!("{answer:?}"));
    match *wish {
        ["send", id] => notify::send(note(id), answer),
        ["send", id, channel] => notify::send(note(id).channel(channel), answer),
        ["daily", id, hour, minute] => {
            let number = |text: &str| text.parse().unwrap_or(u8::MAX);
            let (hour, minute) = (number(hour), number(minute));
            notify::schedule(note(id), Schedule::Daily { hour, minute }, answer);
        }
        ["urgent", id] => {
            notify::channels(&[Channel::new(id, "Other notes").importance(Importance::Urgent)]);
            tell("asked");
        }
        ["cancel", id] => {
            notify::cancel(id);
            tell("asked");
        }
        _ => tell("no such wish"),
    }
}

fn note(id: &str) -> Notification {
    Notification::new(id, format!("Note {id}"), "It takes two minutes.")
}

/// Adds a line, so that `check/reminders.sh` sees what comes twice.
fn tell(text: &str) {
    let told = File::options()
        .create(true)
        .append(true)
        .open(format!("{FOLDER}/told"));
    if let Ok(mut told) = told {
        let _ = writeln!(told, "{text}");
    }
}
