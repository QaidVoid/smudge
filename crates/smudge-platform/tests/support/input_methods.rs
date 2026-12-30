//! What an input method types into the fields of a desktop shell, on a
//! compositor that a check scripts.

use std::cell::RefCell;
use std::fs::File;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use crate::wayland::wayland_client;
use smudge_core::element::Placement;
use smudge_core::geometry::Size;
use smudge_core::input::ImePurpose;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Direction, pct, px};
use smudge_core::widget::panel;
use smudge_core::window::{self, Capability, WindowAttributes};
use smudge_platform::run_with;
use smudge_text::{CaretRange, TextAreaExt, TextInputExt, text_area, text_input};
use wayland_client::protocol::wl_seat::WlSeat as OwnSeat;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3},
    zwp_text_input_v3::{self, ContentHint, ContentPurpose, ZwpTextInputV3},
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};
use wayland_server::protocol::wl_pointer::ButtonState;
use wayland_server::protocol::wl_seat::WlSeat;
use wayland_server::protocol::wl_surface::WlSurface;
use wayland_server::{
    Client as Peer, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use crate::keys::{A, FAST, KEYMAP, QUIET, down, enter, overlay, send_keymap, up};
use crate::layers::{
    PLAIN, enter as point_at, exit, listen_for, offer, press, said, settle, shown, start_with,
    strip, wakes,
};
use crate::linux::{Check, this};
use crate::scripted::{Desk, Offer, Scripted};
use crate::server::{Client, Wayland, in_time, wait_for};

/// The most bytes that a client may send of its text.
const MOST: usize = 4000;

/// The checks of this module by their names.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "composed_text_that_comes_again_is_no_news",
        composed_text_that_comes_again_is_no_news,
    ),
    (
        "composed_text_shows_and_only_the_finished_one_counts",
        composed_text_shows_and_only_the_finished_one_counts,
    ),
    (
        "a_deletion_takes_whole_characters_that_the_input_method_knows",
        a_deletion_takes_whole_characters_that_the_input_method_knows,
    ),
    (
        "a_secret_is_not_told_and_not_deleted",
        a_secret_is_not_told_and_not_deleted,
    ),
    (
        "a_password_after_an_ordinary_field_is_told_as_one_without_its_text",
        a_password_after_an_ordinary_field_is_told_as_one_without_its_text,
    ),
    (
        "a_field_says_what_its_text_is_for",
        a_field_says_what_its_text_is_for,
    ),
    (
        "a_late_answer_for_another_field_is_dropped",
        a_late_answer_for_another_field_is_dropped,
    ),
    (
        "an_answer_to_an_old_state_holds_the_new_one_back",
        an_answer_to_an_old_state_holds_the_new_one_back,
    ),
    (
        "a_deletion_counted_in_an_old_text_is_refused",
        a_deletion_counted_in_an_old_text_is_refused,
    ),
    (
        "a_selection_that_is_too_long_is_not_told",
        a_selection_that_is_too_long_is_not_told,
    ),
    (
        "a_compositor_that_never_answers_hears_every_change",
        a_compositor_that_never_answers_hears_every_change,
    ),
    (
        "two_places_that_read_the_same_are_not_mixed_up",
        two_places_that_read_the_same_are_not_mixed_up,
    ),
    (
        "composed_text_goes_when_the_input_method_leaves",
        composed_text_goes_when_the_input_method_leaves,
    ),
    (
        "the_seat_that_composed_last_has_the_composition",
        the_seat_that_composed_last_has_the_composition,
    ),
    (
        "composed_text_ends_the_repeat_of_a_held_key",
        composed_text_ends_the_repeat_of_a_held_key,
    ),
    (
        "a_field_in_a_menu_outside_of_its_strip_composes",
        a_field_in_a_menu_outside_of_its_strip_composes,
    ),
    (
        "a_text_with_a_zero_byte_is_not_told",
        a_text_with_a_zero_byte_is_not_told,
    ),
    (
        "an_unfinished_answer_ends_with_its_field",
        an_unfinished_answer_ends_with_its_field,
    ),
    (
        "an_answer_to_a_commit_that_never_came_is_dropped",
        an_answer_to_a_commit_that_never_came_is_dropped,
    ),
    (
        "a_refused_deletion_leaves_the_selection",
        a_refused_deletion_leaves_the_selection,
    ),
    (
        "a_seat_that_lost_the_composition_does_not_finish_it",
        a_seat_that_lost_the_composition_does_not_finish_it,
    ),
    (
        "a_finished_word_counts_after_the_text_input_started_again",
        a_finished_word_counts_after_the_text_input_started_again,
    ),
    (
        "composed_text_leaves_the_repeat_of_a_later_key",
        composed_text_leaves_the_repeat_of_a_later_key,
    ),
    #[cfg(feature = "_devtools")]
    (
        "the_panel_of_the_devtools_takes_the_keys_from_the_input_method",
        the_panel_of_the_devtools_takes_the_keys_from_the_input_method,
    ),
    (
        "a_field_that_stays_the_same_wakes_nobody",
        a_field_that_stays_the_same_wakes_nobody,
    ),
    (
        "fields_take_keys_where_there_are_no_input_methods",
        fields_take_keys_where_there_are_no_input_methods,
    ),
    (
        "an_input_method_types_through_a_real_compositor",
        an_input_method_types_through_a_real_compositor,
    ),
];

/// The text input of a seat, as the compositor has it.
pub(crate) struct TextInput {
    pub(crate) object: ZwpTextInputV3,
    over: Option<WlSurface>,
    /// What the next commit changes.
    pending: Vec<String>,
    /// What each commit changed.
    pub(crate) commits: Vec<Vec<String>>,
}

impl TextInput {
    /// Says that whoever types with it types into `surface`.
    pub(crate) fn enter(&mut self, surface: &WlSurface) {
        self.object.enter(surface);
        self.over = Some(surface.clone());
    }
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Peer,
        new: New<ZwpTextInputManagerV3>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        init.init(new, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Desk>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, seat } = request {
            assert!(seat.is_alive(), "a text input belongs to a seat");
            desk.text_inputs.push(TextInput {
                object: init.init(id, seat),
                over: None,
                pending: Vec::new(),
                commits: Vec::new(),
            });
        }
    }
}

