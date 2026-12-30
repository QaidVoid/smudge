//! The dialogs by keyboard and mouse, and the room they take.

use std::cell::RefCell;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dialog::args::{Call, Request, parse};
use dialog::view::{Answer, Ending, dialog, prepare, window};
use smudge::core::input::{Key, Modifiers};
use smudge::prelude::*;
use smudge_test::Harness;

/// A dialog and where it leaves its ending.
struct Shown {
    harness: Harness,
    answer: Answer,
    size: Size,
}

fn show(arguments: &[&str]) -> Shown {
    show_with(arguments, std::io::empty())
}

/// Shows the dialog that `arguments` ask for, whose task writes to `input`.
fn show_with(arguments: &[&str], input: impl Read + Send + 'static) -> Shown {
    TextSystem::bundled_only().install();
    let words = arguments.iter().map(Into::into);
    let Ok(Request::Show(call)) = parse(words) else {
        panic!("{arguments:?} asks for no dialog");
    };
    let (call, answer): (Rc<Call>, _) = (call.into(), Answer::default());
    let (built, ending) = (Rc::clone(&call), answer.clone());
    let input = RefCell::new(Some(input));
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        let input = input.take().expect("the dialog is built once");
        dialog(&built, input, &ending)
    });
    let options = window(&call);
    let app = harness.app();
    app.configure(move |app| prepare(app, &call));
    let wanted = app.wanted_size(options.window.size);
    let least = options.window.min_size.unwrap_or_default();
    let size = Size::new(
        wanted.width.max(least.width),
        wanted.height.max(least.height),
    );
    harness.app().set_viewport(size, 1.0);
    harness.settle();
    Shown {
        harness,
        answer,
        size,
    }
}

impl Shown {
    fn press(&mut self, keys: &[Key]) -> &mut Shown {
        for key in keys {
            self.harness.press_key(key.clone());
            self.harness.settle();
        }
        self
    }

    fn bounds(&mut self, selector: &str) -> Rect {
        let found = self.harness.find(selector).expect(selector);
        let nodes = self.harness.app().semantics_nodes();
        let node = nodes.iter().find(|node| node.id == found.node);
        node.expect(selector).bounds
    }

    fn middle(&mut self, selector: &str) -> Point {
        let bounds = self.bounds(selector);
        Point {
            x: (bounds.x0 + bounds.x1) / 2.0,
            y: (bounds.y0 + bounds.y1) / 2.0,
        }
    }

    #[track_caller]
    fn answers(&self, values: &[&str]) {
        let values = values.iter().map(|value| String::from(*value)).collect();
        assert_eq!(self.answer.get(), Some(Ending::Accepted(values)));
    }
}

#[test]
fn enter_accepts_every_dialog_as_it_opens() {
    for (arguments, values) in [
        (&["--info", "Hello"][..], &[][..]),
        (&["--question", "Go on?"], &[]),
        (&["--entry", "--entry-text", "Ada"], &["Ada"]),
        (&["--password"], &[""]),
        (&["--list", "one", "two"], &["one"]),
        (&["--list", "--multiple", "one", "two"], &[]),
        (&["--calendar", "--date=2026-03-09"], &["2026-03-09"]),
        (&["--scale", "--value=7"], &["7"]),
        (&["--color", "--start=#336699"], &["#336699"]),
        (&["--forms", "--add-entry=Name"], &[""]),
    ] {
        let mut shown = show(arguments);
        assert_eq!(shown.answer.get(), None, "{arguments:?}");
        shown.press(&[Key::Enter]).answers(values);
    }
}

#[test]
fn enter_accepts_a_task_only_when_it_is_done() {
    let (task, input) = UnixStream::pair().expect("a pair of sockets");
    let mut shown = show_with(&["--progress", "--no-cancel"], input);
    shown.press(&[Key::Enter]);
    assert_eq!(shown.answer.get(), None);
    drop(task);
    let end = Instant::now() + Duration::from_secs(10);
    while shown.answer.get().is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
        shown.press(&[Key::Enter]);
    }
    shown.answers(&[]);
}

#[test]
fn escape_cancels_every_dialog_that_asks() {
    for arguments in [
        &["--question", "Go on?"][..],
        &["--entry"],
        &["--password"],
        &["--progress", "Copying"],
        &["--list", "one", "two"],
        &["--calendar"],
        &["--scale"],
        &["--color"],
        &["--forms", "--add-entry=Name"],
    ] {
        let mut shown = show(arguments);
        shown.press(&[Key::Escape]);
        assert_eq!(shown.answer.get(), Some(Ending::Canceled), "{arguments:?}");
    }
}

