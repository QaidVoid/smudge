//! The command line.

use std::ffi::OsString;
use std::time::Duration;

use smudge::prelude::{Color, ColorScheme};
use smudge::widgets::Date;

use crate::color;

/// What `--help` prints.
pub const HELP: &str = include_str!("help.txt");

/// What a command line asks for.
#[derive(Debug, PartialEq)]
pub enum Request {
    /// The help.
    Help,
    /// A dialog.
    Show(Box<Call>),
}

/// A dialog, as the command line describes it.
#[derive(Debug, PartialEq)]
pub struct Call {
    /// What the dialog asks.
    pub kind: Kind,
    /// The title of the window.
    pub title: String,
    /// The text of the dialog, which may be empty.
    pub text: String,
    /// The text of the button that accepts.
    pub ok: String,
    /// The text of the button that cancels.
    pub cancel: String,
    /// The width of the window, if it is not to fit the content.
    pub width: Option<f32>,
    /// The height of the window, if it is not to fit the content.
    pub height: Option<f32>,
    /// How long the dialog waits for an answer.
    pub timeout: Option<Duration>,
    /// The look, if it is not that of the desktop.
    pub theme: Option<ColorScheme>,
    /// What stands between two values of the answer.
    pub separator: String,
    /// Whether every value of the answer ends with a NUL byte.
    pub null: bool,
}

/// What a dialog asks.
#[derive(Debug, PartialEq)]
pub enum Kind {
    /// Nothing: it only tells something.
    Message(Sign),
    /// A question with two answers.
    Question {
        /// Whether Enter gives the answer that cancels.
        default_cancel: bool,
    },
    /// A line of text, with the one to start with.
    Entry(String),
    /// A password.
    Password,
    /// Nothing, while a task runs.
    Progress {
        /// How much is done at the start, or `None` for a task of unknown
        /// length.
        share: Option<f32>,
        /// Whether the dialog closes when the task is done.
        auto_close: bool,
        /// Whether the user can cancel the task.
        can_cancel: bool,
    },
    /// Rows of a list.
    List(List),
    /// A day, with the one to start with.
    Calendar(Option<Date>),
    /// A number.
    Scale(Scale),
    /// A color, with the one to start with.
    Color(Color),
    /// Several values.
    Forms(Vec<Field>),
}

/// The picture beside a message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    /// An i in a circle.
    Info,
    /// An exclamation mark in a triangle.
    Warning,
    /// A cross in a circle.
    Error,
    /// A question mark in a circle.
    Question,
}

/// A list to choose from.
#[derive(Debug, Default, PartialEq)]
pub struct List {
    /// The titles of the columns. A list without titles has one column.
    pub columns: Vec<String>,
    /// The items, which fill the rows one after another. If the command line
    /// has none, they are on the standard input.
    pub items: Vec<String>,
    /// Whether the user can choose any number of rows.
    pub multiple: bool,
    /// The place of the column whose items are the answer, from 0.
    pub print: usize,
}

/// A range of numbers to choose from.
#[derive(Debug, PartialEq)]
pub struct Scale {
    /// The number to start with.
    pub value: f64,
    /// The smallest number.
    pub min: f64,
    /// The largest number.
    pub max: f64,
    /// The distance between two numbers.
    pub step: f64,
    /// How many decimals the numbers have.
    pub decimals: usize,
}

/// A value that a form asks for.
#[derive(Debug, PartialEq)]
pub struct Field {
    /// The name that the form shows.
    pub name: String,
    /// What the value is.
    pub kind: FieldKind,
}

/// The kinds of values in a form.
#[derive(Debug, PartialEq)]
pub enum FieldKind {
    /// A line of text.
    Entry,
    /// A password.
    Password,
    /// A day.
    Date,
    /// A box to check.
    Check,
    /// One of these values.
    Choice(Vec<String>),
}

/// The options that say which kind of dialog it is.
const KINDS: [&str; 12] = [
    "--info",
    "--warning",
    "--error",
    "--question",
    "--entry",
    "--password",
    "--progress",
    "--list",
    "--calendar",
    "--scale",
    "--color",
    "--forms",
];

