use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use smudge_core::clipboard;
use smudge_core::element::IntoElement;
use smudge_core::input::{ClipboardAction, Handled};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_core::window::{self, Cursor, Haptic, OpenUrlError, ResizeEdge};
use smudge_platform::WindowOptions;

use super::{
    CONFIRM, COPY, COPY_SECRET, CUT, CUT_SECRET, HAS_COPY, HAS_TEXT, Host, LONG_PRESS, LONGEST,
    OPEN, READ, REJECT, TICK, WANTS_COPY, WANTS_CUT, WANTS_PASTE,
};
use crate::motion::Motion;
use crate::{run, wire};

const SERVICES: &str = include_str!("../../java/dev/smudge/Services.java");
const RUST: &str = include_str!("services.rs");

/// What Android has besides the window.
#[derive(Default)]
struct Android {
    clip: Option<String>,
    secret: bool,
    /// Whether the clipboard takes no text.
    refuses: bool,
    /// How often the clipboard was read, which the person sees.
    reads: usize,
    /// The links it was asked to open.
    links: Vec<String>,
    /// Whether an app takes them.
    opens: bool,
    /// The effects it was asked for.
    effects: Vec<i32>,
}

/// The phone, whose Java side answers the host as `Services.java` does.
struct Phone {
    host: Host,
    android: Android,
    /// Keeps the scope that the app runs in.
    scope: Rc<RefCell<Option<Owner>>>,
}

impl Phone {
    /// Shows an app whose focus calls `handler` with what the person does.
    fn new(handler: impl Fn(ClipboardAction) + Clone + 'static) -> Phone {
        let scope = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&scope);
        let main = move || {
            let (kept, handler) = (Rc::clone(&kept), handler.clone());
            let build = move || {
                kept.replace(Owner::current());
                view(handler)
            };
            run::run(WindowOptions::default(), build).expect("the options are sound");
        };
        let mut phone = Phone {
            host: Host::new(main, |_| {}).expect("a pair of sockets"),
            android: Android::default(),
            scope,
        };
        phone.host.create(1, 200, 100, 2.0);
        phone.host.started(1);
        phone.host.frame(1, 0);
        phone
    }

    fn asks(&self, request: i32) -> bool {
        self.host.canvas.encoder.borrow().ints()[wire::REQUESTS].get() & request != 0
    }

    /// Runs code of the app, and then what it asked for.
    fn app<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let result = self
            .scope
            .borrow()
            .as_ref()
            .expect("the app runs")
            .with(run);
        self.host.woke();
        self.follow();
        result
    }

    fn act(&mut self, action: i32) {
        self.host.clipboard(1, 0, action, None);
        self.follow();
    }

    fn follow(&mut self) {
        while self.asks(wire::SERVICES) {
            let service = self.host.service();
            if service == 0 {
                return;
            }
            let text = self.host.canvas.services.text.borrow().clone();
            assert_eq!(self.host.service_text().1, text.len());
            match service {
                COPY | COPY_SECRET | CUT | CUT_SECRET => {
                    if self.android.refuses {
                        continue;
                    }
                    self.android.clip = Some(text);
                    self.android.secret = matches!(service, COPY_SECRET | CUT_SECRET);
                    self.host.clip(true);
                    self.host.clipboard(1, 0, HAS_COPY, None);
                }
                READ => {
                    self.android.reads += 1;
                    if let Some(clip) = self.android.clip.clone() {
                        self.host.clipboard(1, 0, HAS_TEXT, Some(clip));
                    }
                }
                OPEN => {
                    self.android.links.push(text);
                    self.host.opened(self.android.opens);
                }
                TICK | LONG_PRESS | CONFIRM | REJECT => self.android.effects.push(service),
                _ => panic!("the host asked for nothing"),
            }
        }
        assert_eq!(self.host.service(), 0);
    }
}

