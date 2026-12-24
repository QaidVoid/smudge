//! An app without a picture that `check/Services.java` talks to through the
//! clipboard. It does what a pasted text asks for, and copies its answer.

use std::cell::Cell;
use std::thread;
use std::time::Duration;

use smudge::core::channel::channel;
use smudge::core::clipboard;
use smudge::core::input::{ClipboardAction, Handled};
use smudge::core::reactive::RenderEffect;
use smudge::core::timer;
use smudge::core::window::{self, Haptic};
use smudge::prelude::*;

/// Opens the app.
pub(crate) fn run(options: WindowOptions) -> Result<(), PlatformError> {
    smudge::prelude::run(options, || {
        let (awake, removed) = (RwSignal::new(false), Cell::new(false));
        let (follows, request) = (awake.clone(), Cell::new(None));
        RenderEffect::new(move || request.set(follows.get().then(window::inhibit_idle)));
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .autofocus()
            .on_clipboard(move |action| {
                match action {
                    ClipboardAction::Copy => answer(&format!("text to paste: {}", has_text())),
                    ClipboardAction::Cut => removed.set(cut()),
                    ClipboardAction::Paste => match pasted() {
                        Some(text) if text == "removed" => answer(&format!("{}", removed.get())),
                        Some(text) => obey(&text, &awake),
                        None => answer("nothing pasted"),
                    },
                }
                Handled::Yes
            })
    })
}

fn obey(text: &str, awake: &RwSignal<bool>) {
    match text.split_once(' ') {
        Some(("screen", state)) => {
            awake.set(state == "on");
            answer("done");
        }
        Some(("open", url)) => window::open_url(url, |opened| answer(&format!("{opened:?}"))),
        Some(("mail", length)) => {
            let link = format!("mailto:{}", "a".repeat(number(length) - "mailto:".len()));
            window::open_url(link, |opened| answer(&format!("{opened:?}")));
        }
        Some(("chain", length)) => chain(number(length)),
        Some(("later", _)) => {
            timer::after(Duration::from_secs(3), || {
                answer(&format!("later: {}", has_text()))
            });
        }
        Some(("leave", _)) => {
            let sender = channel(|()| answer("left"));
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(3));
                sender.send(())
            });
        }
        Some(("secret", text)) => {
            clipboard::with(|clipboard| clipboard.try_set_sensitive(String::from(text)));
        }
        Some(("feel", effect)) => {
            window::haptic(match effect {
                "tick" => Haptic::Tick,
                "confirm" => Haptic::Confirm,
                _ => Haptic::Reject,
            });
            answer("done");
        }
        Some(("repeat", count)) => answer(&"x".repeat(number(count))),
        _ => answer(&format!("pasted {text}")),
    }
}

fn number(text: &str) -> usize {
    text.parse().unwrap_or(0)
}

/// Opens `links` links, each in the answer to the one before it.
fn chain(links: usize) {
    window::open_url("https://example.com", move |_| {
        if links > 1 {
            chain(links - 1);
        } else {
            answer("the chain ends");
        }
    });
}

fn cut() -> bool {
    clipboard::with(|clipboard| clipboard.try_set_for_cut(String::from("cut"))) == Some(true)
}

fn pasted() -> Option<String> {
    clipboard::with(|clipboard| clipboard.get()).flatten()
}

fn has_text() -> bool {
    clipboard::with(|clipboard| clipboard.has_text()) == Some(true)
}

fn answer(text: &str) {
    let copied = clipboard::with(|clipboard| clipboard.try_set(String::from(text)));
    if copied == Some(false) {
        answer("too long");
    }
}
