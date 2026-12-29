//! What the dialogs show, and the answers that they give.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::Read;
use std::rc::Rc;
use std::time::Duration;

use smudge::commands;
use smudge::core::app::App;
use smudge::core::channel::channel;
use smudge::core::element::AnyElement;
use smudge::core::input::{Handled, Key, PointerButton};
use smudge::core::path::{LineCap, LineJoin};
use smudge::core::reactive::flush;
use smudge::core::semantics::Role;
use smudge::core::stylesheet::Stylesheet;
use smudge::core::timer;
use smudge::core::window::{SurfaceRole, ToplevelKind};
use smudge::prelude::*;
#[cfg(feature = "locale")]
use smudge::widgets::CalendarExt as _;
use smudge::widgets::{
    Date, ROW_HEIGHT, calendar, checkbox, color_panel, date_field, dropdown, number_field, slider,
    window_frame,
};

use crate::args::{Call, Field, FieldKind, Kind, List, Scale, Sign, write_date};
use crate::color;
use crate::feed::{Latest, Progress, follow};

/// The most room that a dialog takes on its own.
const ROOM: Size = Size::new(720.0, 600.0);

/// The width of a line in a long text.
const LINE: f32 = 440.0;

/// How many rows a list shows before it scrolls.
const ROWS: usize = 12;

/// What a frame that the app draws itself takes beside the content.
const FRAME: Size = Size::new(2.0, 32.0);

/// The width of a letter in a list, about, and what a cell has beside its text.
const LETTER: f32 = 9.0;
const CELL: f32 = 32.0;

/// How long after a click on a row a second one accepts it.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What a button or a key does.
type Action = Rc<dyn Fn()>;

/// How a dialog ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    /// The user accepted it with these values.
    Accepted(Vec<String>),
    /// The user canceled it.
    Canceled,
    /// Nobody answered in time.
    TimedOut,
}

/// Where a dialog leaves its ending. Clones share it.
#[derive(Clone, Debug, Default)]
pub struct Answer(Rc<RefCell<Option<Ending>>>);

impl Answer {
    /// Returns how the dialog ended, or `None` while nobody answered.
    pub fn get(&self) -> Option<Ending> {
        self.0.borrow().clone()
    }

    /// Ends the dialog, unless it ended before.
    fn give(&self, ending: Ending) {
        self.0.borrow_mut().get_or_insert(ending);
        commands::quit();
    }
}

/// The part of a dialog above its buttons.
struct Part {
    content: AnyElement,
    /// Returns the values to print.
    values: Rc<dyn Fn() -> Vec<String>>,
    /// Returns whether the dialog can be accepted.
    ready: Rc<dyn Fn() -> bool>,
    /// What stands beside the buttons.
    note: Option<AnyElement>,
    /// Whether the content scrolls by itself.
    scrolls: bool,
}

impl Part {
    fn new(content: impl IntoElement, values: impl Fn() -> Vec<String> + 'static) -> Part {
        Part {
            content: content.into_any(),
            values: Rc::new(values),
            ready: Rc::new(|| true),
            note: None,
            scrolls: false,
        }
    }
}

/// Returns the options of the window for `call`. Its size is that of the
/// content once [`prepare`] ran with the same `size`.
pub fn window(call: &Call, size: &Rc<Cell<Size>>) -> WindowOptions {
    let resizable = matches!(call.kind, Kind::List(_));
    let content = Rc::clone(size);
    let options = WindowOptions {
        window: WindowAttributes::new()
            .title(&*call.title)
            .app_id("smudge-dialog")
            .size(size.get())
            .resizable(resizable)
            .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: false })),
        client_frame: Some(Rc::new(move |root| {
            let content = content.get();
            commands::set_size(Size::new(
                content.width + FRAME.width,
                content.height + FRAME.height,
            ));
            window_frame(root).floating().into_any()
        })),
        ..WindowOptions::default()
    };
    #[cfg(feature = "locale")]
    let options = options.languages(crate::languages::texts::LANGUAGES);
    options
}

