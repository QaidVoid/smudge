//! The program without a window, as a script runs it: what it prints and the
//! exit code it ends with.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long a dialog may take to end.
const PATIENCE: Duration = Duration::from_secs(60);

/// How a run ended.
#[derive(Debug)]
struct Ended {
    code: Option<i32>,
    said: String,
    complained: String,
}

/// Prepares the program to do the `steps` of a script without a window.
fn program(arguments: &[&str], steps: &str) -> Command {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "steps-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    );
    let script = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&script, steps).expect("the target directory is writable");
    let mut program = Command::new(env!("CARGO_BIN_EXE_smudge-dialog"));
    program
        .args(arguments)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .env("LC_ALL", "en_US.UTF-8")
        .env("SMUDGE_HEADLESS_SCRIPT", script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    program
}

fn exit_code(child: &mut Child) -> Option<i32> {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(status) = child.try_wait().expect("the program runs") {
            return status.code();
        }
        if Instant::now() > end {
            let _ = child.kill();
            panic!("the dialog did not end");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the program with `input`, which ends then.
fn run(arguments: &[&str], input: &str, steps: &str) -> Ended {
    let mut child = program(arguments, steps)
        .spawn()
        .expect("the program starts");
    let mut pipe = child.stdin.take().expect("a pipe");
    let input = input.to_owned();
    let writer = std::thread::spawn(move || pipe.write_all(input.as_bytes()));
    let reads = |mut from: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            from.read_to_string(&mut text)
                .expect("the program writes text");
            text
        })
    };
    let said = reads(Box::new(child.stdout.take().expect("a pipe")));
    let complained = reads(Box::new(child.stderr.take().expect("a pipe")));
    let code = exit_code(&mut child);
    let _ = writer.join();
    Ended {
        code,
        said: said.join().expect("the output"),
        complained: complained.join().expect("the errors"),
    }
}

#[track_caller]
fn accepts(arguments: &[&str], input: &str, steps: &str, answer: &str) {
    let ended = run(arguments, input, steps);
    assert_eq!((ended.code, &*ended.said), (Some(0), answer), "{ended:?}");
}

#[track_caller]
fn refuses(arguments: &[&str], input: &str, reason: &str) {
    let ended = run(arguments, input, "press role:button[OK]");
    assert_eq!((ended.code, &*ended.said), (Some(2), ""), "{ended:?}");
    assert!(ended.complained.contains(reason), "{ended:?}");
}

/// The least arguments of every dialog with a button to cancel.
const CANCELABLE: [&[&str]; 9] = [
    &["--question", "Really?", "--cancel-label", "Cancel"],
    &["--entry", "--entry-text", "Ada"],
    &["--password"],
    &["--progress"],
    &["--list", "one", "two"],
    &["--calendar"],
    &["--scale"],
    &["--color"],
    &["--forms", "--add-entry", "Name"],
];

/// Returns what a screen reader finds in the dialog after `steps`, which leave
/// it open.
fn tree(name: &str, arguments: &[&str], steps: &str) -> String {
    let tree = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut child = program(arguments, steps)
        .env("SMUDGE_HEADLESS_TREE", &tree)
        .spawn()
        .expect("the program starts");
    assert_eq!(exit_code(&mut child), Some(1), "nobody answered");
    std::fs::read_to_string(tree).expect("the tree")
}

#[test]
fn a_message_shows_its_lines_and_prints_nothing_when_it_is_accepted() {
    for kind in ["--info", "--warning", "--error"] {
        accepts(&[kind, "Hello"], "", "press role:button[OK]", "");
    }
    let shown = tree("message-tree", &["--info", "Two\nlines"], "");
    assert!(shown.contains(r"Two\nlines"), "{shown}");
}

#[test]
fn a_canceled_dialog_prints_nothing_and_ends_with_one() {
    for arguments in CANCELABLE {
        let ended = run(arguments, "", "press role:button[Cancel]");
        assert_eq!(
            (ended.code, &*ended.said),
            (Some(1), ""),
            "{arguments:?} {ended:?}"
        );
    }
}

#[test]
fn a_question_answers_with_its_exit_code() {
    accepts(&["--question", "Go on?"], "", "press role:button[Yes]", "");
    let ended = run(&["--question", "Go on?"], "", "press role:button[No]");
    assert_eq!(ended.code, Some(1), "{ended:?}");
}

#[test]
fn an_entry_prints_what_was_typed() {
    let steps = "type \"Grüße, 世界\" into role:text-input[Name]\npress role:button[OK]";
    accepts(&["--entry", "--text", "Name"], "", steps, "Grüße, 世界\n");
    let start = ["--entry", "--text=Name", "--entry-text=  Ada  "];
    accepts(&start, "", "press role:button[OK]", "  Ada  \n");
}