fn view(handler: impl Fn(ClipboardAction) + 'static) -> impl IntoElement + 'static {
    panel().autofocus().on_clipboard(move |action| {
        handler(action);
        Handled::Yes
    })
}

fn read() -> Option<String> {
    clipboard::with(|clipboard| clipboard.get()).expect("the app has a clipboard")
}

fn write(text: &str) -> bool {
    clipboard::with(|clipboard| clipboard.try_set(String::from(text)))
        .expect("the app has a clipboard")
}

fn has_text() -> bool {
    clipboard::with(|clipboard| clipboard.has_text()).expect("the app has a clipboard")
}

/// A phone whose app notes each text that is pasted.
fn reader() -> (Phone, Rc<RefCell<Vec<Option<String>>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&seen);
    let phone = Phone::new(move |action| {
        assert_eq!(action, ClipboardAction::Paste);
        noted.borrow_mut().push(read());
    });
    (phone, seen)
}

#[test]
fn a_copied_text_comes_back_with_the_next_paste() {
    let (mut phone, seen) = reader();
    for text in ["first", "second", "", "a\0b \u{1f9e1} \u{e9}"] {
        assert!(phone.app(|| write(text)));
        assert_eq!(phone.android.clip.as_deref(), Some(text));
        phone.act(WANTS_PASTE);
        assert_eq!(seen.take(), [Some(String::from(text))]);
    }
}

#[test]
fn a_paste_brings_the_text_of_another_app() {
    let (mut phone, seen) = reader();
    phone.android.clip = Some(String::from("from elsewhere"));
    phone.act(WANTS_PASTE);
    assert_eq!(seen.take(), [Some(String::from("from elsewhere"))]);
}

#[test]
fn only_a_paste_reads_the_clipboard() {
    let (mut phone, seen) = reader();
    assert!(!phone.app(has_text));
    phone.android.clip = Some(String::from("private"));
    phone.host.clip(true);
    assert!(phone.app(has_text));
    assert_eq!(phone.app(read), None, "nobody pastes");
    assert_eq!(phone.android.reads, 0);
    phone.act(WANTS_PASTE);
    assert_eq!(phone.app(read), None, "the paste is over");
    assert_eq!(phone.android.reads, 1);
    assert_eq!(seen.take(), [Some(String::from("private"))]);
}

#[test]
fn a_pasted_text_is_gone_before_anything_else_runs() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let noted = Rc::clone(&seen);
    let mut phone = Phone::new(move |_| {
        noted.borrow_mut().push(read());
        let noted = Rc::clone(&noted);
        window::open_url("file:///refused", move |_| noted.borrow_mut().push(read()));
    });
    phone.android.clip = Some(String::from("private"));
    phone.act(WANTS_PASTE);
    assert_eq!(seen.take(), [Some(String::from("private")), None]);
}

#[test]
fn copy_and_cut_reach_the_focus_and_write_what_it_selects() {
    let mut phone = Phone::new(|action| {
        assert_eq!(read(), None);
        assert!(write(match action {
            ClipboardAction::Copy => "copied",
            ClipboardAction::Cut => "cut",
            ClipboardAction::Paste => "pasted",
        }));
    });
    phone.act(WANTS_COPY);
    assert_eq!(phone.android.clip.as_deref(), Some("copied"));
    phone.act(WANTS_CUT);
    assert_eq!(phone.android.clip.as_deref(), Some("cut"));
    phone.host.clipboard(2, 0, WANTS_COPY, None);
    phone.host.clipboard(1, 0, 0, None);
    phone.follow();
    assert_eq!(phone.android.clip.as_deref(), Some("cut"));
}

#[test]
fn a_secret_is_marked_and_the_next_text_is_not() {
    let (mut phone, _) = reader();
    phone.app(|| clipboard::with(|clipboard| clipboard.try_set_sensitive(String::from("hunter2"))));
    assert_eq!(phone.android.clip.as_deref(), Some("hunter2"));
    assert!(phone.android.secret);
    phone.app(|| write("hello"));
    assert!(!phone.android.secret);
}