impl Dispatch<ZwpTextInputV3, WlSeat> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        object: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _: &WlSeat,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        use zwp_text_input_v3::Request;
        let mut each = desk.text_inputs.iter_mut();
        let one = each.find(|one| one.object == *object);
        let one = one.expect("a text input");
        let said = match request {
            Request::Enable => String::from("enable"),
            Request::Disable => String::from("disable"),
            Request::SetSurroundingText {
                text,
                cursor,
                anchor,
            } => {
                assert!(text.len() <= MOST, "{} bytes of text", text.len());
                for at in [cursor, anchor] {
                    let inside = text.is_char_boundary(at as usize);
                    assert!(inside, "{at} is inside a character");
                }
                format!("text {cursor} {anchor} {text}")
            }
            Request::SetTextChangeCause { cause } => {
                format!("cause {:?}", cause.into_result().expect("a known cause"))
            }
            Request::SetContentType { hint, purpose } => {
                let hint: ContentHint = hint.into_result().expect("known hints");
                let purpose: ContentPurpose = purpose.into_result().expect("a known purpose");
                let names: Vec<_> = hint.iter_names().map(|(name, _)| name).collect();
                format!("type {purpose:?} {}", names.join(" "))
            }
            Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => format!("area {x} {y} {width} {height}"),
            Request::Commit => {
                let changes = std::mem::take(&mut one.pending);
                return one.commits.push(changes);
            }
            _ => return,
        };
        one.pending.push(said);
    }
}

/// What an input method sends before it is done.
#[derive(Clone, Copy, Default)]
struct Answer {
    delete: (u32, u32),
    commit: &'static str,
    preedit: &'static str,
}

impl Answer {
    fn send(self, to: &ZwpTextInputV3) {
        let (before, after) = self.delete;
        if self.delete != (0, 0) {
            to.delete_surrounding_text(before, after);
        }
        if !self.commit.is_empty() {
            to.commit_string(Some(self.commit.to_owned()));
        }
        if !self.preedit.is_empty() {
            let end = self.preedit.len() as i32;
            to.preedit_string(Some(self.preedit.to_owned()), end, end);
        }
    }
}

fn commit(commit: &'static str) -> Answer {
    Answer {
        commit,
        ..Answer::default()
    }
}

fn preedit(preedit: &'static str) -> Answer {
    Answer {
        preedit,
        ..Answer::default()
    }
}

/// A client with text fields, and the compositor whose input method types there.
struct Talk {
    compositor: Scripted,
    client: Client,
    errors: PathBuf,
}

impl Talk {
    /// Starts the client whose fields have the focus one after the other, on a
    /// compositor that has input methods, for the check `name`. The input method is
    /// on the first field, which is called "a".
    fn start(name: &str) -> Talk {
        let talk = Talk::with(name, 1);
        talk.enter(0);
        talk.commits(0, 1);
        talk
    }

    /// Does what [`Talk::start`] does for as many `seats`, on no field yet.
    fn with(name: &str, seats: u32) -> Talk {
        let compositor = Scripted::start(
            name,
            Offer {
                seats,
                text_inputs: true,
                ..offer(&[PLAIN])
            },
        );
        send_keymap(&compositor, KEYMAP);
        let errors = compositor.write("errors", b"");
        let file = File::create(&errors).expect("the directory is writable");
        let client = match name {
            "menu-field" => "composes-in-a-menu",
            _ => "composes",
        };
        let client = start_with(&compositor, client, |command| {
            command.stderr(file);
            if name == "panel" {
                command.env("SMUDGE_DEVTOOLS", "1");
            }
        });
        shown(&compositor, 0);
        compositor.wait("no text input", move |desk| {
            (desk.text_inputs.len() == seats as usize).then_some(())
        });
        let mut talk = Talk {
            compositor,
            client,
            errors,
        };
        talk.settle();
        talk
    }

    fn settle(&mut self) {
        settle(&self.compositor, &mut self.client);
    }

    /// Tells the client `line`, and waits until it is done with it.
    fn say(&mut self, line: &str) {
        self.client.say(line);
        self.settle();
    }

    /// Returns what the client says of its fields until it settles.
    fn said(&mut self) -> Vec<String> {
        said(&self.compositor, &mut self.client)
    }

    fn enter(&self, which: usize) {
        self.enter_on(which, 0);
    }

    /// Puts the text input `which` on the surface numbered `at`.
    fn enter_on(&self, which: usize, at: usize) {
        self.compositor.with(move |desk| {
            let surface = desk.surfaces[at].object.clone();
            desk.text_inputs[which].enter(&surface);
        });
    }

    fn leave(&self, which: usize) {
        self.compositor.with(move |desk| {
            let one = &mut desk.text_inputs[which];
            let surface = one.over.take().expect("it is on a surface");
            one.object.leave(&surface);
        });
    }

    /// Sends the parts of `answer` without an end.
    fn begin(&self, which: usize, answer: Answer) {
        self.compositor
            .with(move |desk| answer.send(&desk.text_inputs[which].object));
    }

    /// Sends `answer` to the commit `serial`.
    fn answer(&self, which: usize, answer: Answer, serial: usize) {
        self.compositor.with(move |desk| {
            let object = &desk.text_inputs[which].object;
            answer.send(object);
            object.done(serial as u32);
        });
    }

    /// Sends `answer` to the newest commit, and waits until the client is done with
    /// it.
    fn reply(&mut self, answer: Answer) {
        let serial = self.serial(0);
        self.answer(0, answer, serial);
        self.settle();
    }

    /// Returns how many commits came.
    fn serial(&self, which: usize) -> usize {
        self.compositor
            .with(move |desk| desk.text_inputs[which].commits.len())
    }

    /// Returns the commits, once there are as many as `count`.
    fn commits(&self, which: usize, count: usize) -> Vec<Vec<String>> {
        self.compositor.wait("too few commits", move |desk| {
            let commits = &desk.text_inputs[which].commits;
            (commits.len() >= count).then(|| commits.clone())
        })
    }