/// Every other option, whether a value follows it, and the kinds that take it.
/// Those without a kind belong to all of them.
const OPTIONS: [(&str, bool, &[&str]); 31] = [
    ("--title", true, &[]),
    ("--text", true, &[]),
    ("--ok-label", true, &[]),
    ("--cancel-label", true, &[]),
    ("--width", true, &[]),
    ("--height", true, &[]),
    ("--timeout", true, &[]),
    ("--theme", true, &[]),
    ("--default-cancel", false, &["--question"]),
    ("--entry-text", true, &["--entry"]),
    ("--percentage", true, &["--progress"]),
    ("--pulsate", false, &["--progress"]),
    ("--auto-close", false, &["--progress"]),
    ("--no-cancel", false, &["--progress"]),
    ("--column", true, &["--list"]),
    ("--multiple", false, &["--list"]),
    ("--print-column", true, &["--list"]),
    ("--separator", true, &["--list", "--forms"]),
    ("--null", false, &["--list"]),
    ("--date", true, &["--calendar"]),
    ("--value", true, &["--scale"]),
    ("--min-value", true, &["--scale"]),
    ("--max-value", true, &["--scale"]),
    ("--step", true, &["--scale"]),
    ("--start", true, &["--color"]),
    ("--add-entry", true, &["--forms"]),
    ("--add-password", true, &["--forms"]),
    ("--add-calendar", true, &["--forms"]),
    ("--add-checkbox", true, &["--forms"]),
    ("--add-combo", true, &["--forms"]),
    ("--combo-values", true, &["--forms"]),
];

/// The options of a command line in their order, and what is left of it.
struct Given {
    options: Vec<(&'static str, String)>,
    rest: Vec<String>,
}

impl Given {
    /// Takes the value that `name` had last.
    fn take(&mut self, name: &str) -> Option<String> {
        let mut last = None;
        self.options.retain_mut(|(given, value)| {
            let is_it = *given == name;
            if is_it {
                last = Some(std::mem::take(value));
            }
            !is_it
        });
        last
    }

    fn has(&mut self, name: &str) -> bool {
        self.take(name).is_some()
    }

    /// Takes the number that `name` had last, if `allowed` lets it.
    fn number(&mut self, name: &str, allowed: fn(f64) -> bool) -> Result<Option<f64>, String> {
        let Some(text) = self.take(name) else {
            return Ok(None);
        };
        let number = text.trim().parse::<f64>().ok();
        let number = number.filter(|number| number.is_finite() && allowed(*number));
        number
            .map(Some)
            .ok_or_else(|| format!("{name} does not take {text:?}"))
    }
}

/// Reads a command line without the name of the program.
///
/// # Errors
///
/// Returns what is wrong with it, for a person to read.
///
/// ```
/// use dialog::args::{Kind, Request, parse};
///
/// let words = ["--entry", "--text=Your name", "--entry-text", "Ada"];
/// let Ok(Request::Show(call)) = parse(words.map(Into::into)) else {
///     panic!("a dialog");
/// };
/// assert_eq!(call.text, "Your name");
/// assert_eq!(call.kind, Kind::Entry("Ada".into()));
/// ```
pub fn parse(words: impl IntoIterator<Item = OsString>) -> Result<Request, String> {
    let mut words = words.into_iter().map(|word| {
        word.into_string()
            .map_err(|word| format!("{} is no UTF-8 text", word.display()))
    });
    let mut kind = None;
    let mut given = Given {
        options: Vec::new(),
        rest: Vec::new(),
    };
    while let Some(word) = words.next() {
        let word = word?;
        if matches!(&*word, "--help" | "-h") {
            return Ok(Request::Help);
        }
        if word == "--" {
            for word in words.by_ref() {
                given.rest.push(word?);
            }
            break;
        }
        if !word.starts_with('-') || word == "-" {
            given.rest.push(word);
            continue;
        }
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (&*word, None),
        };
        if let Some(name) = KINDS.iter().find(|known| **known == name) {
            if value.is_some() {
                return Err(format!("{name} takes no value"));
            }
            if let Some(first) = kind.replace(*name).filter(|first| first != name) {
                return Err(format!("{first} and {name} are two dialogs"));
            }
            continue;
        }
        let known = OPTIONS.iter().find(|(known, ..)| *known == name);
        let Some((name, takes_value, _)) = known else {
            return Err(format!("{name} is no option"));
        };
        let value = match (takes_value, value) {
            (true, None) => words
                .next()
                .transpose()?
                .ok_or_else(|| format!("{name} needs a value"))?,
            (false, Some(_)) => return Err(format!("{name} takes no value")),
            (_, value) => value.unwrap_or_default(),
        };
        given.options.push((name, value));
    }
    let kind = kind.ok_or("the kind of the dialog is missing, such as --info")?;
    for (name, _) in &given.options {
        let known = OPTIONS.iter().find(|(known, ..)| known == name);
        let kinds = known.map_or(&[][..], |(_, _, kinds)| *kinds);
        if !kinds.is_empty() && !kinds.contains(&kind) {
            return Err(format!("{name} belongs to {}", kinds.join(" and ")));
        }
    }
    show(kind, given).map(|call| Request::Show(Box::new(call)))
}