/// Gives `app`, which shows `call`, its look, the size of its content and the
/// focus.
pub fn prepare(app: &mut App, call: &Call, size: &Cell<Size>) {
    if call.theme.is_some() {
        app.set_color_scheme(call.theme);
    }
    app.add_stylesheet(Stylesheet::parse("dialog.css", include_str!("dialog.css")));
    let room = Size::new(
        call.width.unwrap_or(ROOM.width),
        call.height.unwrap_or(ROOM.height),
    );
    let wanted = app.wanted_size(room);
    size.set(Size::new(
        call.width.unwrap_or(wanted.width.ceil()),
        call.height.unwrap_or(wanted.height.ceil()),
    ));
    commands::set_size(size.get());
    if matches!(call.kind, Kind::Calendar(_)) {
        let nodes = app.semantics_nodes();
        if let Some(days) = nodes.iter().find(|node| node.role == Role::Table) {
            app.request_focus(days.id);
        }
    }
}

/// Builds the dialog for `call`, which leaves its ending in `answer`. A dialog
/// that shows progress reads it from `input`.
pub fn dialog(call: &Call, input: impl Read + Send + 'static, answer: &Answer) -> Element<Panel> {
    // The part comes after this, because a list and a task accept on their own.
    let accepts: Rc<RefCell<Option<Action>>> = Rc::default();
    let accept: Action = {
        let accepts = Rc::clone(&accepts);
        Rc::new(move || {
            let accept = accepts.borrow().clone();
            if let Some(accept) = accept {
                accept();
            }
        })
    };
    let name = if call.text.is_empty() {
        call.title.clone()
    } else {
        call.text.clone()
    };
    let part = match &call.kind {
        Kind::Message(sign) => message(*sign, &call.text),
        Kind::Question { .. } => message(Sign::Question, &call.text),
        Kind::Entry(start) => entry(start, false, &name),
        Kind::Password => entry("", true, &name),
        Kind::Progress {
            share, auto_close, ..
        } => progress_of_task(*share, *auto_close, &call.text, input, Rc::clone(&accept)),
        Kind::List(rows) => list(rows, &name, Rc::clone(&accept)),
        Kind::Calendar(start) => days(*start, &name),
        Kind::Scale(range) => scale(range, &name),
        Kind::Color(start) => color_of(*start, &name),
        Kind::Forms(fields) => form(fields),
    };
    {
        let (values, ready, answer) = (part.values, Rc::clone(&part.ready), answer.clone());
        *accepts.borrow_mut() = Some(Rc::new(move || {
            // Enter can follow the last letter before what depends on it ran.
            flush();
            if ready() {
                answer.give(Ending::Accepted(values()));
            }
        }));
    }
    let cancel: Action = {
        let answer = answer.clone();
        Rc::new(move || answer.give(Ending::Canceled))
    };
    if let Some(timeout) = call.timeout {
        let answer = answer.clone();
        timer::after(timeout, move || answer.give(Ending::TimedOut));
    }

    let has_text = matches!(
        call.kind,
        Kind::Message(_) | Kind::Question { .. } | Kind::Progress { .. }
    );
    let mut body = column().class("body");
    if !has_text && !call.text.is_empty() {
        body = body.child(label(&*call.text).max_width(px(LINE)));
    }
    let body = body.child(part.content);
    let body = if part.scrolls {
        body.grow(1.0).min_height(px(0.0)).into_any()
    } else {
        scroll(body).grow(1.0).into_any()
    };

    let default_cancel = matches!(
        call.kind,
        Kind::Question {
            default_cancel: true
        }
    );
    let (can_cancel, focuses_button) = match call.kind {
        Kind::Message(_) => (false, true),
        Kind::Question { .. } => (true, true),
        Kind::Progress { can_cancel, .. } => (can_cancel, false),
        _ => (true, false),
    };
    let mut buttons = row().class("buttons");
    if let Some(note) = part.note {
        buttons = buttons.child(note);
    }
    buttons = buttons.child(spacer());
    if can_cancel {
        let cancel = Rc::clone(&cancel);
        let mut no = button(&*call.cancel).on_press(move || cancel());
        if default_cancel {
            no = no.primary().autofocus();
        }
        buttons = buttons.child(no);
    }
    let (press, ready) = (Rc::clone(&accept), part.ready);
    let mut yes = button(&*call.ok)
        .disabled(move || !ready())
        .on_press(move || press());
    if !default_cancel {
        yes = yes.primary();
        if focuses_button {
            yes = yes.autofocus();
        }
    }
    let buttons = buttons.child(yes);

    let is_message = matches!(call.kind, Kind::Message(_));
    let root = if can_cancel || is_message {
        column().autofocus_first()
    } else {
        // No part can take the focus while the task runs, and without it no key
        // comes here.
        column().autofocus()
    };
    root.class("dialog")
        .width(pct(100.0))
        .height(pct(100.0))
        .on_unhandled_key(move |event| {
            if event.repeat {
                return Handled::No;
            }
            match event.key {
                Key::Enter if default_cancel => cancel(),
                Key::Enter => accept(),
                Key::Escape if is_message => accept(),
                Key::Escape if can_cancel => cancel(),
                _ => return Handled::No,
            }
            Handled::Yes
        })
        .child(body)
        .child(buttons)
}