    /// Returns what the last commit says that starts with `what`.
    fn last(&self, what: &str) -> Option<String> {
        let commits = self.commits(0, 1);
        let last = commits.last()?.iter();
        let mut each = last.filter_map(|one| one.strip_prefix(what));
        each.next().map(|rest| rest.trim().to_owned())
    }

    /// Returns how often the client reported something with `what` in it.
    fn reports(&self, what: &str) -> usize {
        let errors = std::fs::read_to_string(&self.errors).expect("it was written");
        errors.matches(what).count()
    }

    /// Returns the pixels that the surface shows.
    fn pixels(&self) -> Vec<u8> {
        self.compositor.with(|desk| {
            let picture = desk.surfaces[0].picture.as_ref();
            picture.expect("it shows something").pixels.clone()
        })
    }

    /// Waits until the surface shows `pixels`, between two blinks of the caret.
    fn shows(&self, what: &str, pixels: Vec<u8>) {
        self.compositor.wait(what, move |desk| {
            let picture = desk.surfaces[0].picture.as_ref()?;
            (picture.pixels == pixels).then_some(())
        });
    }

    fn finish(self) {
        assert!(self.client.finish());
    }
}

const REFUSED: &str = "nothing was deleted";
const ROUNDED: &str = "the whole character went";
const STALE: &str = "its text was dropped";

fn composed_text_shows_and_only_the_finished_one_counts() -> Result<(), String> {
    let mut talk = Talk::start("composes");
    let first = talk.commits(0, 1).remove(0);
    assert_eq!(first[0], "enable");
    assert_eq!(first[1], "text 0 0 ");
    assert_eq!(first[2], "type Normal Multiline");
    assert!(first[3].starts_with("area "));
    assert_eq!(first.len(), 4);

    let plain = talk.pixels();
    talk.reply(preedit("にほ"));
    assert_eq!(talk.last("text").as_deref(), Some("0 0"));
    assert_ne!(talk.last("area"), Some(first[3][5..].to_owned()));
    assert_eq!(talk.last("cause"), None);
    talk.reply(preedit(""));
    talk.shows("the canceled text is there still", plain);
    talk.reply(preedit("にほん"));
    assert_eq!(talk.said(), [""; 0]);

    let before = talk.serial(0);
    talk.answer(0, commit("日本"), before);
    assert_eq!(talk.client.line().as_deref(), Some("a 日本"));
    talk.commits(0, before + 1);
    talk.settle();
    assert_eq!(talk.serial(0), before + 1);
    assert_eq!(talk.last("text").as_deref(), Some("6 6 日本"));
    assert_eq!(talk.last("cause"), None);

    let both = Answer {
        commit: "語",
        preedit: "x",
        ..Answer::default()
    };
    let before = talk.serial(0);
    talk.answer(0, both, before);
    assert_eq!(talk.client.line().as_deref(), Some("a 日本語"));
    talk.settle();
    assert_eq!(talk.last("text").as_deref(), Some("9 9 日本語"));
    talk.reply(preedit(""));
    let before = talk.serial(0);
    talk.reply(Answer::default());
    assert_eq!(talk.serial(0), before);

    talk.say("a select 0 6");
    talk.reply(preedit("y"));
    talk.reply(commit("z"));
    talk.say("a print");
    assert_eq!(talk.last("text").as_deref(), Some("1 1 z語"));
    talk.finish();
    Ok(())
}

fn a_deletion_takes_whole_characters_that_the_input_method_knows() -> Result<(), String> {
    let mut talk = Talk::start("deletes");
    talk.say("a text ある日");
    assert_eq!(talk.last("text").as_deref(), Some("9 9 ある日"));
    assert_eq!(talk.last("cause").as_deref(), Some("Other"));
    talk.reply(Answer {
        delete: (9, 0),
        commit: "或る日",
        ..Answer::default()
    });
    assert_eq!(talk.last("text").as_deref(), Some("9 9 或る日"));
    assert_eq!(talk.reports(ROUNDED), 0);

    talk.reply(Answer {
        delete: (10, 0),
        commit: "!",
        ..Answer::default()
    });
    assert_eq!(talk.last("text").as_deref(), Some("10 10 或る日!"));
    assert_eq!(talk.reports(REFUSED), 1);
    talk.reply(Answer {
        delete: (0, 1),
        commit: "?",
        ..Answer::default()
    });
    assert_eq!(talk.last("text").as_deref(), Some("11 11 或る日!?"));
    assert_eq!(talk.reports(REFUSED), 1);

    talk.say("a select 3 6");
    talk.reply(Answer {
        delete: (1, 2),
        ..Answer::default()
    });
    assert_eq!(talk.last("text").as_deref(), Some("3 0 る!?"));
    assert_eq!(talk.reports(ROUNDED), 1);
    talk.finish();
    Ok(())
}

/// Deletes 3 bytes before the cursor of the field that has the focus, and commits
/// `text`.
fn deletes(text: &'static str) -> Answer {
    Answer {
        delete: (3, 0),
        commit: text,
        ..Answer::default()
    }
}

fn a_secret_is_not_told_and_not_deleted() -> Result<(), String> {
    let mut talk = Talk::start("secrets");
    for (field, kind) in [
        ("password", "Password SensitiveData"),
        ("card", "Normal SensitiveData Multiline"),
    ] {
        let before = talk.serial(0);
        talk.say(&format!("{field} text secret"));
        talk.say(&format!("{field} focus"));
        assert_eq!(talk.last("type").as_deref(), Some(kind));
        if field == "password" {
            talk.say("password show");
            assert_eq!(
                talk.last("type").as_deref(),
                Some("Normal SensitiveData"),
                "a password that shows is a secret still"
            );
        }
        let reports = talk.reports(REFUSED);
        talk.reply(deletes(""));
        talk.reply(deletes(""));
        assert_eq!(talk.reports(REFUSED), reports + 1);
        talk.said();
        talk.client.say(&format!("{field} print"));
        assert_eq!(
            talk.client.line().as_deref(),
            Some(&*format!("{field} secret"))
        );
        let commits = &talk.commits(0, before + 1)[before..];
        let told = |one: &String| one.starts_with("text");
        assert!(!commits.iter().flatten().any(told), "{commits:?}");
    }
    talk.finish();
    Ok(())
}