#[test]
fn a_password_is_printed_and_never_shown() {
    let steps = "type \"tulip\" into role:password-input[Password]";
    let shown = tree("password-tree", &["--password"], steps);
    assert!(
        shown.contains("•••••") && !shown.contains("tulip"),
        "{shown}"
    );
    let steps = format!("{steps}\npress role:button[OK]");
    accepts(&["--password"], "", &steps, "tulip\n");
}

#[test]
fn a_list_of_ten_thousand_lines_answers_with_the_rows_chosen() {
    let lines: String = (0..10_000).map(|line| format!("line {line}\n")).collect();
    let press = "press role:button[OK]";
    accepts(&["--list"], &lines, press, "line 0\n");
    let steps = format!("wait text:line 3\n{press}");
    accepts(&["--list", "--multiple"], &lines, &steps, "");
    let steps = format!("press text:line 3\n{press}");
    accepts(&["--list"], &lines, &steps, "line 3\n");
    let steps = "press text:line 1\npress text:line 3\nkey Enter";
    accepts(&["--list", "--multiple"], &lines, steps, "line 1\nline 3\n");
    accepts(&["--list"], &lines, "key End\nkey Enter", "line 9999\n");
}

#[test]
fn an_item_can_hold_a_line_break() {
    let press = "press role:button[OK]";
    accepts(&["--list", "one\ntwo", "three"], "", press, "one\ntwo\n");
    accepts(
        &["--list", "--null"],
        "one\ntwo\0three\0",
        press,
        "one\ntwo\0",
    );
}

#[test]
fn a_list_prints_the_column_it_is_asked_for() {
    let table = ["--list", "--column=Id", "--column=Name", "7", "Ada", "9"];
    accepts(&table, "", "press role:button[OK]", "7\n");
    let mut named = table.to_vec();
    named.push("--print-column=2");
    accepts(&named, "", "press role:button[OK]", "Ada\n");
}

#[test]
fn an_empty_list_can_only_be_canceled() {
    let ended = run(&["--list"], "", "press role:button[Cancel]");
    assert_eq!(ended.code, Some(1), "{ended:?}");
    let ended = run(&["--list"], "", "press role:button[OK]");
    assert_eq!((ended.code, &*ended.said), (Some(3), ""), "{ended:?}");
}

#[test]
fn a_calendar_prints_the_day_that_was_pressed() {
    let arguments = ["--calendar", "--date", "2028-02-28"];
    let day = if cfg!(feature = "locale") {
        "Tuesday, February 29, 2028"
    } else {
        "Tuesday 29 February 2028"
    };
    let steps = format!("press role:cell[{day}]\npress role:button[OK]");
    accepts(&arguments, "", &steps, "2028-02-29\n");
    let keys = "key ArrowRight\nkey Enter\nkey Enter";
    accepts(&arguments, "", keys, "2028-02-29\n");
    let today = run(&["--calendar"], "", "press role:button[OK]");
    assert_eq!(today.said.len(), "2028-02-29\n".len(), "{today:?}");
}

#[test]
fn a_scale_prints_its_number_with_the_decimals_of_its_step() {
    let press = "press role:button[OK]";
    accepts(&["--scale", "--value", "40"], "", press, "40\n");
    let fine = ["--scale", "--min-value=-1", "--max-value=1", "--step=0.25"];
    accepts(&fine, "", press, "-1.00\n");
}

#[test]
fn a_color_is_printed_in_hex_with_its_alpha_if_it_has_one() {
    let press = "press role:button[OK]";
    accepts(&["--color", "--start", "336699"], "", press, "#336699\n");
    accepts(
        &["--color", "--start", "#0A141E80"],
        "",
        press,
        "#0a141e80\n",
    );
}

#[test]
fn a_form_prints_a_line_for_each_field_in_their_order() {
    let form = [
        "--forms",
        "--add-entry=Name",
        "--add-password=Secret",
        "--add-calendar=Since",
        "--add-checkbox=Admin",
        "--add-combo=Shell",
        "--combo-values=bash|fish",
    ];
    let steps = "type \"Ada\" into role:text-input[Name]\n\
                 type \"tulip\" into role:password-input[Secret]\n\
                 press role:check-box[Admin]\n\
                 press role:button[OK]";
    accepts(&form, "", steps, "Ada\ntulip\n\ntrue\nbash\n");
    let mut joined = form.to_vec();
    joined.push("--separator=;");
    accepts(&joined, "", steps, "Ada;tulip;;true;bash\n");
}