/// Builds a text beside its sign.
fn message(sign: Sign, text: &str) -> Part {
    let text: Rc<str> = text.into();
    let shown = Rc::clone(&text);
    let text = selection_scope(
        || Rc::from([()]),
        move |()| String::from(&*text),
        move || label(&*shown).selectable(()).max_width(px(LINE)),
    );
    let content = row()
        .class("message")
        .child(picture(sign))
        .child(column().class("text").child(text));
    Part::new(content, Vec::new)
}

/// Draws `sign`.
fn picture(sign: Sign) -> Element<Canvas> {
    let class = match sign {
        Sign::Info => "info",
        Sign::Question => "question",
        Sign::Warning => "warning",
        Sign::Error => "error",
    };
    canvas(move |painter| {
        let side = painter.size().width;
        let at = |x: f32, y: f32| Point {
            x: x * side,
            y: y * side,
        };
        let ink = painter.color();
        let paper = painter.theme().color(ColorToken::WINDOW);
        let line = |width: f32| Stroke::new(width * side, paper).with_cap(LineCap::Round);
        match sign {
            Sign::Warning => {
                let shape = Path::polygon([at(0.5, 0.12), at(0.93, 0.86), at(0.07, 0.86)]);
                let round = Stroke::new(0.12 * side, ink).with_join(LineJoin::Round);
                painter.draw(PathPaint::filled(shape, ink).with_stroke(round));
                painter.stroke(&Path::line(at(0.5, 0.36), at(0.5, 0.58)), line(0.09));
                painter.fill(&Path::circle(at(0.5, 0.755), 0.055 * side), paper);
            }
            _ => painter.fill(&Path::circle(at(0.5, 0.5), 0.5 * side), ink),
        }
        match sign {
            Sign::Info => {
                painter.fill(&Path::circle(at(0.5, 0.28), 0.06 * side), paper);
                painter.stroke(&Path::line(at(0.5, 0.47), at(0.5, 0.73)), line(0.1));
            }
            Sign::Question => {
                let hook = Path::new()
                    .move_to(at(0.36, 0.38))
                    .cubic_to(at(0.37, 0.19), at(0.65, 0.19), at(0.65, 0.38))
                    .cubic_to(at(0.65, 0.5), at(0.5, 0.49), at(0.5, 0.61));
                painter.stroke(&hook, line(0.09));
                painter.fill(&Path::circle(at(0.5, 0.77), 0.055 * side), paper);
            }
            Sign::Error => {
                for (from, to) in [(0.34, 0.66), (0.66, 0.34)] {
                    painter.stroke(&Path::line(at(from, 0.34), at(to, 0.66)), line(0.1));
                }
            }
            Sign::Warning => {}
        }
    })
    .class("sign")
    .class(class)
}

/// Builds a field for a line of text, or for a password.
fn entry(start: &str, is_password: bool, name: &str) -> Part {
    let text = RwSignal::new(start.to_owned());
    let input = text_input(text.clone())
        .password(is_password)
        .accessible_label(name);
    Part::new(input, move || vec![text.get()])
}