/// A phone whose app cuts what the cell holds, which is empty once the text
/// was removed.
fn cutter(text: &str, secret: bool) -> (Phone, Rc<RefCell<String>>) {
    let held = Rc::new(RefCell::new(String::from(text)));
    let source = Rc::clone(&held);
    let phone = Phone::new(move |_| {
        let text = source.borrow().clone();
        let moved = clipboard::with(|clipboard| {
            if secret {
                clipboard.try_set_sensitive_for_cut(text)
            } else {
                clipboard.try_set_for_cut(text)
            }
        });
        if moved == Some(true) {
            source.borrow_mut().clear();
        }
    });
    (phone, held)
}

#[test]
fn a_cut_removes_the_text_once_the_clipboard_has_it() {
    for secret in [false, true] {
        let (mut phone, held) = cutter("text", secret);
        phone.host.clipboard(1, 0, WANTS_CUT, None);
        assert_eq!(*held.borrow(), "text", "the clipboard has yet to take it");
        phone.follow();
        assert_eq!(phone.android.clip.as_deref(), Some("text"));
        assert_eq!(phone.android.secret, secret);
        assert_eq!(*held.borrow(), "");
    }
}

#[test]
fn a_cut_that_the_clipboard_refuses_removes_nothing() {
    let (mut phone, held) = cutter("text", false);
    phone.android.refuses = true;
    phone.act(WANTS_CUT);
    assert_eq!(*held.borrow(), "text");

    let long = "a".repeat(LONGEST + 1);
    let (mut phone, held) = cutter(&long, false);
    phone.act(WANTS_CUT);
    assert_eq!(phone.android.clip, None);
    assert_eq!(*held.borrow(), long);
}

#[test]
fn a_cut_removes_only_the_text_that_the_clipboard_has() {
    let (mut phone, held) = cutter("first", false);
    phone.host.clipboard(1, 0, WANTS_CUT, None);
    held.replace(String::from("second"));
    phone.follow();
    assert_eq!(phone.android.clip.as_deref(), Some("first"));
    assert_eq!(*held.borrow(), "second");
    phone.host.clipboard(1, 0, WANTS_CUT, None);
    let app = phone.host.app.as_mut().expect("the app").app();
    let focused = app.focused().expect("the focus");
    app.clear_focus();
    assert!(app.request_focus(focused));
    phone.follow();
    assert_eq!(phone.android.clip.as_deref(), Some("second"));
    assert_eq!(*held.borrow(), "second", "the focus was elsewhere");
    let cut = || clipboard::with(|clipboard| clipboard.try_set_for_cut(String::from("first")));
    assert_eq!(phone.app(cut), Some(false), "nobody cuts");
}

#[test]
fn a_link_reports_whether_an_app_took_it() {
    let (mut phone, _) = reader();
    let answers = Rc::new(RefCell::new(Vec::new()));
    let open = |url: &'static str| {
        let answers = Rc::clone(&answers);
        move || window::open_url(url, move |opened| answers.borrow_mut().push(opened))
    };
    phone.app(open("https://example.com/a?b=c"));
    assert_eq!(phone.android.links, ["https://example.com/a?b=c"]);
    assert_eq!(answers.take(), [Err(OpenUrlError::NoApp)]);

    phone.android.opens = true;
    phone.app(open("mailto:someone@example.com"));
    assert_eq!(answers.take(), [Ok(())]);

    phone.app(open("file:///data/data/dev.smudge/files"));
    assert_eq!(answers.take(), [Err(OpenUrlError::Scheme)]);
    phone.host.stopped(1);
    phone.app(open("https://example.com"));
    assert_eq!(answers.take(), [Err(OpenUrlError::Unavailable)]);
    assert_eq!(phone.android.links.len(), 2);
}