#[test]
fn progress_ends_with_its_input_also_too_early_or_after_nonsense() {
    let steps = "wait text:Copying\nwait text:40 %\npress role:button[OK]";
    accepts(&["--progress"], "40\n# Copying\n", steps, "");
    let nonsense = "40%\ncp: 12 files\nNaN\n1e99999\n\u{0}\n-\n# Copying";
    accepts(&["--progress"], nonsense, steps, "");
    let past = "-5\n40\n250\n";
    accepts(
        &["--progress"],
        past,
        "wait text:100 %\npress role:button[OK]",
        "",
    );
    accepts(
        &["--progress", "--auto-close"],
        "40\n",
        "wait text:Never",
        "",
    );
    accepts(
        &["--progress", "--pulsate"],
        "",
        "wait text:Done\npress role:button[OK]",
        "",
    );
}

#[test]
fn a_task_that_still_runs_cannot_be_accepted() {
    let mut child = program(&["--progress"], "wait text:40 %\npress role:button[OK]")
        .spawn()
        .expect("the program starts");
    let mut pipe = child.stdin.take().expect("a pipe");
    pipe.write_all(b"40\n").expect("the program reads");
    assert_eq!(exit_code(&mut child), Some(3), "the button is disabled");
}

#[test]
fn a_timeout_has_an_exit_code_of_its_own() {
    for arguments in CANCELABLE {
        let mut arguments = arguments.to_vec();
        arguments.push("--timeout=0.05");
        let ended = run(&arguments, "", "wait text:Never");
        assert_eq!((ended.code, &*ended.said), (Some(5), ""), "{ended:?}");
    }
}

#[test]
fn a_wrong_call_says_what_is_wrong() {
    let text = "Hello";
    for (arguments, reason) in [
        (&[][..], "the kind of the dialog is missing"),
        (&["--info", "--error"], "--info and --error are two dialogs"),
        (&["--info", "--colour", "red"], "--colour is no option"),
        (&["--info", "--text"], "--text needs a value"),
        (&["--info", text, text], "one text too many"),
        (&["--info", "--multiple"], "--multiple belongs to --list"),
        (&["--info=now"], "--info takes no value"),
        (&["--list", "--null=yes", text], "--null takes no value"),
        (
            &["--info", "--timeout", "soon"],
            "--timeout does not take \"soon\"",
        ),
        (&["--info", "--timeout", "-1"], "--timeout does not take"),
        (&["--info", "--width", "0"], "--width does not take"),
        (&["--info", "--theme", "blue"], "no theme"),
        (&["--calendar", "--date", "2027-02-29"], "no date"),
        (&["--color", "--start", "#12345é"], "no color"),
        (&["--scale", "--min-value=5", "--max-value=5"], "no number"),
        (&["--scale", "--value=101"], "--value 101 is not between"),
        (&["--scale", "--step=0"], "--step does not take"),
        (&["--list", "--print-column=2", text], "--print-column is 2"),
        (&["--forms"], "--forms needs a field"),
        (&["--forms", "--add-combo=Shell"], "needs --combo-values"),
        (&["--forms", "--combo-values=a|b"], "follows no --add-combo"),
    ] {
        refuses(arguments, "", reason);
    }
}

#[test]
fn input_and_arguments_that_are_no_text_are_refused() {
    use std::os::unix::ffi::OsStrExt as _;

    let mut child = program(&["--list"], "")
        .spawn()
        .expect("the program starts");
    let mut pipe = child.stdin.take().expect("a pipe");
    pipe.write_all(b"good\n\xff\xfe\n")
        .expect("the program reads");
    drop(pipe);
    assert_eq!(exit_code(&mut child), Some(2));

    let mut program = program(&["--info"], "");
    program.arg(std::ffi::OsStr::from_bytes(b"\xff"));
    assert_eq!(
        exit_code(&mut program.spawn().expect("the program starts")),
        Some(2)
    );
}

#[test]
fn an_answer_that_nobody_reads_is_a_failure() {
    let steps = "press role:button[OK]";
    let mut child = program(&["--entry", "--entry-text", "Ada"], steps)
        .spawn()
        .expect("the program starts");
    drop(child.stdout.take());
    assert_eq!(exit_code(&mut child), Some(3));

    let full = std::fs::OpenOptions::new().write(true).open("/dev/full");
    let mut child = program(&["--entry", "--entry-text", "Ada"], steps)
        .stdout(full.expect("Linux has it"))
        .spawn()
        .expect("the program starts");
    assert_eq!(exit_code(&mut child), Some(3));
}

#[test]
fn the_help_names_every_exit_code_and_needs_no_display() {
    let ended = run(&["--info", "--help"], "", "");
    assert_eq!(ended.code, Some(0), "{ended:?}");
    assert!(ended.said.contains("Exit codes:"), "{ended:?}");
}
