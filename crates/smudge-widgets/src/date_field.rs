//! The fields for a date and for a time of day, which a person types or picks.

use std::rc::Rc;

use smudge_core::element::{Element, Placement};
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::tree::Dirty;
use smudge_text::{TextInput, TextInputExt, text_input};

use crate::calendar::{Config, popup};
use crate::combobox::with_toggle;
use crate::date::{Date, Time};
use crate::dropdown::options;
use crate::marks::Shape;

/// How many minutes lie between two times of the list of a [`time_field`].
const STEP: u32 = 30;

/// Creates a field for a date, which the person types or picks from a
/// [`calendar`](crate::calendar) below it.
///
/// The text shows the date that `date` holds as the
/// [locale](crate::CalendarExt::locale) writes it, `2026-03-09` by default. It
/// is read on Enter and when the focus leaves the field. An empty text writes
/// `None`, and one that is no date, or none that is
/// [allowed](crate::CalendarExt::allowed), goes back to the date before. A date
/// that starts with a year of four digits is read in any locale.
///
/// Down or a press on the button at its end opens the calendar on the date. A
/// day picked there goes into the field and closes it, and Escape or a press
/// outside closes it unchanged.
///
/// The element is a [`text_input`], so [`placeholder`](TextInputExt::placeholder),
/// [`accessible_label`](Element::accessible_label), sizes and
/// [`field`](crate::field) work on it.
/// [`on_key_first`](TextInputExt::on_key_first) is taken. It matches
/// `text-input` and `combobox.date`, with the parts of a
/// [`combobox`](crate::combobox), and `:expanded` while the calendar is open,
/// which lies in a `calendar-popup`.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::{CalendarExt, Date, date_field, field};
///
/// let start = RwSignal::new(Date::new(2026, 3, 9));
/// let form = field("Start", date_field(start).today(|| Date::new(2026, 3, 12)));
/// ```
#[track_caller]
pub fn date_field(date: RwSignal<Option<Date>>) -> Element<TextInput> {
    let config = Config::new();
    let (write, read) = (config.locale(), config.locale());
    let (allows, held) = (config.clone(), config.clone());
    let picks = date.clone();
    typed(
        date,
        Shape::Calendar,
        move |date| write.with(|locale| locale.write(&locale.short_date, date)),
        move |text| {
            let date = read.read(|locale| locale.read_date(text));
            date.filter(|date| allows.allows(*date))
        },
        &config,
        move |field, open| {
            let close = open.clone();
            field
                .class("date")
                .overlay(open, Placement::Below, move || {
                    let close = close.clone();
                    popup(picks.clone(), held.clone(), move || close.set(false))
                })
        },
    )
}

/// Creates a field for a time of day, which the person types or picks from a
/// list of every half hour below it.
///
/// The text shows the time that `time` holds with the clock of the
/// [locale](crate::CalendarExt::locale), which counts 24 hours by default. It
/// is read on Enter and when the focus leaves the field, and may be short, such
/// as `9`, `0930` or `9:30 pm`. An empty text writes `None`, and one that is no
/// time goes back to the time before.
///
/// Down or a press on the button at its end opens the list at the time. It is
/// the `listbox` of a [`dropdown`](crate::dropdown) with the same keys.
///
/// The element is a [`text_input`] like a [`date_field`], and matches
/// `combobox.time`.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::{Time, field, time_field};
///
/// let start = RwSignal::new(Time::new(9, 30));
/// let form = field("Starts at", time_field(start));
/// ```
#[track_caller]
pub fn time_field(time: RwSignal<Option<Time>>) -> Element<TextInput> {
    let config = Config::new();
    let (write, read, names) = (config.locale(), config.locale(), config.locale());
    let picks = time.clone();
    typed(
        time,
        Shape::Clock,
        move |time| write.with(|locale| locale.write_time(time)),
        move |text| read.read(|locale| locale.read_time(text)),
        &config,
        move |field, open| {
            let close = open.clone();
            field
                .class("time")
                .overlay(open, Placement::Below, move || {
                    let times: Vec<Time> = (0..24 * 60 / STEP)
                        .filter_map(|at| Time::new(at * STEP / 60, at * STEP % 60))
                        .collect();
                    let now = picks.read(|time| *time);
                    let start = now.map_or(0, |now| times.partition_point(|time| *time <= now) - 1);
                    let texts = names.read(|locale| {
                        let texts = times.iter().map(|time| locale.write_time(*time));
                        texts.collect()
                    });
                    let (picked, pick, close) = (picks.clone(), picks.clone(), close.clone());
                    let shown = times.clone();
                    options(
                        texts,
                        start,
                        move |at| picked.get() == Some(shown[at]),
                        move |at| {
                            close.set(false);
                            pick.set(Some(times[at]));
                        },
                    )
                })
        },
    )
}

/// Builds the text field of `value`, which `show` writes and `read` reads. The
/// button with the mark `shape` opens what `overlay` adds to it.
#[track_caller]
fn typed<T: Copy + PartialEq + 'static>(
    value: RwSignal<Option<T>>,
    shape: Shape,
    show: impl Fn(T) -> String + 'static,
    read: impl Fn(&str) -> Option<T> + 'static,
    config: &Config,
    overlay: impl FnOnce(Element<TextInput>, RwSignal<bool>) -> Element<TextInput>,
) -> Element<TextInput> {
    struct Follow;
    let (text, open) = (crate::signal(String::new()), crate::signal(false));
    let written = {
        let value = value.clone();
        Rc::new(move || value.get().map_or_else(String::new, &show))
    };
    let put = {
        let text = text.clone();
        move |now: String| {
            if text.read(|text| *text != now) {
                text.set(now);
            }
        }
    };
    let commit: Rc<dyn Fn()> = {
        let (text, put, written) = (text.clone(), put.clone(), Rc::clone(&written));
        Rc::new(move || {
            let typed = text.read(|text| text.trim().to_owned());
            if typed == written() {
                return;
            }
            let next = read(&typed);
            if next.is_some() || typed.is_empty() {
                value.set(next);
            }
            put(written());
        })
    };
    let toggle = {
        let (open, commit) = (open.clone(), Rc::clone(&commit));
        move |wanted: Option<bool>| {
            commit();
            let now = open.read(|open| *open);
            open.set(wanted.unwrap_or(!now));
        }
    };
    let (press, expand, keys) = (toggle.clone(), toggle.clone(), toggle);
    let (expanded, shown, enter) = (open.clone(), open.clone(), Rc::clone(&commit));
    let field = text_input(text)
        .role(Role::ComboBox)
        .accessible_expanded(move || expanded.get())
        .on_expand(move |open| expand(Some(open)))
        .bind(Follow, move || put(written()), |_, ()| Dirty::Clean)
        .on_key_first(move |event| {
            if !event.pressed || shown.read(|open| *open) {
                return Handled::No;
            }
            let held = event.modifiers;
            match event.key {
                Key::Enter => {
                    enter();
                    Handled::No
                }
                Key::ArrowDown if !held.shift && !held.control && !held.meta => {
                    keys(Some(true));
                    Handled::Yes
                }
                _ => Handled::No,
            }
        })
        .on_focus_within(move |inside| {
            if !inside {
                commit();
            }
        });
    let field = with_toggle(field, shape, move || press(None));
    overlay(config.on(field), open)
}