#[test]
fn a_link_that_android_cannot_take_is_unavailable() {
    let (mut phone, _) = reader();
    phone.android.opens = true;
    let answers = Rc::new(RefCell::new(Vec::new()));
    for (length, answer) in [
        (LONGEST, Ok(())),
        (LONGEST + 1, Err(OpenUrlError::Unavailable)),
    ] {
        let heard = Rc::clone(&answers);
        let link = format!("https://{}", "a".repeat(length - "https://".len()));
        phone.app(|| window::open_url(link, move |opened| heard.borrow_mut().push(opened)));
        assert_eq!(answers.take(), [answer]);
    }
    assert_eq!(phone.android.links.len(), 1);
}

#[test]
fn an_app_without_a_view_still_copies() {
    let (mut phone, _) = reader();
    phone.host.destroyed(1, false);
    phone.app(|| write(""));
    assert_eq!(phone.android.clip.as_deref(), Some(""));
}

#[test]
fn what_an_ended_app_left_does_not_reach_the_clipboard_later() {
    let (mut phone, _) = reader();
    let scope = phone.scope.borrow().clone().expect("the app runs");
    scope.with(|| {
        write("old");
        window::close();
    });
    phone.host.woke();
    phone.host.destroyed(1, true);
    phone.host.create(2, 200, 100, 2.0);
    phone.follow();
    assert_eq!(phone.android.clip, None);
}

#[test]
fn a_finger_feels_each_effect_at_once_and_none_that_a_gone_view_left() {
    let (mut phone, _) = reader();
    for haptic in [
        Haptic::Tick,
        Haptic::LongPress,
        Haptic::Confirm,
        Haptic::Reject,
    ] {
        phone.app(|| window::haptic(haptic));
    }
    let effects = std::mem::take(&mut phone.android.effects);
    assert_eq!(effects, [TICK, LONG_PRESS, CONFIRM, REJECT]);
    phone.host.destroyed(1, false);
    phone.app(|| window::haptic(Haptic::Tick));
    phone.host.create(2, 200, 100, 2.0);
    phone.host.started(2);
    phone.follow();
    assert_eq!(phone.android.effects, []);
}

#[test]
fn the_screen_stays_on_only_for_a_live_request_in_a_view_that_is_seen() {
    let (mut phone, _) = reader();
    assert!(!phone.asks(wire::SCREEN_ON));
    let page = phone.app(window::inhibit_idle);
    phone.host.woke();
    assert!(phone.asks(wire::SCREEN_ON));
    phone.host.paused(1, true);
    assert!(phone.asks(wire::SCREEN_ON), "a dialog covers a part of it");

    phone.host.stopped(1);
    assert!(!phone.asks(wire::SCREEN_ON));
    phone.host.create(2, 200, 100, 2.0);
    assert!(!phone.asks(wire::SCREEN_ON));
    phone.host.started(2);
    assert!(phone.asks(wire::SCREEN_ON), "the new view takes it over");

    phone.host.stopped(2);
    drop(page);
    phone.host.started(2);
    assert!(!phone.asks(wire::SCREEN_ON), "the page closed meanwhile");
}

#[test]
fn a_page_with_a_limit_waits_only_where_the_display_is_faster() {
    let (mut phone, _) = reader();
    phone.app(|| ());
    assert!(!phone.asks(wire::LIMITED));
    let page = phone.app(|| window::limit_frame_rate(60.0));
    assert!(phone.asks(wire::LIMITED));
    let app = phone.host.app.as_mut().expect("an app");
    app.app().set_tick(|_| {});
    for (rate, waits) in [(60.0, false), (120.0, true), (59.94, false)] {
        phone.host.refresh_rate(rate);
        phone.host.canvas.redraw.set(true);
        phone.host.frame(1, 0);
        assert_eq!(!phone.asks(wire::FRAME), waits, "at {rate}");
    }
    drop(page);
    phone.host.woke();
    assert!(!phone.asks(wire::LIMITED));
}

