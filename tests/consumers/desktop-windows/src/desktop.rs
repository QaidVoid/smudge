//! The desktop as the tools of the system see and move it, through the script
//! `desktop.ps1` on Windows and `desktop.swift` on macOS.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::program::Program;

/// How long one call of a tool may take. The first one compiles its script.
const LIMIT: Duration = Duration::from_secs(120);

/// What the system tells about the window of a program.
pub struct Shown {
    /// Whether the window is on a desktop that a screen shows.
    pub visible: bool,
    /// The middle of the window, in the units the pointer moves in.
    pub center: Option<(i32, i32)>,
    /// The session, the screen and the window in words.
    pub about: String,
}

/// Asks the system for the window of the program `id`.
pub fn window(id: u32) -> Result<Shown, String> {
    let lines = script(&["window", &id.to_string()])?;
    let value = |name: &str| {
        let mut values = lines.iter().filter_map(|line| line.strip_prefix(name));
        values.next().map(str::trim)
    };
    let center = value("center ").and_then(|center| {
        let (x, y) = center.split_once(' ')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    });
    Ok(Shown {
        visible: value("visible ") == Some("yes"),
        center,
        about: value("about ").unwrap_or("the tool told nothing").into(),
    })
}

/// Returns how long the program `id` has computed since it started.
pub fn computed(id: u32) -> Result<Duration, String> {
    let lines = script(&["computed", &id.to_string()])?;
    let seconds = lines.first().and_then(|line| line.trim().parse().ok());
    seconds
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .ok_or_else(|| format!("the tool told no time but {lines:?}"))
}

/// Presses and releases the primary button of the mouse at a point.
pub fn press((x, y): (i32, i32)) -> Result<(), String> {
    script(&["press", &x.to_string(), &y.to_string()]).map(drop)
}

/// Moves the mouse from one point to another with the primary button down.
pub fn drag(from: (i32, i32), to: (i32, i32)) -> Result<(), String> {
    let places = [from.0, from.1, to.0, to.1].map(|place| place.to_string());
    let [x, y, to_x, to_y] = places.each_ref().map(String::as_str);
    script(&["drag", x, y, to_x, to_y]).map(drop)
}

/// Types lowercase letters, of which `desktop.swift` knows a few.
pub fn type_letters(letters: &str) -> Result<(), String> {
    script(&["type", letters]).map(drop)
}

/// Presses the Escape key.
pub fn escape() -> Result<(), String> {
    script(&["escape"]).map(drop)
}

/// Presses the Enter key.
pub fn enter() -> Result<(), String> {
    script(&["enter"]).map(drop)
}

/// Presses a letter with the key for shortcuts, which is Control on Windows and
/// Command on macOS.
pub fn shortcut(letter: char) -> Result<(), String> {
    script(&["shortcut", &letter.to_string()]).map(drop)
}

/// Returns the text on the clipboard.
pub fn clipboard() -> Result<String, String> {
    Ok(script(&["read-clipboard"])?.join("\n"))
}

/// Puts a text on the clipboard.
pub fn set_clipboard(text: &str) -> Result<(), String> {
    script(&["write-clipboard", text]).map(drop)
}

/// Writes the PNG on the clipboard into the file `path`.
pub fn save_picture(path: &str) -> Result<(), String> {
    script(&["read-picture", path]).map(drop)
}

/// Puts the bytes of the file `path` on the clipboard as a PNG.
pub fn copy_picture(path: &str) -> Result<(), String> {
    script(&["write-picture", path]).map(drop)
}

/// Puts the picture in the file `path` on the clipboard, but not as a PNG.
pub fn copy_bitmap(path: &str) -> Result<(), String> {
    script(&["write-bitmap", path]).map(drop)
}

/// Closes the window of the program `id` as a person does.
pub fn close(id: u32) -> Result<(), String> {
    script(&["close", &id.to_string()]).map(drop)
}

/// Returns lines about how the system sees the program `id`, and writes what its
/// threads do into the file `threads`. Only macOS has tools for it.
pub fn state(id: u32, threads: &Path) -> Result<Vec<String>, String> {
    if cfg!(windows) {
        return Ok(Vec::new());
    }
    let id = id.to_string();
    let mut lines = script(&["state", &id])?;
    let mut times = Command::new("ps");
    times.args(["-o", "state,%cpu,time", "-p", &id]);
    lines.extend(Program::start(&mut times)?.finish(LIMIT)?);
    let mut sample = Command::new("sample");
    sample.args([&id, "2", "-mayDie", "-file"]).arg(threads);
    Program::start(&mut sample)?.finish(LIMIT)?;
    Ok(lines)
}

/// Writes the whole screen into the PNG file `path`.
pub fn screenshot(path: &Path) -> Result<(), String> {
    if cfg!(windows) {
        let path = path.to_str().ok_or("the path is no text")?;
        return script(&["screenshot", path]).map(drop);
    }
    let mut command = Command::new("screencapture");
    command.args(["-x", "-m", "-t", "png"]).arg(path);
    Program::start(&mut command)?.finish(LIMIT).map(drop)
}

fn script(arguments: &[&str]) -> Result<Vec<String>, String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut command = if cfg!(windows) {
        let mut command = Command::new("pwsh");
        command.args(["-NoProfile", "-NonInteractive", "-File"]);
        command.arg(directory.join("desktop.ps1"));
        command
    } else {
        let mut command = Command::new("swift");
        command.arg(directory.join("desktop.swift"));
        command
    };
    Program::start(command.args(arguments))?.finish(LIMIT)
}
