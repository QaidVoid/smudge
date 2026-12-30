//! Runs of an app without a window, which the environment asks for.
//!
//! The variables start with `SMUDGE_HEADLESS_`. The command line has no say in
//! it, so an app reads the arguments it was given and no others.

mod audit;

use std::cell::Cell;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::app::{App, AppConfig};
use smudge_core::geometry::Size;
use smudge_core::selector::Script;
use smudge_core::semantics::{Checked, Role, SemanticsNode};
use smudge_core::window::{
    SurfaceError, SurfaceId, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes,
    WindowChange, WindowCommand, WindowState,
};
use smudge_cpu::CpuRenderer;

use crate::driver::fit::Fit;
use crate::driver::{FrameScript, Setup, is_translucent};
use crate::error::PlatformError;
use crate::window::RunUntil;

const SNAP: &str = "SMUDGE_HEADLESS_SNAP";
const TREE: &str = "SMUDGE_HEADLESS_TREE";
const SCRIPT: &str = "SMUDGE_HEADLESS_SCRIPT";
const AUDIT: &str = "SMUDGE_HEADLESS_AUDIT";
const SIZE: &str = "SMUDGE_HEADLESS_SIZE";
const SCALE: &str = "SMUDGE_HEADLESS_SCALE";

/// How many attempts a frame script has to stop.
const ATTEMPTS: u64 = 10_000;

/// How many frames the app has to come to rest, before what it shows then is
/// taken as it is. An app that draws all the time never does.
const SETTLE_FRAMES: u32 = 120;

/// How long a script waits for an app that has nothing to draw.
const PAUSE: Duration = Duration::from_millis(16);

/// How many physical pixels a side of a window has at most.
const LARGEST_SIDE: f32 = 16_384.0;

/// Runs `setup` without a window when the environment asks for it, and
/// otherwise gives it back.
///
/// # Errors
///
/// Returns [`PlatformError::Headless`] when the run fails.
pub(crate) fn divert(setup: Setup) -> Result<Option<Setup>, PlatformError> {
    match Request::read(|name| std::env::var_os(name))? {
        Some(request) => request.run(setup).map(|()| None),
        None => Ok(Some(setup)),
    }
}

fn failed(message: impl Into<String>) -> PlatformError {
    PlatformError::Headless(message.into())
}

/// What the environment asks for.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Request {
    snap: Option<PathBuf>,
    tree: Option<PathBuf>,
    script: Option<PathBuf>,
    audit: Option<PathBuf>,
    size: Option<Size>,
    scale: Option<f32>,
}