fn a_password_after_an_ordinary_field_is_told_as_one_without_its_text() -> Result<(), String> {
    let mut talk = Talk::start("password");
    talk.say("a text ordinary");
    talk.say("password text secret");
    let before = talk.serial(0);
    talk.say("password focus");
    let commits = talk.commits(0, before + 2);
    assert_eq!(commits[before], ["disable"]);
    let on = &commits[before + 1];
    assert_eq!(on[..2], ["enable", "type Password SensitiveData"]);
    assert!(on[2].starts_with("area ") && on.len() == 3, "{on:?}");
    talk.reply(commit("!"));
    let commits = &talk.commits(0, before + 3)[before..];
    assert!(!format!("{commits:?}").contains("secret"));
    talk.finish();
    Ok(())
}

fn a_field_says_what_its_text_is_for() -> Result<(), String> {
    let mut talk = Talk::start("purposes");
    for (field, kind) in [("phone", "Phone"), ("url", "Url")] {
        talk.say(&format!("{field} focus"));
        assert_eq!(talk.last("type").as_deref(), Some(kind));
    }
    talk.finish();
    Ok(())
}

fn a_late_answer_for_another_field_is_dropped() -> Result<(), String> {
    let mut talk = Talk::start("late");
    talk.say("a text abc");
    talk.say("b text def");
    talk.said();
    let old = talk.serial(0);
    talk.say("b focus");
    assert_eq!(talk.last("text").as_deref(), Some("3 3 def"));
    talk.answer(0, deletes("x"), old);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 1);

    let old = talk.serial(0);
    talk.begin(0, deletes(""));
    talk.settle();
    talk.say("a focus");
    talk.answer(0, commit("x"), old);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 2);
    talk.answer(0, commit("x"), old);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 2);
    talk.answer(0, commit("!"), talk.serial(0));
    assert_eq!(talk.client.line().as_deref(), Some("a abc!"));

    talk.settle();
    let serial = talk.serial(0);
    talk.compositor.with(move |desk| {
        desk.point(0, point_at(1, 20.0, 60.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        let object = &desk.text_inputs[0].object;
        commit("x").send(object);
        object.done(serial as u32);
    });
    assert_eq!(talk.said(), [""; 0], "the press came first");
    assert_eq!(talk.commits(0, serial + 2)[serial + 1][0], "enable");
    talk.finish();
    Ok(())
}

fn an_answer_to_an_old_state_holds_the_new_one_back() -> Result<(), String> {
    let mut talk = Talk::start("holds");
    talk.say("a text abc");
    let newest = talk.serial(0);
    talk.answer(0, commit("d"), newest - 1);
    assert_eq!(talk.said(), ["a abcd"]);
    talk.say("a text other");
    assert_eq!(talk.serial(0), newest);
    talk.answer(0, Answer::default(), newest);
    let commits = talk.commits(0, newest + 1);
    let released = &commits[newest];
    assert_eq!(released[..2], ["text 5 5 other", "cause Other"]);
    assert_eq!(commits.len(), newest + 1);

    talk.answer(0, commit("e"), newest);
    talk.settle();
    assert_eq!(talk.serial(0), newest + 1);
    talk.say("b focus");
    let commits = talk.commits(0, newest + 3);
    assert_eq!(commits[newest + 1], ["disable"]);
    assert_eq!(commits[newest + 2][0], "enable");
    talk.finish();
    Ok(())
}

fn a_deletion_counted_in_an_old_text_is_refused() -> Result<(), String> {
    for (name, back, text) in [("old", 1, "abcxyz!"), ("new", 0, "abc!")] {
        let mut talk = Talk::start(name);
        talk.say("a text abc");
        talk.say("a text abcxyz");
        talk.said();
        let serial = talk.serial(0) - back;
        talk.answer(0, deletes("!"), serial);
        assert_eq!(talk.client.line(), Some(format!("a {text}")));
        assert_eq!(talk.reports(REFUSED), back);
        talk.finish();
    }
    Ok(())
}

fn a_selection_that_is_too_long_is_not_told() -> Result<(), String> {
    let mut talk = Talk::start("selects");
    talk.say("a twice é");
    let text = talk.last("text").expect("the text around the caret");
    let rest = text
        .split_once(" ")
        .and_then(|(_, rest)| rest.split_once(" "));
    let sent = rest.expect("a text").1.len();
    assert!((MOST - 2..=MOST).contains(&sent), "{sent} bytes");

    let before = talk.serial(0);
    talk.say("a select 100 5000");
    let commits = talk.commits(0, before + 2);
    assert_eq!(commits[before], ["disable"]);
    assert_eq!(
        commits[before + 1][..2],
        ["enable", "type Normal Multiline"]
    );
    assert_eq!(commits.len(), before + 2);
    talk.said();
    talk.answer(0, deletes("x"), before + 2);
    assert_eq!(talk.client.line().as_deref(), Some("a 8001 bytes"));
    talk.settle();
    assert_eq!(talk.reports(REFUSED), 1);

    let commits = talk.commits(0, before + 4);
    assert_eq!(commits[before + 2], ["disable"]);
    assert_eq!(commits[before + 3][0], "enable");
    assert!(commits[before + 3][1].starts_with("text "));
    talk.finish();
    Ok(())
}

fn a_compositor_that_never_answers_hears_every_change() -> Result<(), String> {
    let mut talk = Talk::start("silent");
    let mut text = String::new();
    for at in 0..20 {
        text.push('x');
        talk.say(&format!("a text {text}"));
        let commits = talk.commits(0, at + 2);
        assert_eq!(commits.len(), at + 2, "one commit for each change");
        let said = format!("text {0} {0} {text}", at + 1);
        assert_eq!(commits[at + 1][..2], [said, String::from("cause Other")]);
    }
    talk.say("b text abc");
    talk.say("b focus");
    let commits = talk.commits(0, 23);
    assert_eq!(commits[21], ["disable"]);
    assert_eq!(commits[22][..2], ["enable", "text 3 3 abc"]);
    talk.said();
    talk.answer(0, deletes("!"), 3);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 1);

    for at in 0..10 {
        talk.say(&format!("b text abc{at}"));
    }
    talk.said();
    let newest = talk.commits(0, 33).len();
    assert_eq!(newest, 33);
    talk.answer(0, deletes("!"), 23);
    assert_eq!(talk.client.line().as_deref(), Some("b abc9!"));
    talk.settle();
    assert_eq!(talk.reports(REFUSED), 1);
    assert_eq!(talk.serial(0), newest);
    talk.answer(0, commit("?"), newest);
    let commits = talk.commits(0, newest + 1);
    assert_eq!(commits[newest][0], "text 6 6 abc9!?");
    assert!(commits[newest][1].starts_with("type "), "the cause is ours");
    talk.finish();
    Ok(())
}

