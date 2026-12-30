//! The checks, each with an app of its own.

use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::app;
use crate::desktop;
use crate::program::Program;
use crate::shot::{Rgb, Shot};

/// How long the first frame of an app may take.
const START: Duration = Duration::from_secs(60);
/// How long the app and the screen may take for anything else.
const PATIENCE: Duration = Duration::from_secs(10);

type Check = fn(&mut Stage) -> Result<(), String>;

/// Every check with its name.
pub const CHECKS: &[(&str, Check)] = &[
    ("a_window_opens_and_draws", a_window_opens_and_draws),
    ("a_window_takes_a_new_size", a_window_takes_a_new_size),
    ("a_press_arrives", a_press_arrives),
    ("typed_text_arrives", typed_text_arrives),
    (
        "a_window_hides_and_comes_back",
        a_window_hides_and_comes_back,
    ),
    (
        "two_windows_show_and_one_closes",
        two_windows_show_and_one_closes,
    ),
    (
        "text_goes_through_the_clipboard",
        text_goes_through_the_clipboard,
    ),
    (
        "closing_the_window_ends_the_app",
        closing_the_window_ends_the_app,
    ),
];

/// Where a check runs. Its app ends with it.
pub struct Stage<'a> {
    /// Where the latest screenshot goes.
    scratch: &'a Path,
    app: Option<Program>,
}

impl<'a> Stage<'a> {
    pub fn new(scratch: &'a Path) -> Self {
        Self { scratch, app: None }
    }

    /// Starts an app of the kind `kind` and waits for its first frame.
    fn start(&mut self, kind: &str) -> Result<&mut Program, String> {
        let app = self.app.insert(Program::myself(&["app", kind])?);
        app.wait_for("shown", START)?;
        Ok(app)
    }

    /// Asks the app for something.
    fn ask(&mut self, line: &str) -> Result<(), String> {
        self.app.as_mut().ok_or("no app runs")?.ask(line)
    }

    /// Looks at the screen until `size` pixels have the color, or none for no
    /// size. A few may differ, such as those below the pointer.
    fn shows(&self, color: Rgb, size: Option<(u16, u16)>) -> Result<(), String> {
        let area = size.map_or(0, |(width, height)| {
            usize::from(width) * usize::from(height)
        });
        let slack = area / 50 + 200;
        self.screen(|shot| {
            let found = shot.count(color);
            if found.abs_diff(area) <= slack {
                return Ok(());
            }
            Err(format!(
                "{found} pixels have the color {color:?} and not {area}"
            ))
        })
    }

    /// Looks at the screen until `judge` agrees with what it shows.
    fn screen(&self, judge: impl Fn(&Shot) -> Result<(), String>) -> Result<(), String> {
        let end = Instant::now() + PATIENCE;
        loop {
            let judged = judge(&Shot::take(self.scratch)?);
            if judged.is_ok() || Instant::now() >= end {
                return judged;
            }
            sleep(Duration::from_millis(100));
        }
    }
}

fn a_window_opens_and_draws(stage: &mut Stage) -> Result<(), String> {
    let id = stage.start("plain")?.id();
    let window = desktop::window(id)?;
    stage
        .shows(app::FIRST, Some(app::SIZE))
        .map_err(|error| format!("{error}. {}", window.about))?;
    if window.visible {
        Ok(())
    } else {
        Err(format!("the system shows no window. {}", window.about))
    }
}

fn a_window_takes_a_new_size(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("plain")?;
    app.ask("grow")?;
    app.wait_for("size 520 340", PATIENCE)?;
    stage.shows(app::FIRST, Some((520, 340)))
}

fn a_press_arrives(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("plain")?;
    press_window(app)?;
    app.wait_for("press", PATIENCE)
}

fn typed_text_arrives(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("empty")?;
    press_window(app)?;
    desktop::type_letters("sad")?;
    app.wait_for("text sad", PATIENCE)
}

fn a_window_hides_and_comes_back(stage: &mut Stage) -> Result<(), String> {
    stage.start("plain")?;
    stage.shows(app::FIRST, Some(app::SIZE))?;
    stage.ask("hide")?;
    stage.shows(app::FIRST, None)?;
    stage.ask("show")?;
    stage.shows(app::FIRST, Some(app::SIZE))
}

fn two_windows_show_and_one_closes(stage: &mut Stage) -> Result<(), String> {
    stage.start("plain")?;
    stage.ask("open")?;
    stage.shows(app::SECOND, Some(app::SECOND_SIZE))?;
    stage.shows(app::FIRST, Some(app::SIZE))?;
    stage.ask("close")?;
    stage.shows(app::SECOND, None)?;
    stage.shows(app::FIRST, Some(app::SIZE))
}

fn text_goes_through_the_clipboard(stage: &mut Stage) -> Result<(), String> {
    desktop::set_clipboard("nothing yet")?;
    let app = stage.start("filled")?;
    press_window(app)?;
    desktop::shortcut('a')?;
    desktop::shortcut('c')?;
    let end = Instant::now() + PATIENCE;
    loop {
        let copied = desktop::clipboard()?;
        if copied == app::TEXT {
            break;
        }
        if Instant::now() >= end {
            return Err(format!("the clipboard holds {copied:?} after the copy"));
        }
    }
    desktop::set_clipboard("pasted text")?;
    desktop::shortcut('v')?;
    app.wait_for("text pasted text", PATIENCE)
}

fn closing_the_window_ends_the_app(stage: &mut Stage) -> Result<(), String> {
    let id = stage.start("framed")?.id();
    desktop::close(id)?;
    let app = stage.app.take().ok_or("the app is gone")?;
    app.finish(PATIENCE).map(drop)
}

/// Presses the middle of the only window of `app`, which brings it to the front
/// too.
fn press_window(app: &Program) -> Result<(), String> {
    let window = desktop::window(app.id())?;
    let center = window
        .center
        .ok_or_else(|| format!("the system knows no window. {}", window.about))?;
    desktop::press(center)
}
