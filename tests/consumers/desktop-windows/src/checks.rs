//! The checks, each with an app of its own.

use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::app;
use crate::desktop;
use crate::program::Program;
use crate::shot::{self, Rgb, Shot};

/// How long the first frame of an app may take.
const START: Duration = Duration::from_secs(60);
/// How long the app and the screen may take for anything else.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long a window gets to come to rest, and how long it is watched then.
const REST: Duration = Duration::from_secs(2);
/// How long an app may compute while its window rests.
const IDLE: Duration = Duration::from_millis(200);

/// How far a channel may be off below a translucent window, whose shadow can
/// reach there.
const HAZE: u8 = 50;

type Check = fn(&mut Stage) -> Result<(), String>;

/// Every check with its name.
pub const CHECKS: &[(&str, Check)] = &[
    ("a_window_opens_and_draws", a_window_opens_and_draws),
    ("a_window_takes_a_new_size", a_window_takes_a_new_size),
    (
        "a_resting_window_costs_nothing",
        a_resting_window_costs_nothing,
    ),
    (
        "a_window_fills_the_screen_and_shrinks_again",
        a_window_fills_the_screen_and_shrinks_again,
    ),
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
    (
        "a_translucent_window_shows_what_is_behind",
        a_translucent_window_shows_what_is_behind,
    ),
    ("a_menu_leaves_its_window", a_menu_leaves_its_window),
    ("a_menu_takes_the_keys", a_menu_takes_the_keys),
    (
        "a_window_closes_with_its_menus",
        a_window_closes_with_its_menus,
    ),
    ("a_drag_reaches_another_app", a_drag_reaches_another_app),
    (
        "a_drag_reaches_another_window",
        a_drag_reaches_another_window,
    ),
    ("a_text_drops_into_a_field", a_text_drops_into_a_field),
    (
        "a_text_without_a_taker_is_refused",
        a_text_without_a_taker_is_refused,
    ),
    (
        "a_file_dialog_closes_with_escape",
        a_file_dialog_closes_with_escape,
    ),
    (
        "a_file_dialog_tells_where_to_save",
        a_file_dialog_tells_where_to_save,
    ),
    (
        "a_picture_goes_through_the_clipboard",
        a_picture_goes_through_the_clipboard,
    ),
    (
        "a_picture_that_lies_about_its_size_pastes_nothing",
        a_picture_that_lies_about_its_size_pastes_nothing,
    ),
    (
        "a_picture_without_a_png_pastes_nothing",
        a_picture_without_a_png_pastes_nothing,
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

    /// Tells what the app printed and how the system sees it, once a check failed. What
    /// its threads do goes into the file `threads`.
    pub fn tell(&mut self, threads: &Path) {
        let Some(app) = &mut self.app else {
            return;
        };
        println!("        the app printed {:?}", app.heard());
        match desktop::state(app.id(), threads) {
            Ok(lines) => lines.iter().for_each(|line| println!("        {line}")),
            Err(error) => println!("        no state of the app: {error}"),
        }
    }

    /// Returns the path of a file beside the screenshot.
    fn file(&self, name: &str) -> Result<String, String> {
        let path = self.scratch.with_file_name(name);
        path.into_os_string()
            .into_string()
            .map_err(|_| String::from("the path is no text"))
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

    /// Looks at the screen until every point has about its color.
    fn has(&self, points: &[((usize, usize), Rgb)]) -> Result<(), String> {
        self.screen(|shot| {
            for &(point, color) in points {
                let found = shot.at(point);
                if !found.is_some_and(|found| shot::near(found, color, HAZE)) {
                    return Err(format!("{point:?} is {found:?} and not {color:?}"));
                }
            }
            Ok(())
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

fn a_resting_window_costs_nothing(stage: &mut Stage) -> Result<(), String> {
    for kind in ["plain", "framed", "fixed"] {
        let id = stage.start(kind)?.id();
        rests(id).map_err(|error| format!("{error} as `{kind}`"))?;
    }
    open_menus(stage)?;
    let id = stage.app.as_ref().ok_or("the app is gone")?.id();
    rests(id).map_err(|error| format!("{error} with open menus"))
}

/// Lets the program `id` come to rest and checks that it computes nothing from then on.
fn rests(id: u32) -> Result<(), String> {
    sleep(REST);
    let before = desktop::computed(id)?;
    sleep(REST);
    let computed = desktop::computed(id)?.saturating_sub(before);
    if computed <= IDLE {
        return Ok(());
    }
    Err(format!("the app computed for {computed:?} in {REST:?}"))
}

fn a_window_fills_the_screen_and_shrinks_again(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("plain")?;
    app.ask("maximize")?;
    app.wait_for("maximized true", PATIENCE)?;
    app.ask("maximize")?;
    app.wait_for("maximized false", PATIENCE)?;
    stage.shows(app::FIRST, Some(app::SIZE))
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

/// The upper window begins at 220, 160, and what is behind it changes its color at
/// 340 across.
fn a_translucent_window_shows_what_is_behind(stage: &mut Stage) -> Result<(), String> {
    let [left, right] = app::HALVES;
    let [before, after] = app::TOP;
    let blend = [((280, 280), [120, 120, 0]), ((400, 280), [0, 120, 120])];
    let empty = [((280, 350), left), ((400, 350), right)];
    stage.start("behind")?;
    stage.ask("glass")?;
    stage.has(&[((280, 200), before), ((280, 390), app::BAR)])?;
    stage.has(&blend)?;
    stage.has(&empty)?;
    stage.ask("recolor")?;
    stage.has(&[((280, 200), after)])?;
    stage.has(&blend)?;
    stage.has(&empty)?;
    stage.ask("stretch")?;
    stage.has(&[((280, 430), app::BAR), ((280, 390), left)])?;
    stage.has(&blend)?;
    stage.has(&empty)
}

/// The window ends at 400 down, and its menu begins at 120, 360.
fn a_menu_leaves_its_window(stage: &mut Stage) -> Result<(), String> {
    open_menus(stage)?;
    let (below, beside) = ((230, 500), (415, 425));
    stage.has(&[(below, app::MENU), (beside, app::SUBMENU)])?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    desktop::press((415, 425))?;
    app.wait_for("press on the submenu", PATIENCE)?;
    desktop::press((300, 200))?;
    app.wait_for("submenu closed", PATIENCE)?;
    app.wait_for("menu closed", PATIENCE)?;
    stage.shows(app::MENU, None)?;
    stage.shows(app::SUBMENU, None)?;
    stage.shows(app::FIRST, Some(app::SIZE))
}

/// The window keeps the focus of the system, so its field hears of the keys again.
fn a_menu_takes_the_keys(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("empty")?;
    press_window(app)?;
    app.ask("menu")?;
    stage.shows(app::MENU, Some(app::MENU_SIZE))?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    let looks = app.heard().iter().rfind(|line| line.starts_with("active"));
    if looks.is_none_or(|looks| looks != "active true") {
        return Err("the window does not look active while its menu is open".into());
    }
    desktop::escape()?;
    app.wait_for("menu closed", PATIENCE)?;
    desktop::type_letters("sad")?;
    app.wait_for("text sad", PATIENCE)
}

fn a_window_closes_with_its_menus(stage: &mut Stage) -> Result<(), String> {
    open_menus(stage)?;
    stage.ask("leave")?;
    let app = stage.app.take().ok_or("the app is gone")?;
    app.finish(PATIENCE).map(drop)
}

fn a_drag_reaches_another_app(stage: &mut Stage) -> Result<(), String> {
    let mut target = Program::myself(&["app", "target"])?;
    target.wait_for("shown", START)?;
    stage.start("source")?;
    stage.shows(app::SECOND, Some(app::SECOND_SIZE))?;
    desktop::drag((300, 200), (640, 170))?;
    target
        .wait_for(&format!("dropped {}", app::FILE), PATIENCE)
        .map_err(|error| format!("{error}, the other app printed {:?}", target.heard()))?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for("taken Copy", PATIENCE)?;
    app.wait_for("end true", PATIENCE)
}

fn a_drag_reaches_another_window(stage: &mut Stage) -> Result<(), String> {
    stage.start("source")?;
    stage.ask("catch")?;
    stage.shows(app::SECOND, Some(app::SECOND_SIZE))?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    for _ in 0..2 {
        desktop::drag((300, 200), (640, 170))?;
        app.wait_for("caught 7", PATIENCE)?;
        app.wait_for("end true", PATIENCE)?;
    }
    Ok(())
}

/// The field begins at 100 across, and the text goes to the place under the pointer.
fn a_text_drops_into_a_field(stage: &mut Stage) -> Result<(), String> {
    let mut words = drag_words(stage, "filled")?;
    words.wait_for("end true", PATIENCE)?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for(&format!("text {}{}", app::WORDS, app::TEXT), PATIENCE)?;
    press_window(app)?;
    desktop::shortcut('z')?;
    app.wait_for(&format!("text {}", app::TEXT), PATIENCE)
}

fn a_text_without_a_taker_is_refused(stage: &mut Stage) -> Result<(), String> {
    drag_words(stage, "plain")?.wait_for("end false", PATIENCE)
}

/// Starts an app of the kind `kind` and drags a text of another app to its left edge.
/// Returns the other app.
fn drag_words(stage: &mut Stage, kind: &str) -> Result<Program, String> {
    let mut words = Program::myself(&["app", "words"])?;
    words.wait_for("shown", START)?;
    stage.start(kind)?;
    stage.shows(app::SECOND, Some(app::SECOND_SIZE))?;
    desktop::drag((640, 170), (102, 250))?;
    Ok(words)
}

fn a_file_dialog_closes_with_escape(stage: &mut Stage) -> Result<(), String> {
    let app = open_dialog(stage, "pick")?;
    answer_dialog(app, desktop::escape, "picked Cancelled")
}

fn a_file_dialog_tells_where_to_save(stage: &mut Stage) -> Result<(), String> {
    let place = Path::new(env!("CARGO_MANIFEST_DIR")).join(app::SAVED);
    let app = open_dialog(stage, "save")?;
    answer_dialog(app, desktop::enter, &format!("picked {}", place.display()))
}

/// Has the app open a dialog with the line `ask`, and checks that it stays and that the
/// app goes on beside it.
fn open_dialog<'a>(stage: &'a mut Stage, ask: &str) -> Result<&'a mut Program, String> {
    let app = stage.start("plain")?;
    press_window(app)?;
    app.ask(ask)?;
    sleep(REST);
    app.ask("beside")?;
    app.wait_for("nothing is called beside", PATIENCE)?;
    if let Some(early) = app.heard().iter().find(|line| line.starts_with("picked")) {
        return Err(format!(
            "the dialog did not stay, the app printed `{early}`"
        ));
    }
    Ok(app)
}

/// Presses a key until the app prints `line`, because the dialog takes keys only once it
/// has come up.
fn answer_dialog(
    app: &mut Program,
    press: fn() -> Result<(), String>,
    line: &str,
) -> Result<(), String> {
    let end = Instant::now() + PATIENCE;
    loop {
        press()?;
        let heard = app.wait_for(line, REST);
        if heard.is_ok() || Instant::now() >= end {
            return heard;
        }
    }
}

fn a_picture_goes_through_the_clipboard(stage: &mut Stage) -> Result<(), String> {
    desktop::set_clipboard("nothing yet")?;
    let file = stage.file("picture.png")?;
    let app = stage.start("picture")?;
    press_window(app)?;
    desktop::shortcut('c')?;
    app.wait_for("copied true", PATIENCE)?;
    let end = Instant::now() + PATIENCE;
    while desktop::clipboard()? != app::CAPTION {
        if Instant::now() >= end {
            return Err("the caption is not on the clipboard after the copy".into());
        }
    }
    desktop::save_picture(&file)?;
    let copied = shot::read_picture(&file)
        .map_err(|error| format!("the copied picture is unreadable: {error}"))?;
    if copied != (2, app::PICTURE.to_vec()) {
        return Err(format!("the other program got the pixels {copied:?}"));
    }
    let mut pixels = app::PICTURE;
    pixels.rotate_left(4);
    pastes(stage, 2, &pixels, desktop::copy_picture)?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for(&app::pasted(2, &pixels), PATIENCE)
}

fn a_picture_that_lies_about_its_size_pastes_nothing(stage: &mut Stage) -> Result<(), String> {
    press_window(stage.start("picture")?)?;
    for side in [16_000, 60_000] {
        pastes(stage, side, &app::PICTURE, desktop::copy_picture)?;
        let app = stage.app.as_mut().ok_or("the app is gone")?;
        app.wait_for("pasted nothing", PATIENCE)?;
    }
    pastes(stage, 2, &app::PICTURE, desktop::copy_picture)?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for(&app::pasted(2, &app::PICTURE), PATIENCE)
}

fn a_picture_without_a_png_pastes_nothing(stage: &mut Stage) -> Result<(), String> {
    press_window(stage.start("picture")?)?;
    pastes(stage, 2, &app::PICTURE, desktop::copy_bitmap)?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for("pasted nothing", PATIENCE)
}

/// Lets another program `copy` a square picture, and the app paste it.
fn pastes(
    stage: &Stage,
    side: u32,
    pixels: &[u8],
    copy: fn(&str) -> Result<(), String>,
) -> Result<(), String> {
    let file = stage.file("picture.png")?;
    shot::write_picture(&file, side, pixels)
        .map_err(|error| format!("the picture was not written: {error}"))?;
    copy(&file)?;
    desktop::shortcut('v')
}

/// Opens a menu beside a window and one beside that.
fn open_menus(stage: &mut Stage) -> Result<(), String> {
    let app = stage.start("plain")?;
    press_window(app)?;
    app.ask("menu")?;
    stage.shows(app::MENU, Some(app::MENU_SIZE))?;
    desktop::press((230, 440))?;
    let app = stage.app.as_mut().ok_or("the app is gone")?;
    app.wait_for("press on the menu", PATIENCE)?;
    stage.shows(app::SUBMENU, Some(app::SUBMENU_SIZE))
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