fn two_places_that_read_the_same_are_not_mixed_up() -> Result<(), String> {
    for (name, back, bytes) in [("first", 1, 8000), ("second", 0, 7997)] {
        let mut talk = Talk::start(name);
        talk.say("a twice abcdefgh");
        let first = talk.last("text");
        talk.say("a at 6000");
        assert_eq!(talk.last("text"), first);
        talk.said();
        let serial = talk.serial(0) - back;
        talk.answer(0, deletes(""), serial);
        talk.settle();
        assert_eq!(talk.reports(REFUSED), back);
        talk.client.say("a print");
        talk.client.say("a where");
        let (_, said) = talk.client.until(|line| line.starts_with("a at"));
        assert_eq!(
            said,
            Some(format!("a at {} of {bytes}", 6000 - (8000 - bytes)))
        );
        talk.finish();
    }
    let mut talk = Talk::start("back");
    talk.say("a text abcdef");
    let old = talk.serial(0);
    talk.say("a at 2");
    talk.say("a at 6");
    talk.said();
    talk.answer(0, deletes(""), old);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(REFUSED), 1);
    talk.reply(preedit("x"));
    talk.answer(0, deletes(""), talk.serial(0));
    assert_eq!(talk.client.line().as_deref(), Some("a abc"));
    talk.finish();
    Ok(())
}

fn composed_text_goes_when_the_input_method_leaves() -> Result<(), String> {
    let mut talk = Talk::start("leaves");
    talk.say("a text abc");
    let plain = talk.pixels();
    let area = talk.last("area");
    talk.reply(preedit("composed"));
    assert_ne!(talk.last("area"), area);
    talk.said();
    let old = talk.serial(0);
    talk.begin(0, preedit("more"));
    talk.leave(0);
    talk.shows("the composed text is there still", plain.clone());
    talk.answer(0, commit("x"), old);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 1);
    talk.say("a text abcd");
    talk.say("a text abc");
    assert_eq!(talk.serial(0), old, "nobody listens");

    talk.enter(0);
    let commits = talk.commits(0, old + 1);
    assert_eq!(commits[old][..2], ["enable", "text 3 3 abc"]);
    talk.settle();
    assert_eq!(talk.serial(0), old + 1);
    talk.shows("the unfinished answer came", plain);
    talk.said();
    talk.answer(0, commit("x"), old);
    assert_eq!(talk.said(), [""; 0]);
    talk.answer(0, commit("y"), old + 1);
    assert_eq!(talk.client.line().as_deref(), Some("a abcy"));
    talk.settle();

    let before = talk.serial(0);
    talk.begin(0, preedit("more"));
    talk.leave(0);
    talk.settle();
    talk.say("b text def");
    talk.say("b focus");
    assert_eq!(talk.serial(0), before);
    talk.enter(0);
    let commits = talk.commits(0, before + 1);
    assert_eq!(commits[before][..2], ["enable", "text 3 3 def"]);
    talk.said();
    talk.answer(0, commit("!"), before + 1);
    assert_eq!(talk.client.line().as_deref(), Some("b def!"));
    talk.settle();
    let plain = talk.pixels();
    talk.reply(preedit("x"));
    talk.reply(preedit(""));
    talk.shows("what came before the end was shown", plain);
    talk.finish();
    Ok(())
}

fn the_seat_that_composed_last_has_the_composition() -> Result<(), String> {
    let mut talk = Talk::with("seats", 2);
    talk.enter(0);
    talk.enter(1);
    talk.commits(0, 1);
    talk.commits(1, 1);
    let plain = talk.pixels();
    talk.answer(0, preedit("one"), 1);
    talk.commits(0, 2);
    talk.commits(1, 2);
    talk.answer(1, Answer::default(), 2);
    talk.settle();
    assert_eq!((talk.serial(0), talk.serial(1)), (2, 2));

    talk.answer(1, preedit("two"), 2);
    let commits = talk.commits(0, 4);
    assert_eq!(commits[2], ["disable"]);
    assert_eq!(commits[3][0], "enable");
    talk.commits(1, 3);
    talk.answer(0, commit("late"), 2);
    talk.leave(0);
    talk.settle();
    assert_eq!(talk.reports(STALE), 1);
    talk.said();
    talk.answer(1, commit("two"), 3);
    assert_eq!(talk.client.line().as_deref(), Some("a two"));
    talk.say("a text ");
    talk.shows("another text", plain.clone());

    talk.enter(0);
    talk.commits(0, 5);
    talk.answer(0, preedit("gone"), 5);
    talk.commits(0, 6);
    talk.settle();
    assert_ne!(talk.pixels(), plain);
    talk.compositor.with(Desk::unplug_seat);
    talk.shows("the text of a seat that is gone", plain);
    talk.finish();
    Ok(())
}

fn composed_text_ends_the_repeat_of_a_held_key() -> Result<(), String> {
    let mut talk = Talk::start("repeat");
    talk.compositor.with(|desk| {
        desk.change_rate(FAST);
        desk.type_at(0, enter(&[]));
        desk.type_at(0, down(A));
    });
    let (_, said) = talk.client.until(|line| line == "a aaa");
    assert!(said.is_some(), "the key repeats");
    talk.reply(preedit("composed"));
    talk.reply(commit("b"));
    let before = talk.said();
    thread::sleep(QUIET);
    assert_eq!(talk.said(), [""; 0], "after {before:?}");
    talk.compositor.with(|desk| desk.type_at(0, up(A)));
    talk.finish();
    Ok(())
}