impl Request {
    /// Reads the variables through `get`. Returns `None` when all of them are
    /// unset or empty.
    pub(crate) fn read(
        get: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Option<Request>, PlatformError> {
        let value = |name| get(name).filter(|value| !value.is_empty());
        let path = |name| value(name).map(PathBuf::from);
        let text = |name| value(name).map(|value| value.to_string_lossy().into_owned());
        let size = |text: String| {
            let read = |side: &str| side.parse().ok().filter(|side: &f32| *side >= 1.0);
            let sides = text.split_once('x');
            sides
                .and_then(|(width, height)| Some(Size::new(read(width)?, read(height)?)))
                .ok_or_else(|| {
                    failed(format!(
                        "{SIZE} is set to {text:?}; expected WIDTHxHEIGHT, as in 800x600"
                    ))
                })
        };
        let scale = |text: String| {
            let scale = text.parse().ok();
            scale
                .filter(|scale| (0.1..=16.0).contains(scale))
                .ok_or_else(|| {
                    failed(format!(
                        "{SCALE} is set to {text:?}; expected a number from 0.1 to 16"
                    ))
                })
        };
        let request = Request {
            snap: path(SNAP),
            tree: path(TREE),
            script: path(SCRIPT),
            audit: path(AUDIT),
            size: text(SIZE).map(size).transpose()?,
            scale: text(SCALE).map(scale).transpose()?,
        };
        Ok((request != Request::default()).then_some(request))
    }

    fn run(self, setup: Setup) -> Result<(), PlatformError> {
        let script = self.script.as_deref().map(read_script).transpose()?;
        let size = self.size.unwrap_or(setup.options.window.size);
        let scale = self.scale.unwrap_or(1.0);
        if size.width.max(size.height) * scale > LARGEST_SIDE {
            return Err(failed(format!(
                "a window of {}x{} at a scale of {scale} is larger than {LARGEST_SIDE} pixels",
                size.width, size.height
            )));
        }
        let (mut run, frames) = Run::open(setup, size, self.size.is_some(), scale);
        let mut outcome = Ok(());
        if let Some((path, script)) = script {
            let Run { app, windows } = &mut run;
            outcome = script
                .run_while(app, |app| {
                    windows.wait(app);
                    !windows.over
                })
                .map_err(|error| failed(format!("{}, {error}", path.display())));
        }
        if let Some(frames) = frames
            && outcome.is_ok()
        {
            outcome = run.attempt(frames);
        }
        run.windows.settle(&mut run.app);
        let written = self.write(&mut run);
        run.app.end_surfaces(SurfaceState::Closed);
        outcome.and(written)
    }

    /// Writes what was asked for. The audit comes last, because it moves the
    /// focus around.
    fn write(&self, run: &mut Run) -> Result<(), PlatformError> {
        let Run { app, windows } = run;
        let shown = &windows.shown;
        let mut missing = Ok(());
        if let Some(path) = &self.snap {
            if shown.is_empty() {
                missing = Err(failed(
                    "no window was open at the end of the run, so there is no picture",
                ));
            }
            for (at, window) in shown.iter().enumerate() {
                let path = snapshot_path(path, at);
                write_file(&path, &window.renderer.encode_png())?;
            }
        }
        if let Some(path) = &self.tree {
            let entries = each(app, shown, |app, _| {
                let nodes: Vec<String> = app.semantics_nodes().iter().map(describe).collect();
                format!("\"nodes\": {}", list(&nodes, 4))
            });
            write_file(path, list(&entries, 0).as_bytes())?;
        }
        let mut problems = 0;
        if let Some(path) = &self.audit {
            let entries = each(app, shown, |app, window| {
                let found = audit::audit(app, &window.renderer, windows.scale);
                problems += found.len();
                let found: Vec<String> = found.iter().map(audit::Problem::describe).collect();
                format!("\"problems\": {}", list(&found, 4))
            });
            write_file(path, list(&entries, 0).as_bytes())?;
        }
        if problems > 0 {
            let plural = if problems == 1 { "" } else { "s" };
            return Err(failed(format!(
                "the accessibility audit found {problems} problem{plural}"
            )));
        }
        missing
    }
}

fn read_script(path: &Path) -> Result<(&Path, Script), PlatformError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| failed(format!("{} could not be read: {error}", path.display())))?;
    let script = Script::parse(&text)
        .map_err(|error| failed(format!("{} is no script: {error}", path.display())))?;
    Ok((path, script))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    std::fs::write(path, bytes)
        .map_err(|error| failed(format!("{} could not be written: {error}", path.display())))
}

/// Returns the file of the window in the place `at`, which is `path` for the
/// first one and `<stem>.<at>.png` beside it for the others.
fn snapshot_path(path: &Path, at: usize) -> PathBuf {
    if at == 0 {
        return path.to_owned();
    }
    let mut name = path.file_stem().unwrap_or_default().to_owned();
    name.push(format!(".{at}.png"));
    path.with_file_name(name)
}

/// Describes each window as JSON, with what `body` adds to its entry.
fn each(
    app: &mut App,
    shown: &[Window],
    mut body: impl FnMut(&mut App, &Window) -> String,
) -> Vec<String> {
    let mut entries = Vec::new();
    for window in shown {
        if let Some(mut surface) = app.surface_mut(window.id) {
            let mut entry = format!("{{\"index\": {}, \"role\": ", entries.len());
            write_text(&mut entry, window.role);
            entry.push_str(", \"title\": ");
            write_text(&mut entry, &window.title);
            entry.push_str(", ");
            entry.push_str(&body(&mut surface, window));
            entry.push('}');
            entries.push(entry);
        }
    }
    entries
}

/// Writes `items` as a JSON list with one on each line, `indent` spaces in.
fn list(items: &[String], indent: usize) -> String {
    if items.is_empty() {
        return "[]".into();
    }
    let line = format!("\n{:indent$}  ", "");
    let end = if indent == 0 { "\n]\n" } else { "\n    ]" };
    format!("[{line}{}{end}", items.join(&format!(",{line}")))
}

fn write_text(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            character if character.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(character));
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

/// Returns the name that a selector gives `role`.
fn role_name(role: Role) -> String {
    let mut name = String::new();
    for character in format!("{role:?}").chars() {
        if character.is_ascii_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.push(character.to_ascii_lowercase());
    }
    name
}

