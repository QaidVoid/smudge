//! Reads the command line, shows the dialog and prints its answer.

use std::cell::Cell;
use std::io::{self, IsTerminal, Read, Write};
use std::process::ExitCode;
use std::rc::Rc;

use dialog::args::{Call, HELP, Kind, Request, parse};
use dialog::view::{self, Answer, Ending};
use smudge::prelude::{Size, run_with};

/// The exit codes, as the help lists them.
const CANCELED: u8 = 1;
const WRONG_CALL: u8 = 2;
const FAILED: u8 = 3;
const TIMED_OUT: u8 = 5;

fn main() -> ExitCode {
    let mut call = match parse(std::env::args_os().skip(1)) {
        Ok(Request::Help) => return print(HELP),
        Ok(Request::Show(call)) => call,
        Err(reason) => return fail(WRONG_CALL, &format!("{reason}. See smudge-dialog --help")),
    };
    if let Err(reason) = read_items(&mut call) {
        return fail(WRONG_CALL, &reason);
    }
    let call = Rc::new(call);
    let answer = Answer::default();
    let size = Rc::new(Cell::new(Size::new(400.0, 200.0)));
    let (shown, ending) = (Rc::clone(&call), answer.clone());
    let prepared = Rc::clone(&call);
    let ended = run_with(
        view::window(&call, &size),
        move || view::dialog(&shown, io::stdin(), &ending),
        move |app| view::prepare(app, &prepared, &size),
    );
    match (answer.get(), ended) {
        (Some(Ending::Accepted(values)), _) => print(&written(&call, &values)),
        (Some(Ending::TimedOut), _) => ExitCode::from(TIMED_OUT),
        (Some(Ending::Canceled), _) | (None, Ok(())) => ExitCode::from(CANCELED),
        (None, Err(error)) => fail(FAILED, &error.to_string()),
    }
}

/// Reads the items of a list from the standard input if the command line has
/// none.
fn read_items(call: &mut Call) -> Result<(), String> {
    let Kind::List(list) = &mut call.kind else {
        return Ok(());
    };
    if !list.items.is_empty() {
        return Ok(());
    }
    let mut input = io::stdin();
    if input.is_terminal() {
        return Err("--list needs items, also from the standard input".to_owned());
    }
    let mut text = String::new();
    input
        .read_to_string(&mut text)
        .map_err(|error| format!("the standard input cannot be read: {error}"))?;
    list.items = if call.null {
        let items = text.strip_suffix('\0').unwrap_or(&text).split('\0');
        items
            .filter(|_| !text.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        text.lines().map(str::to_owned).collect()
    };
    Ok(())
}

/// Returns the answer as the command line wants it.
fn written(call: &Call, values: &[String]) -> String {
    if call.null {
        return values
            .iter()
            .flat_map(|value| [value.as_str(), "\0"])
            .collect();
    }
    let mut text = values.join(&call.separator);
    if !values.is_empty() {
        text.push('\n');
    }
    text
}

fn print(text: &str) -> ExitCode {
    let mut output = io::stdout().lock();
    match output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(FAILED, &format!("the answer cannot be printed: {error}")),
    }
}

fn fail(code: u8, reason: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "smudge-dialog: {reason}");
    ExitCode::from(code)
}