/// The strip has no room for the menu, which is a surface of its own.
fn a_field_in_a_menu_outside_of_its_strip_composes() -> Result<(), String> {
    let mut talk = Talk::with("menu-field", 1);
    talk.compositor.with(|desk| {
        desk.point(0, point_at(20, 9.0, 5.0));
        desk.point(0, press(0x110, ButtonState::Pressed));
        desk.point(0, press(0x110, ButtonState::Released));
    });
    shown(&talk.compositor, 1);
    talk.compositor.with(|desk| {
        desk.type_at(1, |keyboard, surface| {
            keyboard.enter(23, surface, Vec::new());
        });
    });
    talk.enter_on(0, 1);
    talk.commits(0, 1);
    talk.settle();
    let area = talk.last("area").expect("the field has a caret");
    let area: Vec<_> = area.split(' ').map(number).collect();
    assert!(area[1] < 20, "{area:?} counts from the corner of the menu");
    talk.reply(preedit("に"));
    assert_eq!(talk.said(), [""; 0]);
    talk.reply(commit("日本"));
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.last("text").as_deref(), Some("6 6 日本"));
    talk.say("close");
    talk.leave(0);
    talk.settle();
    talk.finish();
    Ok(())
}

fn a_text_with_a_zero_byte_is_not_told() -> Result<(), String> {
    let mut talk = Talk::start("zero");
    talk.say("a text a\0bc");
    let commits = talk.commits(0, 3);
    assert_eq!(commits[1], ["disable"]);
    assert_eq!(commits[2][..2], ["enable", "type Normal Multiline"]);
    talk.said();
    talk.answer(0, deletes("x"), 3);
    assert_eq!(talk.client.line().as_deref(), Some("a a\0bcx"));
    talk.settle();
    assert_eq!(talk.reports(REFUSED), 1);
    talk.say("a text abc");
    assert_eq!(talk.last("text").as_deref(), Some("3 3 abc"));
    talk.finish();
    Ok(())
}

fn an_unfinished_answer_ends_with_its_field() -> Result<(), String> {
    let mut talk = Talk::start("unfinished");
    talk.begin(0, commit("old"));
    talk.settle();
    talk.say("b focus");
    talk.answer(0, Answer::default(), talk.serial(0));
    assert_eq!(talk.said(), [""; 0]);
    talk.answer(0, commit("new"), talk.serial(0));
    assert_eq!(talk.client.line().as_deref(), Some("b new"));
    talk.finish();
    Ok(())
}

fn an_answer_to_a_commit_that_never_came_is_dropped() -> Result<(), String> {
    let mut talk = Talk::start("never");
    talk.say("a text abc");
    talk.said();
    let serial = talk.serial(0);
    talk.answer(0, commit("x"), serial + 1);
    assert_eq!(talk.said(), [""; 0]);
    assert_eq!(talk.reports(STALE), 1);
    talk.answer(0, deletes("d"), serial);
    assert_eq!(talk.client.line().as_deref(), Some("a d"));
    talk.settle();
    assert_eq!(talk.reports(REFUSED), 0);
    talk.finish();
    Ok(())
}

fn a_refused_deletion_leaves_the_selection() -> Result<(), String> {
    let mut talk = Talk::start("refused");
    talk.say("a text abc");
    let old = talk.serial(0);
    talk.say("a text XYZ");
    talk.say("a select 0 3");
    talk.said();
    talk.answer(0, deletes("q"), old);
    assert_eq!(talk.client.line().as_deref(), Some("a XYZq"));
    talk.reply(Answer::default());
    assert_eq!(talk.last("text").as_deref(), Some("4 4 XYZq"));

    talk.say("a select 0 4");
    let composes = Answer {
        delete: (3, 0),
        preedit: "p",
        ..Answer::default()
    };
    talk.reply(composes);
    assert_eq!(talk.said(), [""; 0]);
    talk.reply(commit("p"));
    talk.client.say("a print");
    assert_eq!(talk.client.line().as_deref(), Some("a XYZqp"));
    assert_eq!(talk.reports(REFUSED), 1, "once for each stay");
    talk.finish();
    Ok(())
}

fn a_seat_that_lost_the_composition_does_not_finish_it() -> Result<(), String> {
    let mut talk = Talk::with("lost", 2);
    talk.enter(0);
    talk.enter(1);
    talk.commits(0, 1);
    talk.commits(1, 1);
    talk.answer(0, preedit("one"), 1);
    talk.commits(0, 2);
    talk.commits(1, 2);
    talk.settle();
    talk.compositor.with(|desk| {
        let [first, second] = [0, 1].map(|at| &desk.text_inputs[at].object);
        preedit("two").send(second);
        second.done(2);
        commit("old").send(first);
        first.done(2);
        commit("older").send(first);
    });
    assert_eq!(talk.said(), [""; 0]);
    talk.commits(0, 4);
    talk.answer(0, Answer::default(), 4);
    talk.answer(0, commit("late"), 2);
    assert_eq!(talk.said(), [""; 0]);
    talk.answer(1, commit("two"), talk.serial(1));
    assert_eq!(talk.client.line().as_deref(), Some("a two"));
    talk.finish();
    Ok(())
}

fn a_finished_word_counts_after_the_text_input_started_again() -> Result<(), String> {
    let mut talk = Talk::start("again");
    talk.say("a twice abcdefgh");
    talk.say("a select 100 5000");
    talk.said();
    let old = talk.serial(0);
    talk.answer(0, preedit("w"), old);
    assert_eq!(talk.client.line().as_deref(), Some("a 3100 bytes"));
    let commits = talk.commits(0, old + 2);
    assert_eq!(commits[old + 1][0], "enable");
    talk.answer(0, preedit("wo"), old);
    talk.settle();
    assert_eq!(talk.reports(STALE), 1);
    talk.answer(0, deletes("word"), old);
    assert_eq!(talk.client.line().as_deref(), Some("a 3104 bytes"));
    talk.settle();
    assert_eq!(talk.reports(REFUSED), 1);
    talk.finish();
    Ok(())
}