/// Builds the bar of a task that `input` tells about.
fn progress_of_task(
    share: Option<f32>,
    auto_close: bool,
    text: &str,
    input: impl Read + Send + 'static,
    accept: Action,
) -> Part {
    let start = Progress {
        share,
        text: Some(text.to_owned()),
        ended: false,
    };
    let progress = RwSignal::new(start.clone());
    let is_done = |progress: &Progress| progress.ended || progress.share == Some(1.0);
    let news = progress.clone();
    let sender = channel(move |latest: Latest| {
        let now = latest.take();
        let done = is_done(&now);
        news.set(now);
        if done && auto_close {
            accept();
        }
    });
    follow(input, start, sender);
    let (words, bar, percent, ready) = (
        progress.clone(),
        progress.clone(),
        progress.clone(),
        progress,
    );
    let content = column()
        .class("progress")
        .child(
            label(move || words.with(|progress| progress.text.clone().unwrap_or_default()))
                .max_width(px(LINE)),
        )
        .child(smudge::widgets::progress(move || {
            bar.with(|progress| match progress.share {
                None if progress.ended => Some(1.0),
                share => share,
            })
        }))
        .child(
            label(move || {
                percent.with(|progress| match progress.share {
                    Some(share) => format!("{} %", (share * 100.0).round()),
                    None if progress.ended => "Done".to_owned(),
                    None => "Working".to_owned(),
                })
            })
            .class("note"),
        );
    Part {
        ready: Rc::new(move || ready.with(is_done)),
        ..Part::new(content, Vec::new)
    }
}

/// Builds the table for `list`. A second click on a row runs `accept`.
fn list(list: &List, name: &str, accept: Action) -> Part {
    let count = list.columns.len().max(1);
    let items: Rc<[String]> = list.items.as_slice().into();
    let rows: Rc<[usize]> = (0..items.len().div_ceil(count)).collect();
    let longest = |column: usize| {
        let cells = items.iter().skip(column).step_by(count).take(1_000);
        let title = list
            .columns
            .get(column)
            .map_or(0, |title| title.chars().count());
        let widest = cells.map(|item| item.chars().count()).max();
        widest.unwrap_or(0).max(title).clamp(2, 60) as f32 * LETTER + CELL
    };
    let wanted: Vec<f32> = (0..count).map(longest).collect();
    let whole: f32 = wanted.iter().sum();
    let columns = (0..count).map(|column| {
        let title = list.columns.get(column).cloned().unwrap_or_default();
        Column::new(title, 100.0, 40.0, Align::Start, false)
    });

    let (all, cells) = (Rc::clone(&rows), Rc::clone(&items));
    let clicked = Rc::new(Cell::new(None));
    let view = table(
        columns,
        move || Rc::clone(&all),
        |row| *row,
        move |row, column| {
            let text = cells.get(row * count + column);
            let (row, clicked, accept) = (*row, Rc::clone(&clicked), Rc::clone(&accept));
            smudge::widgets::row()
                .class("cell")
                .on_button_down(move |event| {
                    let now = timer::now();
                    let is_second =
                        clicked
                            .replace(Some((row, now)))
                            .is_some_and(|(before, then)| {
                                before == row && now.duration_since(then) < DOUBLE_CLICK
                            });
                    if is_second && event.button == PointerButton::Primary {
                        accept();
                    }
                    Handled::No
                })
                .child(
                    label(text.cloned().unwrap_or_default())
                        .max_lines(Some(1))
                        .truncate(Truncate::End),
                )
        },
    )
    .multiple(list.multiple)
    .accessible_label(name);

    let (selection, focused) = (view.selection(), view.focused());
    focused.set(rows.first().copied());
    if !list.multiple {
        let selection = selection.clone();
        let follow = RenderEffect::new(move || {
            if let Some(row) = focused.get() {
                selection.set(HashSet::from([row]));
            }
        });
        Owner::on_cleanup(move || drop(follow));
    }
    let widths = view.widths();
    let shown = rows.len().clamp(3, ROWS) + usize::from(!list.columns.is_empty());
    let width = whole.clamp(320.0, 640.0);
    let content = column()
        .class("list")
        .class(if list.columns.is_empty() {
            "untitled"
        } else {
            "titled"
        })
        .width(pct(100.0))
        .min_width(px(width))
        .height(px(shown as f32 * ROW_HEIGHT + 2.0))
        .grow(1.0)
        .on_layout(move |rect| {
            let room = rect.width() - 2.0;
            widths.set(fit(&wanted, room));
        })
        .child(view.height(pct(100.0)));

    let (chosen, total, multiple) = (selection.clone(), rows.len(), list.multiple);
    let note = label(move || match chosen.with(HashSet::len) {
        _ if total == 0 => "Nothing to choose from".to_owned(),
        chosen if multiple => format!("{chosen} of {total} chosen"),
        _ => format!("{total} in the list"),
    });
    let some = selection.clone();
    let print = list.print;
    Part {
        note: Some(note.class("note").into_any()),
        ready: Rc::new(move || multiple && total > 0 || some.with(|chosen| !chosen.is_empty())),
        scrolls: true,
        ..Part::new(content, move || {
            let mut chosen: Vec<usize> = selection.with(|chosen| chosen.iter().copied().collect());
            chosen.sort_unstable();
            let item = |row: usize| items.get(row * count + print).cloned();
            chosen
                .into_iter()
                .map(|row| item(row).unwrap_or_default())
                .collect()
        })
    }
}

