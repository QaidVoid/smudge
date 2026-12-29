//! The launcher, a field that finds a program and starts it. An input method
//! types into it as into every field of the compositor. A program can also be
//! dragged out of it, which gives another one its command and closes the launcher.

use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;

use smudge::commands;
use smudge::core::drag::{DragActions, DragPayload};
use smudge::core::dropped_file::DroppedFile;
use smudge::core::geometry::Rect;
use smudge::core::input::{Handled, Key};
use smudge::core::window::PopupPlace;
use smudge::prelude::*;

use crate::Compositor;
use crate::panel::entry;
use crate::windows::Menu;

/// The width of the launcher in logical pixels.
const WIDTH: f32 = 300.0;

/// How many programs show at once.
const SHOWN: usize = 6;

/// A program that the launcher offers.
#[derive(Clone, Debug)]
pub struct Program {
    /// Its name for people.
    pub name: String,
    /// The command that starts it, in the syntax of a shell.
    pub command: String,
}

/// Starts a program as a client of a display. It is in a process group of its
/// own, so it goes on when the compositor ends in a terminal. A thread waits for
/// its end, since the system keeps what is left of a program until then.
fn start(mut program: Command, display: &OsStr) {
    program.stdin(Stdio::null()).process_group(0);
    program.env("WAYLAND_DISPLAY", display);
    program.env_remove("WAYLAND_SOCKET").env_remove("DISPLAY");
    let started = program.spawn().and_then(|mut child| {
        let wait = move || child.wait();
        thread::Builder::new().spawn(wait)
    });
    if let Err(error) = started {
        eprintln!("{} did not start: {error}", program.get_program().display());
    }
}

/// What the launcher starts, and the display it does that on.
#[derive(Clone, Default)]
pub struct Programs {
    all: Rc<[Program]>,
    display: OsString,
    /// What opens a file.
    opener: Option<OsString>,
}

impl Programs {
    fn start(&self, index: usize) {
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(&self.all[index].command);
        start(shell, &self.display);
    }

    /// Whether anything opens files.
    pub fn can_open(&self) -> bool {
        self.opener.is_some()
    }

    /// Opens each of the files.
    pub fn open(&self, files: &[DroppedFile]) {
        let Some(opener) = &self.opener else { return };
        for path in files.iter().filter_map(DroppedFile::path) {
            let mut program = Command::new(opener);
            program.arg(path);
            start(program, &self.display);
        }
    }
}

impl Compositor {
    /// Sets the programs that the launcher offers. They become clients of the
    /// display with this name, which is the one the compositor listens on.
    pub fn offer_programs(&mut self, programs: Vec<Program>, display: impl Into<OsString>) {
        self.programs.all = programs.into();
        self.programs.display = display.into();
    }

    /// Sets the program that opens the files that somebody drops on the panel. It
    /// gets the path of one. The panel that opens next takes files.
    pub fn open_files_with(&mut self, program: impl Into<OsString>) {
        self.programs.opener = Some(program.into());
    }

    /// Opens the launcher in the upper part of the output. It has the keyboard
    /// until it closes, as the window menu does.
    pub fn open_launcher(&mut self) {
        self.close_menu();
        let programs = self.programs.clone();
        let whole = self.output_size();
        let (x, y) = ((whole.w as f32 - WIDTH) / 2.0, whole.h as f32 / 6.0);
        let (drawn, ()) = self.bars.open(move || ((), launcher(programs)));
        self.show_menu(Menu {
            drawn,
            anchor: PopupPlace::new(Rect::new(x, y, x, y)).grab(true),
            place: Default::default(),
            owner: None,
            name: Rc::default(),
        });
    }
}

/// The first program that fits is chosen, until the arrow keys choose another
/// one that does.
fn launcher(programs: Programs) -> impl IntoElement {
    let search = RwSignal::new(String::new());
    let arrowed = RwSignal::new(None);
    let (all, needle) = (Rc::clone(&programs.all), search.clone());
    let found = Memo::new(move || {
        let needle = needle.get().trim().to_lowercase();
        let fits = |index: &usize| all[*index].name.to_lowercase().contains(&needle);
        (0..all.len()).filter(fits).take(SHOWN).collect::<Vec<_>>()
    });
    let (fitting, wanted) = (found.clone(), arrowed.clone());
    let chosen = Memo::new(move || {
        let found = fitting.get();
        let wanted = wanted.get().filter(|index| found.contains(index));
        wanted.or(found.first().copied())
    });

    let (fitting, current, offered) = (found.clone(), chosen.clone(), Rc::clone(&programs.all));
    let start = Rc::new(move |index: usize| {
        programs.start(index);
        commands::close();
    });
    let press = Rc::clone(&start);
    let field = text_input(search)
        .autofocus()
        .placeholder("Start a program")
        .on_key_first(move |event| {
            let step = match event.key {
                Key::Enter => 0,
                Key::ArrowDown => 1,
                Key::ArrowUp => -1,
                _ => return Handled::No,
            };
            let Some(index) = current.get().filter(|_| event.pressed) else {
                return Handled::Yes;
            };
            if step == 0 {
                start(index);
                return Handled::Yes;
            }
            let found = fitting.get();
            let place = found.iter().position(|one| *one == index);
            let place = place.and_then(|place| place.checked_add_signed(step));
            if let Some(next) = place.and_then(|place| found.get(place)) {
                arrowed.set(Some(*next));
            }
            Handled::Yes
        });
    let list = for_each(
        move || found.get(),
        |index| *index,
        move |index| {
            let Program { name, command } = offered[index].clone();
            let (preview, chosen, press) = (name.clone(), chosen.clone(), press.clone());
            entry(move || name.clone(), move || chosen.get() == Some(index))
                .on_press(move || press(index))
                .drag_source(move || index)
                .drag_preview(move || {
                    let name = label(preview.clone()).class("caption");
                    let card = row().background(ColorToken::ACCENT).padding(px(6.0));
                    card.child(name.text_color(ColorToken::ACCENT_TEXT))
                })
                .drag_out(
                    move || DragPayload::Text(command.clone()),
                    DragActions::COPY,
                )
                .on_drag_end(|is_taken| {
                    if is_taken {
                        commands::close();
                    }
                })
        },
    );
    column()
        .background(ColorToken::SURFACE)
        .width(px(WIDTH))
        .padding(px(8.0))
        .gap(px(6.0))
        .child(field)
        .child(list.direction(Direction::Column))
}