fn composed_text_leaves_the_repeat_of_a_later_key() -> Result<(), String> {
    let talk = Talk::start("later");
    talk.compositor.with(|desk| {
        desk.change_rate(FAST);
        desk.type_at(0, enter(&[]));
        let object = &desk.text_inputs[0].object;
        for text in ["x", ""] {
            preedit(text).send(object);
            object.done(1);
        }
        desk.type_at(0, down(A));
    });
    let (_, said) = talk.client.until(|line| line == "a aaa");
    assert!(said.is_some(), "the key repeats");
    talk.compositor.with(|desk| desk.type_at(0, up(A)));
    talk.finish();
    Ok(())
}

#[cfg(feature = "_devtools")]
fn the_panel_of_the_devtools_takes_the_keys_from_the_input_method() -> Result<(), String> {
    let mut talk = Talk::start("panel");
    talk.say("a text abc");
    talk.reply(preedit("x"));
    talk.said();
    let click = |talk: &mut Talk, x, y| {
        talk.compositor.with(move |desk| {
            desk.point(0, point_at(1, x, y));
            desk.point(0, press(0x110, ButtonState::Pressed));
            desk.point(0, press(0x110, ButtonState::Released));
        });
        talk.settle();
    };
    let before = talk.serial(0);
    click(&mut talk, 40.0, 150.0);
    let commits = talk.commits(0, before + 1);
    assert_eq!(commits[before..], [["disable"]]);
    talk.answer(0, commit("y"), before);
    talk.answer(0, commit("z"), before + 1);
    assert_eq!(talk.said(), [""; 0]);
    talk.finish();
    Ok(())
}

/// An input method that answers each commit with the text it composes would never stop.
fn composed_text_that_comes_again_is_no_news() -> Result<(), String> {
    let mut talk = Talk::start("again");
    talk.reply(preedit("ka"));
    let commits = talk.serial(0);
    talk.reply(preedit("ka"));
    assert_eq!(talk.serial(0), commits, "the same text is news");
    talk.reply(preedit("kan"));
    assert!(talk.serial(0) > commits, "another text is no news");

    talk.say("a text other");
    let commits = talk.serial(0);
    talk.reply(preedit("kan"));
    assert!(talk.serial(0) > commits, "the text does not show again");
    talk.finish();
    Ok(())
}

fn a_field_that_stays_the_same_wakes_nobody() -> Result<(), String> {
    let talk = Talk::start("idle");
    thread::sleep(Duration::from_millis(300));
    let commits = talk.serial(0);
    let before = wakes(&talk.client);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(wakes(&talk.client), before);

    let frames = |desk: &Desk| desk.surfaces[0].presents.len();
    talk.compositor.with(|desk| desk.type_at(0, enter(&[])));
    let before = talk.compositor.with(move |desk| frames(desk));
    talk.compositor.wait("the caret stands still", move |desk| {
        (frames(desk) > before + 2).then_some(())
    });
    assert_eq!(talk.serial(0), commits, "a blink is no news");
    talk.finish();
    Ok(())
}

fn fields_take_keys_where_there_are_no_input_methods() -> Result<(), String> {
    let compositor = Scripted::start("none", offer(&[PLAIN]));
    send_keymap(&compositor, KEYMAP);
    let mut client = start_with(&compositor, "composes", |_| {});
    shown(&compositor, 0);
    let before = said(&compositor, &mut client);
    assert_eq!(
        before.first().map(String::as_str),
        Some("input methods false")
    );
    compositor.with(|desk| {
        desk.type_at(0, enter(&[]));
        desk.type_at(0, down(A));
        desk.type_at(0, up(A));
    });
    assert_eq!(client.line().as_deref(), Some("a a"));
    assert!(client.finish());
    Ok(())
}

/// An input method on a real compositor, and what that told it.
#[derive(Default)]
struct Method {
    active: bool,
    /// The text around the cursor, the cursor and the anchor.
    text: Option<(String, u32, u32)>,
    purpose: Option<ContentPurpose>,
    /// How many states came, which is the serial of the last one.
    states: u32,
}

wayland_client::delegate_noop!(Method: ZwpInputMethodManagerV2);
wayland_client::delegate_noop!(Method: ignore OwnSeat);

impl wayland_client::Dispatch<ZwpInputMethodV2, ()> for Method {
    fn event(
        method: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        match event {
            Event::Activate => {
                *method = Method {
                    active: true,
                    states: method.states,
                    ..Method::default()
                };
            }
            Event::Deactivate => method.active = false,
            Event::SurroundingText {
                text,
                cursor,
                anchor,
            } => method.text = Some((text, cursor, anchor)),
            Event::ContentType { purpose, .. } => {
                let purpose = purpose.into_result().expect("a known purpose") as u32;
                method.purpose = ContentPurpose::try_from(purpose).ok();
            }
            Event::Done => method.states += 1,
            Event::Unavailable => panic!("another input method is there"),
            _ => {}
        }
    }
}