/// Describes a node as JSON, with what it has and without the rest.
fn describe(node: &SemanticsNode) -> String {
    let mut out = format!("{{\"id\": {}", node.id.as_u64());
    if let Some(parent) = node.parent {
        let _ = write!(out, ", \"parent\": {}", parent.as_u64());
    }
    let _ = write!(out, ", \"role\": \"{}\"", role_name(node.role));
    for (key, text) in [
        ("name", &node.label),
        ("value", &node.value),
        ("description", &node.description),
        ("placeholder", &node.placeholder),
    ] {
        if let Some(text) = text {
            let _ = write!(out, ", \"{key}\": ");
            write_text(&mut out, text);
        }
    }
    let checked = node.checked.map(|checked| match checked {
        Checked::True => "true",
        Checked::False => "false",
        Checked::Mixed => "\"mixed\"",
    });
    let flag = |on: bool| on.then_some("true");
    let known = |on: Option<bool>| on.map(|on| if on { "true" } else { "false" });
    for (key, state) in [
        ("checked", checked),
        ("selected", known(node.selected)),
        ("expanded", known(node.expanded)),
        ("focused", flag(node.focused)),
        ("disabled", flag(node.disabled)),
        ("invalid", flag(node.invalid)),
        ("focusable", flag(node.focusable)),
        ("pressable", flag(node.pressable)),
    ] {
        if let Some(state) = state {
            let _ = write!(out, ", \"{key}\": {state}");
        }
    }
    let _ = write!(out, ", \"bounds\": {}}}", audit::numbers(node.bounds));
    out
}

/// A window that nobody sees.
struct Window {
    id: SurfaceId,
    role: &'static str,
    title: String,
    renderer: CpuRenderer,
    woken: Rc<Cell<bool>>,
    fit: Option<Fit>,
}

impl Window {
    fn new(app: &App, id: SurfaceId, attributes: &WindowAttributes) -> Window {
        let woken = Rc::new(Cell::new(true));
        let wake = Rc::clone(&woken);
        app.set_wake_callback(move || wake.set(true));
        let (width, height) = app.surface_size();
        Window {
            id,
            role: match attributes.role {
                SurfaceRole::Layer(_) => "layer",
                SurfaceRole::Popup(_) => "popup",
                SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }) => "dialog",
                _ => "window",
            },
            title: attributes.title.clone(),
            renderer: CpuRenderer::new(width, height),
            woken,
            fit: Fit::new(attributes),
        }
    }

    /// Gives the window the size of its content, if it follows it.
    fn fit(&mut self, app: &mut App, scale: f32) {
        if let Some(size) = self.fit.as_mut().and_then(|fit| fit.ask(app)) {
            resize(app, size, scale);
        }
    }

    fn frame(&mut self, app: &mut App) {
        self.woken.set(false);
        let (width, height) = app.surface_size();
        if (self.renderer.width(), self.renderer.height()) != (width, height) {
            self.renderer.resize(width, height);
        }
        self.renderer.render(&app.frame());
        self.fit.take_if(|fit| !fit.lasts());
        if let Some(title) = app.take_window_title() {
            self.title = title;
        }
    }
}

/// Gives the window that `app` acts on another size.
fn resize(app: &mut App, size: Size, scale: f32) {
    app.set_viewport(size, scale);
    app.set_window_state(WindowState::default().with_size(size));
}

/// The app of a run and its windows.
struct Run {
    app: App,
    windows: Windows,
}

/// The windows that are open, in the order they opened.
struct Windows {
    shown: Vec<Window>,
    run_until: RunUntil,
    scale: f32,
    /// Whether the app ended the run, so nothing of it runs anymore.
    over: bool,
}

impl Run {
    /// Creates the app and lets its first window come to rest.
    ///
    /// Animations end at once, so no picture depends on when it was taken.
    ///
    /// With `is_sized` the first window keeps its `size` whatever its content wants.
    fn open(setup: Setup, size: Size, is_sized: bool, scale: f32) -> (Run, Option<FrameScript>) {
        let options = setup.options;
        let config = AppConfig {
            viewport: size,
            scale,
            clear_color: options.window.clears_with(false),
            repaint: options.repaint,
        };
        let mut app = (setup.build)(config, &|app| {
            app.set_window_title(options.window.title.clone());
            app.set_role(&options.window.role);
            app.set_languages(&options.languages);
            app.set_window_state(WindowState::default().with_size(size));
            app.set_system_reduced_motion(true);
        });
        let mut first = Window::new(&app, app.root_surface(), &options.window);
        first.fit.take_if(|_| is_sized);
        app.configure(setup.configure);
        let mut windows = Windows {
            shown: vec![first],
            run_until: options.run_until,
            scale,
            over: false,
        };
        windows.settle(&mut app);
        (Run { app, windows }, setup.script)
    }