/// Returns the widths of columns that want `wanted` and get `room` together.
/// What is missing goes from the widest ones, so a short column stays whole.
fn fit(wanted: &[f32], room: f32) -> Vec<f32> {
    let whole: f32 = wanted.iter().sum();
    if whole <= room {
        return wanted.iter().map(|width| width * room / whole).collect();
    }
    let mut sorted = wanted.to_vec();
    sorted.sort_by(f32::total_cmp);
    let (mut left, mut limit) = (room, room);
    for (at, width) in sorted.iter().enumerate() {
        limit = left / (sorted.len() - at) as f32;
        if *width > limit {
            break;
        }
        left -= width;
    }
    wanted.iter().map(|width| width.min(limit)).collect()
}

/// Returns the day that it is in UTC, because the system does not tell the
/// time zone.
fn today() -> Option<Date> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    Date::from_unix_days(i64::try_from(now.ok()?.as_secs() / 86_400).ok()?)
}

/// Builds a calendar that starts with a day.
fn days(start: Option<Date>, name: &str) -> Part {
    let day = RwSignal::new(start.or_else(today));
    let content = calendar(day.clone()).accessible_label(name);
    #[cfg(feature = "locale")]
    let content = content.locale(|| crate::languages::texts::formats().calendar());
    Part::new(content, move || {
        day.get().map(write_date).into_iter().collect()
    })
}

/// Builds a slider with a field for the number.
fn scale(range: &Scale, name: &str) -> Part {
    let Scale {
        value,
        min,
        max,
        step,
        decimals,
    } = *range;
    let number = RwSignal::new(value);
    let content = row()
        .class("scale")
        .child(
            slider(number.clone(), min..=max, step)
                .grow(1.0)
                .accessible_label(name),
        )
        .child(number_field(name, number.clone(), min..=max, step));
    Part::new(content, move || {
        vec![format!("{:.decimals$}", number.get())]
    })
}

/// Builds the controls for a color.
fn color_of(start: Color, name: &str) -> Part {
    let chosen = RwSignal::new(start);
    let shown = chosen.clone();
    let content = row()
        .class("color")
        .child(color_panel(chosen.clone()).accessible_label(name))
        .child(
            panel()
                .class("sample")
                .background(move || shown.get().into()),
        );
    Part::new(content, move || vec![color::write(chosen.get())])
}

/// Builds the fields of a form, each below its name.
fn form(fields: &[Field]) -> Part {
    let mut values: Vec<Box<dyn Fn() -> String>> = Vec::new();
    let mut content = column().class("form");
    for Field { name, kind } in fields {
        let control = match kind {
            FieldKind::Entry | FieldKind::Password => {
                let text = RwSignal::new(String::new());
                let input = text_input(text.clone())
                    .password(*kind == FieldKind::Password)
                    .accessible_label(&**name);
                values.push(Box::new(move || text.get()));
                input.into_any()
            }
            FieldKind::Date => {
                let day = RwSignal::new(None);
                let input = date_field(day.clone()).accessible_label(&**name);
                values.push(Box::new(move || {
                    day.get().map_or_else(String::new, write_date)
                }));
                input.into_any()
            }
            FieldKind::Check => {
                let checked = RwSignal::new(false);
                content = content.child(checkbox(&**name, checked.clone()));
                values.push(Box::new(move || checked.get().to_string()));
                continue;
            }
            FieldKind::Choice(choices) => {
                let chosen = RwSignal::new(0);
                let (shown, taken) = (choices.clone(), choices.clone());
                let input =
                    dropdown(move || shown.clone(), chosen.clone()).accessible_label(&**name);
                values.push(Box::new(move || {
                    taken.get(chosen.get()).cloned().unwrap_or_default()
                }));
                input.into_any()
            }
        };
        content = content.child(
            column()
                .class("field")
                .child(label(&**name).class("name"))
                .child(control),
        );
    }
    Part::new(content, move || {
        values.iter().map(|value| value()).collect()
    })
}