#[test]
fn the_first_field_takes_what_is_typed() {
    let mut shown = show(&["--entry"]);
    shown.harness.type_text("Ada");
    shown.press(&[Key::Enter]).answers(&["Ada"]);

    let mut shown = show(&["--forms", "--add-entry=Name", "--add-password=Secret"]);
    shown.harness.type_text("Ada");
    shown.press(&[Key::Tab]);
    shown.harness.type_text("tulip");
    shown.press(&[Key::Enter]).answers(&["Ada", "tulip"]);
}

#[test]
fn the_keys_go_to_the_part_that_chooses() {
    let mut days = show(&["--calendar", "--date=2026-03-09"]);
    days.press(&[Key::ArrowRight, Key::Enter]);
    assert_eq!(days.answer.get(), None, "this Enter picks the day");
    days.press(&[Key::Enter]).answers(&["2026-03-10"]);

    let mut scale = show(&["--scale", "--value=7"]);
    scale.press(&[Key::ArrowRight, Key::Enter]).answers(&["8"]);

    let mut list = show(&["--list", "one", "two", "three"]);
    list.press(&[Key::ArrowDown, Key::Enter]).answers(&["two"]);

    let mut several = show(&["--list", "--multiple", "one", "two", "three"]);
    several.press(&[Key::End, Key::Space, Key::Home, Key::Space, Key::Enter]);
    several.answers(&["one", "three"]);
}

#[test]
fn a_typed_number_and_a_typed_color_are_the_answer() {
    let select_all = |shown: &mut Shown| {
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let all = Key::Character("a".into());
        shown.harness.press_key_with(all, control);
    };
    let arguments = ["--scale", "--max-value=2", "--step=0.25"];
    let mut scale = show(&arguments);
    scale.press(&[Key::Tab]);
    select_all(&mut scale);
    scale.harness.type_text("1.5");
    scale.press(&[Key::Enter]).answers(&["1.50"]);

    let mut scale = show(&arguments);
    scale.press(&[Key::Tab]);
    select_all(&mut scale);
    scale.harness.type_text("0.75");
    let button = scale.middle("role:button[OK]");
    scale.harness.click(button);
    scale.answers(&["0.75"]);

    let mut color = show(&["--color"]);
    color.press(&[Key::Tab, Key::Tab, Key::Tab]);
    select_all(&mut color);
    color.harness.type_text("#0a141e");
    color.press(&[Key::Enter]).answers(&["#0a141e"]);
}

#[test]
fn a_question_can_have_no_as_its_default() {
    let mut shown = show(&["--question", "Delete all?", "--default-cancel"]);
    shown.press(&[Key::Enter]);
    assert_eq!(shown.answer.get(), Some(Ending::Canceled));
}

#[test]
fn a_task_without_a_way_to_cancel_ignores_escape() {
    let mut shown = show(&["--progress", "--no-cancel"]);
    shown.press(&[Key::Escape]);
    assert_eq!(shown.answer.get(), None);
    assert!(shown.harness.find("role:button[Cancel]").is_err());
}

#[test]
fn a_second_click_on_a_row_accepts_it() {
    let mut shown = show(&["--list", "one", "two", "three"]);
    let middle = shown.middle("text:two");
    shown.harness.click(middle);
    assert_eq!(shown.answer.get(), None);
    shown.harness.click(middle);
    shown.answers(&["two"]);
}

#[test]
fn the_window_fits_its_content_up_to_a_limit() {
    let short = show(&["--info", "Hello"]).size;
    let words = "A sentence of several words. ".repeat(12);
    let long = show(&["--info", &words]).size;
    let endless = show(&["--info", &words.repeat(40)]).size;
    assert!(short.width >= 320.0 && short.height < 160.0, "{short:?}");
    assert!(
        long.width > short.width && long.height > short.height,
        "{long:?}"
    );
    assert_eq!(endless.height, 600.0);
    let rows: Vec<String> = (0..10_000).map(|row| row.to_string()).collect();
    let mut list = vec!["--list"];
    list.extend(rows.iter().map(|row| &**row));
    let height = show(&list).size.height;
    assert!(height < 500.0, "{height}");
    let mut own = show(&["--info", "Hello", "--width=500", "--height=300"]);
    assert_eq!(own.size, Size::new(500.0, 300.0));
    let button = own.bounds("role:button[OK]");
    assert_eq!(
        (button.x1, button.y1),
        (480.0, 280.0),
        "it stays in the corner"
    );
}

#[test]
fn a_text_too_long_for_the_window_leaves_the_buttons_in_it() {
    let mut shown = show(&["--info", &"Many lines\n".repeat(200)]);
    let bounds = shown.bounds("role:button[OK]");
    assert!(
        bounds.y1 <= shown.size.height && bounds.height() > 20.0,
        "{bounds:?}"
    );
}