#[test]
fn an_app_that_closes_lets_the_screen_go_off_and_still_copies() {
    let (mut phone, _) = reader();
    phone.app(|| {
        let awake = window::inhibit_idle();
        Owner::on_cleanup(move || drop(awake));
    });
    assert!(phone.asks(wire::SCREEN_ON));
    phone.app(|| {
        write("the last word");
        window::close();
    });
    assert!(phone.asks(wire::FINISH));
    assert!(!phone.asks(wire::SCREEN_ON));
    assert_eq!(phone.android.clip.as_deref(), Some("the last word"));

    phone.host.destroyed(1, true);
    phone.host.create(2, 200, 100, 2.0);
    phone.host.started(2);
    assert!(!phone.asks(wire::SCREEN_ON), "a new app asked for nothing");
}

#[test]
fn java_and_rust_agree_on_every_service() {
    let numbers = |source: &'static str, prefix: &str| -> BTreeMap<&str, i32> {
        source
            .lines()
            .filter_map(|line| {
                line.trim()
                    .trim_start_matches("pub(super) ")
                    .strip_prefix(prefix)
            })
            .filter_map(|line| line.trim_end_matches(';').split_once(" = "))
            .filter_map(|(name, value)| Some((name.trim_end_matches(": i32"), value.parse().ok()?)))
            .collect()
    };
    let rust = numbers(RUST, "const ");
    assert_eq!(rust.len(), 17, "a constant was added, or one is not read");
    assert_eq!(numbers(SERVICES, "static final int "), rust);
}

#[test]
fn the_mouse_pointer_has_the_shape_that_the_app_asks_for() {
    const HOVER: Motion<'_> = Motion {
        action: wire::HOVER,
        which: -1,
        buttons: 0,
        who: &[0, 3],
        times: &[0],
        axes: &[50.0, 50.0, 0.0, 0.0, 0.0],
    };
    let shape: Rc<RefCell<Option<RwSignal<Cursor>>>> = Rc::default();
    let kept = Rc::clone(&shape);
    let main = move || {
        let kept = Rc::clone(&kept);
        let view = move || {
            let cursor = RwSignal::new(Cursor::Text);
            kept.replace(Some(cursor.clone()));
            panel().cursor(move || Some(cursor.get()))
        };
        run::run(WindowOptions::default(), view).expect("the options are sound");
    };
    let mut host = Host::new(main, |_| {}).expect("a pair of sockets");
    let icon = |host: &Host| host.integers()[wire::ICON];
    host.create(1, 200, 100, 2.0);
    host.started(1);
    host.frame(1, 0);
    assert_eq!(icon(&host), -1, "no mouse is there yet");
    host.motion(1, HOVER);
    assert_eq!(icon(&host), 1008);

    let shapes = [
        (Cursor::Hidden, 0),
        (Cursor::Pointer, 1002),
        (Cursor::Hidden, 0),
        (Cursor::Default, -1),
        (Cursor::ColumnResize, 1014),
        (Cursor::RowResize, 1015),
        (Cursor::Resize(ResizeEdge::East), 1014),
        (Cursor::Resize(ResizeEdge::South), 1015),
        (Cursor::Resize(ResizeEdge::West), 1014),
        (Cursor::Resize(ResizeEdge::North), 1015),
        (Cursor::Resize(ResizeEdge::NorthEast), 1016),
        (Cursor::Resize(ResizeEdge::NorthWest), 1017),
        (Cursor::Resize(ResizeEdge::SouthWest), 1016),
        (Cursor::Resize(ResizeEdge::SouthEast), 1017),
    ];
    for (cursor, expected) in shapes {
        shape.borrow().as_ref().expect("the app runs").set(cursor);
        host.woke();
        host.frame(1, 0);
        assert_eq!(icon(&host), expected, "{cursor:?}");
    }

    host.stopped(1);
    host.create(2, 200, 100, 2.0);
    host.started(2);
    host.frame(2, 0);
    assert_eq!(icon(&host), -1, "the mouse has not come to the new view");
    host.motion(2, HOVER);
    assert_eq!(icon(&host), 1017);
}