/// Works out the dialog of the kind `name`.
fn show(name: &str, mut given: Given) -> Result<Call, String> {
    let (mut ok, mut cancel) = ("OK", "Cancel");
    let (kind, title) = match name {
        "--info" => (Kind::Message(Sign::Info), "Information"),
        "--warning" => (Kind::Message(Sign::Warning), "Warning"),
        "--error" => (Kind::Message(Sign::Error), "Error"),
        "--question" => {
            (ok, cancel) = ("Yes", "No");
            let default_cancel = given.has("--default-cancel");
            (Kind::Question { default_cancel }, "Question")
        }
        "--entry" => {
            let start = given.take("--entry-text").unwrap_or_default();
            (Kind::Entry(start), "Entry")
        }
        "--password" => (Kind::Password, "Password"),
        "--progress" => (progress(&mut given)?, "Progress"),
        "--list" => (Kind::List(list(&mut given)?), "Choose"),
        "--calendar" => {
            let day = given.take("--date");
            let day = day.map(|day| {
                read_date(&day).ok_or_else(|| format!("{day:?} is no date such as 2026-03-09"))
            });
            (Kind::Calendar(day.transpose()?), "Choose a date")
        }
        "--scale" => (Kind::Scale(scale(&mut given)?), "Choose a number"),
        "--color" => {
            let start = given.take("--start");
            let start = start.map(|start| {
                color::read(&start).ok_or_else(|| format!("{start:?} is no color such as #336699"))
            });
            let start = start.transpose()?.unwrap_or(Color::rgb(0x35, 0x84, 0xe4));
            (Kind::Color(start), "Choose a color")
        }
        _ => (Kind::Forms(fields(&mut given)?), "Form"),
    };
    let text = given.take("--text");
    if given.rest.len() > usize::from(text.is_none()) {
        return Err(format!("{:?} is one text too many", given.rest.last()));
    }
    let size = |side: f64| (1.0..=16_384.0).contains(&side);
    let timeout = given.number("--timeout", |seconds| (0.0..=1e9).contains(&seconds))?;
    Ok(Call {
        kind,
        title: given.take("--title").unwrap_or_else(|| title.to_owned()),
        text: text.or_else(|| given.rest.pop()).unwrap_or_default(),
        ok: given.take("--ok-label").unwrap_or_else(|| ok.to_owned()),
        cancel: (given.take("--cancel-label")).unwrap_or_else(|| cancel.to_owned()),
        width: given.number("--width", size)?.map(|width| width as f32),
        height: given.number("--height", size)?.map(|height| height as f32),
        timeout: timeout.map(Duration::from_secs_f64),
        theme: match given.take("--theme").as_deref() {
            None => None,
            Some("light") => Some(ColorScheme::Light),
            Some("dark") => Some(ColorScheme::Dark),
            Some(other) => return Err(format!("{other:?} is no theme, only light and dark are")),
        },
        separator: given.take("--separator").unwrap_or_else(|| "\n".to_owned()),
        null: given.has("--null"),
    })
}