fn an_input_method_types_through_a_real_compositor() -> Result<(), String> {
    let session = Wayland::start(
        "input-method",
        &[
            ("zwlr_layer_shell_v1", 4),
            ("zwp_text_input_manager_v3", 1),
            ("zwp_input_method_manager_v2", 1),
        ],
    )?;
    let (connection, globals) = session.own();
    let mut queue = connection.new_event_queue::<Method>();
    let handle = queue.handle();
    let seat: OwnSeat = globals.bind(&handle, 1..=1, ()).expect("a seat");
    let all: ZwpInputMethodManagerV2 = globals.bind(&handle, 1..=1, ()).expect("it is offered");
    let object = all.get_input_method(&seat, &handle, ());
    let mut method = Method::default();
    let mut told = |what: &str, ready: &dyn Fn(&Method) -> bool| {
        let states = wait_for(|| {
            in_time(connection, || queue.roundtrip(&mut method)).expect("the compositor answers");
            (method.active && ready(&method)).then_some(method.states)
        });
        states.unwrap_or_else(|| panic!("the input method hears nothing of {what}"))
    };
    let around = |text: &'static str| {
        move |method: &Method| {
            let end = text.len() as u32;
            method.text == Some((text.to_owned(), end, end))
        }
    };

    let mut client = Client::start(session.client(&this("composes")));
    let (_, supports) = client.until(|line| line.starts_with("input methods"));
    assert_eq!(supports.as_deref(), Some("input methods true"));
    told("the first field", &around(""));
    client.say("a text ある日");
    assert_eq!(client.line().as_deref(), Some("a ある日"));
    let state = told("the text", &around("ある日"));
    object.delete_surrounding_text(9, 0);
    object.commit_string(String::from("或る日"));
    object.set_preedit_string(String::from("x"), 1, 1);
    object.commit(state);
    let state = told("its own text", &around("或る日"));
    assert_eq!(client.line().as_deref(), Some("a 或る日"));
    object.commit_string(String::from("!"));
    object.commit(state);
    told("what it finished", &around("或る日!"));
    assert_eq!(client.line().as_deref(), Some("a 或る日!"));

    client.say("password text secret");
    assert_eq!(client.line().as_deref(), Some("password secret"));
    client.say("password focus");
    let state = told("the password", &|method| {
        method.purpose == Some(ContentPurpose::Password) && method.text.is_none()
    });
    object.commit_string(String::from("!"));
    object.commit(state);
    in_time(connection, || queue.roundtrip(&mut method)).expect("the compositor answers");
    assert_eq!(client.line().as_deref(), Some("password secret!"));
    assert_eq!(method.text, None);
    assert!(client.finish());
    Ok(())
}

/// A text field that the check changes by its `name`.
struct Field {
    name: &'static str,
    text: RwSignal<String>,
    selection: RwSignal<CaretRange>,
}

impl Field {
    fn new(name: &'static str) -> Field {
        let field = Field {
            name,
            text: RwSignal::new(String::new()),
            selection: RwSignal::new(CaretRange::at(0)),
        };
        let text = field.text.clone();
        let mut last = String::new();
        RenderEffect::new(move || {
            let now = text.get();
            if now != last {
                say(name, &now);
                last = now;
            }
        });
        field
    }

    /// Puts `text` into the field, with the caret at `at`.
    fn write(&self, text: String, at: usize) {
        self.text.set(text);
        self.selection.set(CaretRange::at(at));
    }
}

/// Prints the `text` of the field `name`, or only its length when it is long.
fn say(name: &str, text: &str) {
    match text.len() {
        0..100 => println!("{name} {text}"),
        long => println!("{name} {long} bytes"),
    }
}

/// Runs a strip with a button that opens a text field below it.
fn field_in_a_menu() -> ExitCode {
    let open = RwSignal::new(false);
    let shown = open.clone();
    let build = move || {
        let text = Field::new("menu").text;
        let list = move || {
            text_input(text.clone())
                .width(px(120.0))
                .height(px(30.0))
                .focus_when(|| true)
        };
        let opens = shown.clone();
        panel()
            .width(px(60.0))
            .height(px(32.0))
            .on_press(move || opens.set(true))
            .overlay(shown, Placement::Below, list)
    };
    let hears = move |line: &str| {
        let closes = line == "close";
        if closes {
            open.set(false);
        }
        closes
    };
    exit(run_with(strip(), build, move |_| listen_for(hears)))
}

/// Runs as the client `name`, if it is one of this module.
pub(crate) fn client(name: &str) -> Option<ExitCode> {
    if name == "composes-in-a-menu" {
        return Some(field_in_a_menu());
    }
    let window = match name {
        "composes" => overlay(),
        "composes-in-a-window" => WindowAttributes::new(),
        _ => return None,
    };
    let window = window.size(Size::new(300.0, 200.0));
    let focused = RwSignal::new("a");
    let masked = RwSignal::new(true);
    let fields: Rc<RefCell<Vec<Field>>> = Rc::default();
    let (all, focus, mask) = (Rc::clone(&fields), focused.clone(), masked.clone());
    let build = move || {
        println!(
            "input methods {}",
            window::supports(Capability::InputMethod)
        );
        let names = ["a", "b", "card", "password", "phone", "url"];
        *fields.borrow_mut() = names.map(Field::new).into();
        let fields = fields.borrow();
        let area = |at: usize| {
            let (name, focused) = (names[at], focused.clone());
            text_area(fields[at].text.clone())
                .selection(fields[at].selection.clone())
                .sensitive(name == "card")
                .focus_when(move || focused.get() == name)
                .width(px(280.0))
                .height(px(40.0))
        };
        let password = text_input(fields[3].text.clone())
            .password(move || masked.get())
            .width(px(280.0))
            .focus_when({
                let focused = focused.clone();
                move || focused.get() == "password"
            });
        let line = |at: usize, purpose| {
            let (name, focused) = (names[at], focused.clone());
            text_input(fields[at].text.clone())
                .purpose(purpose)
                .focus_when(move || focused.get() == name)
        };
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .direction(Direction::Column)
            .child(area(0))
            .child(area(1))
            .child(area(2))
            .child(password)
            .child(line(4, ImePurpose::Phone))
            .child(line(5, ImePurpose::Url))
    };
    let hears = move |line: &str| {
        let mut words = line.splitn(3, ' ');
        let name = words.next().unwrap_or_default();
        let all = all.borrow();
        let Some(field) = all.iter().find(|field| field.name == name) else {
            return false;
        };
        let what = words.next().unwrap_or_default();
        let rest = words.next().unwrap_or_default();
        match what {
            "text" => field.write(rest.to_owned(), rest.len()),
            "twice" => field.write(rest.repeat(8000 / rest.len()), 2000),
            "at" => field.selection.set(CaretRange::at(number(rest))),
            "select" => {
                let (anchor, caret) = rest.split_once(' ').expect("two ends");
                field
                    .selection
                    .set(CaretRange::new(number(anchor), number(caret)));
            }
            "focus" => focus.set(field.name),
            "show" => mask.set(false),
            "print" => say(name, &field.text.get()),
            "where" => {
                let (caret, bytes) = (field.selection.get().caret, field.text.get().len());
                println!("{name} at {caret} of {bytes}");
            }
            _ => return false,
        }
        true
    };
    let ended = run_with(window, build, move |_| listen_for(hears));
    Some(exit(ended))
}

fn number(text: &str) -> usize {
    text.parse().expect("a number")
}
