//! Asks a Windows or macOS machine what tests with real windows can do on it:
//! whether a desktop shows a window, whether a screenshot has its pixels,
//! whether synthetic input arrives, and whether translucent pixels show what is
//! behind them.
//!
//! `consumer-runner-probe <directory>` prints one row for each question and
//! writes the rows and the screenshots into the directory. It opens windows,
//! moves the pointer and types, so it is made for a machine nobody works at.

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("this program knows the desktops of Windows and macOS only");

mod alpha;
mod desktop;
#[cfg(target_os = "macos")]
mod layer;
mod program;
mod shot;
mod target;

use std::error::Error;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use alpha::Form;
use desktop::Shown;
use program::Program;
use shot::Shot;

/// How long a window may take to draw its first frame.
const START: Duration = Duration::from_secs(60);
/// How long the desktop gets to compose a window that has drawn itself.
const SETTLE: Duration = Duration::from_secs(2);
/// How long an input event may take to reach the window.
const ARRIVAL: Duration = Duration::from_secs(3);

/// What the probe found out about one question.
enum Answer {
    Yes(String),
    No(String),
    /// The question could not be put, for the reason given.
    Unknown(String),
}

impl Answer {
    fn from(result: Result<Answer, String>) -> Self {
        result.unwrap_or_else(Answer::Unknown)
    }
}

type Rows = Vec<(String, Answer)>;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["target"] => Ok(target::run()?),
        ["alpha", form] => alpha::run(Form::named(form).ok_or("no such form")?),
        [directory] => probe(&PathBuf::from(directory)),
        _ => Err("usage: consumer-runner-probe <directory>".into()),
    }
}

fn probe(directory: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(directory)?;
    let mut rows = Rows::new();
    ask_target(directory, &mut rows);
    for form in Form::ALL {
        let answer = Answer::from(ask_alpha(directory, *form));
        rows.push((form.question().into(), answer));
    }

    let mut table = format!(
        "### {}\n\n| Question | Answer | Details |\n| --- | --- | --- |\n",
        std::env::consts::OS
    );
    for (question, answer) in rows {
        let (word, details) = match answer {
            Answer::Yes(details) => ("yes", details),
            Answer::No(details) => ("no", details),
            Answer::Unknown(details) => ("unknown", details),
        };
        let details = details.replace(['\r', '\n'], " ").replace('|', "/");
        writeln!(table, "| {question} | {word} | {details} |")?;
    }
    println!("{table}");
    fs::write(directory.join("table.md"), &table)?;
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut summary = OpenOptions::new().append(true).create(true).open(summary)?;
        writeln!(summary, "{table}")?;
    }
    Ok(())
}

/// Asks about an ordinary window: whether it shows, whether a screenshot has
/// its pixels, and whether a press and a key reach it.
fn ask_target(directory: &Path, rows: &mut Rows) {
    let mut started = Program::myself(&["target"]);
    let drawn = match &mut started {
        Ok(window) => window.wait_for("shown", START),
        Err(error) => Err(error.clone()),
    };
    sleep(SETTLE);

    let shown = match &started {
        Ok(window) => desktop::window(window.id()),
        Err(error) => Err(error.clone()),
    };
    let shows = match (&drawn, &shown) {
        (Err(error), _) => Answer::No(format!("the window drew no frame: {error}")),
        (Ok(()), Err(error)) => Answer::Unknown(error.clone()),
        (Ok(()), Ok(Shown { visible, about, .. })) if *visible => Answer::Yes(about.clone()),
        (Ok(()), Ok(shown)) => Answer::No(shown.about.clone()),
    };
    rows.push(("A desktop shows a window".into(), shows));

    let pixels = Shot::take(&directory.join("window.png")).map(|shot| {
        let found = shot.count(target::COLOR);
        let details = format!("{found} pixels of {} have its color", shot.len());
        if found >= target::AREA / 2 {
            Answer::Yes(details)
        } else {
            Answer::No(details)
        }
    });
    rows.push(("A screenshot has its pixels".into(), Answer::from(pixels)));

    let center = shown
        .ok()
        .and_then(|shown| shown.center)
        .unwrap_or(target::CENTER);
    let press = arrives(&mut started, "press", || desktop::press(center));
    rows.push(("A synthetic press arrives".into(), Answer::from(press)));
    let key = arrives(&mut started, "key", desktop::key);
    rows.push(("A synthetic key arrives".into(), Answer::from(key)));
    let _ = Shot::take(&directory.join("after-input.png"));
}

/// Sends an input event up to three times, until the window reports `line`.
fn arrives(
    window: &mut Result<Program, String>,
    line: &str,
    send: impl Fn() -> Result<(), String>,
) -> Result<Answer, String> {
    let window = window.as_mut().map_err(|error| error.clone())?;
    let mut last = String::new();
    for attempt in 1..=3 {
        send()?;
        match window.wait_for(line, ARRIVAL) {
            Ok(()) => return Ok(Answer::Yes(format!("at attempt {attempt}"))),
            Err(error) => last = error,
        }
    }
    Ok(Answer::No(last))
}

fn ask_alpha(directory: &Path, form: Form) -> Result<Answer, String> {
    let mut windows = Program::myself(&["alpha", form.name()])?;
    windows.wait_for("shown", START)?;
    sleep(SETTLE);
    let shot = Shot::take(&directory.join(format!("alpha-{}.png", form.name())))?;
    Ok(form.judge(&shot))
}