fn progress(given: &mut Given) -> Result<Kind, String> {
    let percent = given.number("--percentage", |percent| (0.0..=100.0).contains(&percent))?;
    let pulsate = given.has("--pulsate");
    Ok(Kind::Progress {
        share: (!pulsate).then(|| percent.unwrap_or(0.0) as f32 / 100.0),
        auto_close: given.has("--auto-close"),
        can_cancel: !given.has("--no-cancel"),
    })
}

fn list(given: &mut Given) -> Result<List, String> {
    let mut columns = Vec::new();
    for (name, value) in &mut given.options {
        if *name == "--column" {
            columns.push(std::mem::take(value));
        }
    }
    let count = columns.len().max(1);
    let print = given.number("--print-column", |place| {
        place >= 1.0 && place.fract() == 0.0
    })?;
    let print = print.unwrap_or(1.0) as usize;
    if print > count {
        return Err(format!("--print-column is {print}, and there are {count}"));
    }
    Ok(List {
        columns,
        items: std::mem::take(&mut given.rest),
        multiple: given.has("--multiple"),
        print: print - 1,
    })
}

fn scale(given: &mut Given) -> Result<Scale, String> {
    let decimals = |text: &str| text.split_once('.').map_or(0, |(_, after)| after.len());
    let written = given.options.iter();
    let written = written.filter(|(name, _)| matches!(*name, "--min-value" | "--step"));
    let decimals = written.map(|(_, text)| decimals(text)).max().unwrap_or(0);
    let min = given.number("--min-value", |_| true)?.unwrap_or(0.0);
    let max = given.number("--max-value", |_| true)?.unwrap_or(100.0);
    let step = given.number("--step", |step| step > 0.0)?.unwrap_or(1.0);
    let value = given.number("--value", |_| true)?.unwrap_or(min);
    if min >= max {
        return Err(format!("no number lies between {min} and {max}"));
    }
    if !(min..=max).contains(&value) {
        return Err(format!("--value {value} is not between {min} and {max}"));
    }
    Ok(Scale {
        value,
        min,
        max,
        step,
        decimals: decimals.min(12),
    })
}

fn fields(given: &mut Given) -> Result<Vec<Field>, String> {
    let mut fields: Vec<Field> = Vec::new();
    for (option, value) in &given.options {
        let kind = match *option {
            "--add-entry" => FieldKind::Entry,
            "--add-password" => FieldKind::Password,
            "--add-calendar" => FieldKind::Date,
            "--add-checkbox" => FieldKind::Check,
            "--add-combo" => FieldKind::Choice(Vec::new()),
            "--combo-values" => {
                let Some(FieldKind::Choice(values)) = fields.last_mut().map(|last| &mut last.kind)
                else {
                    return Err("--combo-values follows no --add-combo".to_owned());
                };
                values.extend(value.split('|').map(str::to_owned));
                continue;
            }
            _ => continue,
        };
        fields.push(Field {
            name: value.clone(),
            kind,
        });
    }
    if fields.is_empty() {
        return Err("--forms needs a field, such as --add-entry Name".to_owned());
    }
    let empty = |field: &&Field| field.kind == FieldKind::Choice(Vec::new());
    if let Some(field) = fields.iter().find(empty) {
        return Err(format!("--add-combo {:?} needs --combo-values", field.name));
    }
    Ok(fields)
}

/// Reads a date such as `2026-03-09`.
fn read_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    Date::new(year, month, parts.next()?.parse().ok()?)
}

/// Writes `date` as `2026-03-09`.
pub fn write_date(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}