    /// Runs the attempts of a frame script until it breaks or the run ends.
    fn attempt(&mut self, mut script: FrameScript) -> Result<(), PlatformError> {
        let Run { app, windows } = self;
        while !windows.over {
            if script.next == ATTEMPTS {
                return Err(failed(format!(
                    "the frame script did not stop within {ATTEMPTS} attempts"
                )));
            }
            let Some(step) = script.begin(true, app) else {
                break;
            };
            windows.obey(app);
            windows.frame(app, |_, _| true);
            script.complete(step, app.stats(), None);
        }
        Ok(())
    }
}

impl Windows {
    /// Runs frames until the app has nothing more to draw, and returns whether
    /// there were any.
    fn settle(&mut self, app: &mut App) -> bool {
        for round in 0..SETTLE_FRAMES {
            self.obey(app);
            if self.over {
                return round > 0;
            }
            app.run_due_timers();
            if !self.frame(app, |window, app| window.woken.get() || app.needs_frame()) {
                return round > 0;
            }
        }
        true
    }

    /// Lets the app come to rest after a step of a script. If there is nothing
    /// to draw, the script waits for something, so time goes on.
    fn wait(&mut self, app: &mut App) {
        if !self.settle(app) && !self.over {
            std::thread::sleep(PAUSE);
            self.settle(app);
        }
    }

    /// Draws the windows that `wants` one, and returns whether any did.
    fn frame(&mut self, app: &mut App, wants: impl Fn(&Window, &App) -> bool) -> bool {
        app.run_tasks();
        let root = app.root_surface();
        if self.shown.iter().all(|window| window.id != root) {
            app.run_waiting_work();
        }
        let mut any = false;
        for window in &mut self.shown {
            if let Some(mut surface) = app.surface_mut(window.id)
                && {
                    window.fit(&mut surface, self.scale);
                    wants(window, &surface)
                }
            {
                window.frame(&mut surface);
                any = true;
            }
        }
        any
    }

    /// Opens and closes the windows as the app asks for it.
    fn obey(&mut self, app: &mut App) {
        while app.has_window_requests() && !self.over {
            for change in app.take_window_changes() {
                match change {
                    WindowChange::Open {
                        surface,
                        attributes,
                        ..
                    } => self.open(app, surface, &attributes),
                    WindowChange::Closed(surface) => self.close(app, surface),
                    _ => {}
                }
            }
            for (surface, command) in app.take_window_commands() {
                match command {
                    WindowCommand::Close => self.close(app, surface),
                    WindowCommand::Quit => self.end(),
                    WindowCommand::SetSize(size) => {
                        if let Some(mut window) = app.surface_mut(surface) {
                            resize(&mut window, size, self.scale);
                        }
                        for window in &mut self.shown {
                            window.fit.take_if(|_| window.id == surface);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn open(&mut self, app: &mut App, surface: SurfaceId, attributes: &WindowAttributes) {
        if is_translucent(attributes) {
            app.set_surface_state(surface, SurfaceState::Failed(SurfaceError::Refused));
            return;
        }
        app.set_surface_state(surface, SurfaceState::Open);
        if let Some(mut window) = app.surface_mut(surface) {
            window.set_viewport(attributes.size, self.scale);
            self.shown.push(Window::new(&window, surface, attributes));
        }
    }

    fn close(&mut self, app: &mut App, surface: SurfaceId) {
        self.shown.retain(|window| window.id != surface);
        let is_first = surface == app.root_surface();
        app.set_surface_state(surface, SurfaceState::Closed);
        let ends = match self.run_until {
            RunUntil::FirstWindowCloses => is_first,
            RunUntil::LastWindowCloses => self.shown.is_empty(),
            RunUntil::Quit => false,
        };
        if ends {
            self.end();
        }
    }

    fn end(&mut self) {
        self.over = true;
        self.shown.clear();
    }
}

/// Reads `variables` as the environment of a run, one `NAME=value` on a line up
/// to an empty line, and what follows as its script.
#[cfg(fuzzing)]
pub(crate) fn fuzz(input: &str) {
    let (variables, script) = input.split_once("\n\n").unwrap_or((input, ""));
    let get = |name: &str| {
        let mut lines = variables.lines().filter_map(|line| line.split_once('='));
        let (_, value) = lines.find(|(known, _)| *known == name)?;
        Some(OsString::from(value))
    };
    if let Ok(Some(request)) = Request::read(get)
        && let Some(path) = &request.snap
    {
        let _ = snapshot_path(path, 1);
    }
    let _ = Script::parse(script);
}

#[cfg(test)]
#[path = "headless_cli_tests.rs"]
mod tests;
