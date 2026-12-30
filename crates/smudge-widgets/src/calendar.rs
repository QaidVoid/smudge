//! The calendar, which shows the days of a month and picks one.

use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::input::{Handled, Key};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_text::{TextInput, label};

use crate::containers::{column, row};
use crate::date::{CalendarLocale, Date};
use crate::marks::{Shape, mark};
use crate::virtual_list_keyed::ViewMemo;

/// How many weeks a calendar shows, so its height is the same for every month.
const WEEKS: i64 = 6;

/// Returns whether a date can be picked.
type Allowed = Rc<dyn Fn(Date) -> bool>;

/// Returns the day that is today.
type Today = Rc<dyn Fn() -> Option<Date>>;

/// What [`CalendarExt`] sets. Clones share it.
#[derive(Clone)]
pub(crate) struct Config {
    locale: RwSignal<Option<Rc<dyn Fn() -> CalendarLocale>>>,
    today: RwSignal<Option<Today>>,
    allowed: RwSignal<Option<Allowed>>,
    /// Whether the days take the first focus.
    wants_focus: RwSignal<bool>,
}

impl Config {
    pub(crate) fn new() -> Config {
        Config {
            locale: crate::signal(None),
            today: crate::signal(None),
            allowed: crate::signal(None),
            wants_focus: crate::signal(false),
        }
    }

    /// Returns the words to show, as a memo.
    pub(crate) fn locale(&self) -> Rc<ViewMemo<Rc<CalendarLocale>>> {
        let locale = self.locale.clone();
        ViewMemo::new(move || Rc::new(locale.get().map_or_else(Default::default, |read| read())))
    }

    fn today(&self) -> Option<Date> {
        self.today.get().and_then(|today| today())
    }

    pub(crate) fn allows(&self, date: Date) -> bool {
        self.allowed.get().is_none_or(|allowed| allowed(date))
    }

    /// Lets [`CalendarExt`] reach this from `element`.
    pub(crate) fn on<W: Widget>(&self, element: Element<W>) -> Element<W> {
        struct Reach;
        let config = self.clone();
        element.bind(
            Reach,
            move || {
                if let Some(owner) = Owner::widget_binding() {
                    owner.with(|| provide_context(config.clone()));
                }
            },
            |_, ()| Dirty::Clean,
        )
    }
}

/// Runs `set` with the configuration of `element` when it mounts.
fn configure<W: Widget, K: 'static>(
    element: Element<W>,
    key: K,
    set: impl Fn(Config) + 'static,
) -> Element<W> {
    element.bind(
        key,
        move || {
            let owner = Owner::widget_binding();
            if let Some(config) = owner.and_then(|owner| owner.local_context()) {
                set(config);
            }
        },
        |_, ()| Dirty::Clean,
    )
}

/// The widget of a [`calendar`].
pub struct Calendar(());

impl Widget for Calendar {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Configures a [`calendar`], a [`date_field`](crate::date_field) and, for its
/// words, a [`time_field`](crate::time_field).
pub trait CalendarExt: Sized {
    /// Sets the words, the orders and the first day of the week. `locale` runs
    /// again when a signal it reads changes, so it can follow the language of
    /// the app.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_widgets::{CalendarExt, CalendarLocale, Weekday, calendar};
    ///
    /// let days = calendar(RwSignal::new(None)).locale(|| {
    ///     let mut locale = CalendarLocale::default();
    ///     locale.first_weekday = Weekday::Sunday;
    ///     locale
    /// });
    /// ```
    fn locale(self, locale: impl Fn() -> CalendarLocale + 'static) -> Self;

    /// Marks the day that `today` returns, which runs again when a signal it
    /// reads changes. Without it no day is marked, because the clock of the
    /// system does not tell the time zone. [`Date::from_unix_days`] shows how to
    /// work it out.
    fn today(self, today: impl Fn() -> Option<Date> + 'static) -> Self;

    /// Lets only the days be picked for which `allowed` returns `true`.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_widgets::{CalendarExt, Date, date_field};
    ///
    /// let first = Date::new(2026, 5, 1).expect("a date");
    /// let start = date_field(RwSignal::new(None)).allowed(move |date| date >= first);
    /// ```
    fn allowed(self, allowed: impl Fn(Date) -> bool + 'static) -> Self;

    /// Gives the days the keyboard focus when the calendar first shows, for a
    /// dialog around one calendar. An
    /// [`autofocus_first`](Element::autofocus_first) around it finds the button
    /// for the month before otherwise. A field ignores this, because its
    /// calendar opens that way anyway.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_widgets::{CalendarExt, calendar};
    ///
    /// let days = calendar(RwSignal::new(None)).autofocus_days();
    /// ```
    fn autofocus_days(self) -> Self;
}

macro_rules! calendar_ext {
    ($($widget:ty),*) => {$(
        impl CalendarExt for Element<$widget> {
            fn locale(self, locale: impl Fn() -> CalendarLocale + 'static) -> Self {
                struct Locale;
                let locale: Rc<dyn Fn() -> CalendarLocale> =
                    Rc::new(smudge_core::hot::wrap(locale));
                configure(self, Locale, move |config| {
                    config.locale.set(Some(Rc::clone(&locale)));
                })
            }

            fn today(self, today: impl Fn() -> Option<Date> + 'static) -> Self {
                struct Marks;
                let today: Today = Rc::new(today);
                configure(self, Marks, move |config| {
                    config.today.set(Some(Rc::clone(&today)));
                })
            }

            fn allowed(self, allowed: impl Fn(Date) -> bool + 'static) -> Self {
                struct Allows;
                let allowed: Allowed = Rc::new(allowed);
                configure(self, Allows, move |config| {
                    config.allowed.set(Some(Rc::clone(&allowed)));
                })
            }

            fn autofocus_days(self) -> Self {
                struct Focuses;
                configure(self, Focuses, |config| config.wants_focus.set(true))
            }
        }
    )*};
}

calendar_ext!(Calendar, TextInput);

/// Creates a calendar that shows the month of the day that `date` holds and
/// writes the day the person picks to it.
///
/// The arrow keys walk the days, Home and End go to the ends of the week, and
/// Page Up and Page Down by a month, or by a year with Shift. Enter, Space or a
/// press picks a day. Enter on the day that is picked already goes on to the
/// handlers around the calendar, such as the default button of a dialog. The
/// buttons beside the name of the month go to the months
/// around it. A press on the name shows the months of the year to choose from,
/// and the buttons then go by a year.
///
/// It shows English names and weeks from Monday until
/// [`CalendarExt::locale`] sets others, and marks the day that
/// [`CalendarExt::today`] returns. Without a date it opens at the month of
/// today.
///
/// The `calendar` contains a `calendar-header` with a `calendar-title` between
/// two of `calendar-step`, `.previous` and `.next`, and a `calendar-grid`. The
/// grid has a `calendar-week` with a `calendar-weekday` over each column, and
/// one for each week with a `calendar-day` for each day: `.outside` in the
/// months around, `.today`, `:selected` on the picked one, `.active` on the one
/// that the keys act on, and `:disabled` where it cannot be picked. Its number
/// lies in a `calendar-text`, which underlines today. The months of a year are
/// of `calendar-month` in `calendar-months`, with the same classes.
///
/// Screen readers hear a table, and each day in full as the keys move over it.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::{CalendarExt, Date, calendar};
///
/// let date = RwSignal::new(Date::new(2026, 3, 9));
/// let days = calendar(date).today(|| Date::new(2026, 3, 12));
/// ```
#[track_caller]
pub fn calendar(date: RwSignal<Option<Date>>) -> Element<Calendar> {
    build(date, Config::new(), false, || {})
}

/// The state of a calendar. Clones share it.
#[derive(Clone)]
struct State {
    date: RwSignal<Option<Date>>,
    config: Config,
    locale: Rc<ViewMemo<Rc<CalendarLocale>>>,
    /// The day that the keys moved to.
    moved: RwSignal<Option<Date>>,
    /// Whether the months of the year show in the place of the days.
    months: RwSignal<bool>,
    focused: RwSignal<bool>,
}

impl State {
    /// Returns the day that the keys act on, whose month shows.
    fn cursor(&self) -> Date {
        let known = self.moved.get().or_else(|| self.date.get());
        known.or_else(|| self.config.today()).unwrap_or_else(|| {
            let now = web_time::SystemTime::now();
            let since = now.duration_since(web_time::UNIX_EPOCH).unwrap_or_default();
            let days = (since.as_secs() / 86_400) as i64;
            Date::from_unix_days(days).unwrap_or(Date::LAST)
        })
    }

    /// Moves the keys to `to`, unless that is past the last year.
    fn go(&self, to: Option<Date>) {
        if to.is_some() {
            self.moved.set(to);
        }
    }

    /// Goes on by a month or by a year, as the calendar shows, and returns what
    /// it shows then.
    fn step(&self, by: i32) -> String {
        let months = if self.months.get() { 12 * by } else { by };
        self.go(self.cursor().add_months(months));
        self.title()
    }

    fn title(&self) -> String {
        let cursor = self.cursor();
        if self.months.get() {
            return self.locale.with(|locale| locale.number(cursor.year()));
        }
        self.locale
            .with(|locale| locale.write(&locale.title, cursor))
    }

    /// Returns the day in the place `at` of the grid.
    fn day(&self, at: i64) -> Option<Date> {
        let cursor = self.cursor();
        let first = cursor.unix_days() - i64::from(cursor.day()) + 1;
        let start = Date::from_unix_days(first)?;
        let into = self
            .locale
            .with(|locale| start.days_into_week(locale.first_weekday));
        Date::from_unix_days(first - into + at)
    }
}

/// Builds a calendar for `date` that runs `picked` when the person picks a day.
/// It takes the focus as it opens with `autofocus`.
pub(crate) fn build(
    date: RwSignal<Option<Date>>,
    config: Config,
    autofocus: bool,
    picked: impl Fn() + 'static,
) -> Element<Calendar> {
    struct Follow;
    let state = State {
        date: date.clone(),
        locale: config.locale(),
        config: config.clone(),
        moved: crate::signal(None),
        months: crate::signal(false),
        focused: crate::signal(false),
    };
    let picked: Rc<dyn Fn()> = Rc::new(picked);
    let moved = state.moved.clone();
    let announcer = Announcer::new();
    let step = |shape, by: i32| {
        let (press, named, speak) = (state.clone(), state.clone(), announcer.clone());
        row()
            .style_name("calendar-step")
            .class(if by < 0 { "previous" } else { "next" })
            .role(Role::Button)
            .accessible_label(move || {
                named.locale.with(|locale| {
                    let name = match (named.months.get(), by < 0) {
                        (false, true) => &locale.previous_month,
                        (false, false) => &locale.next_month,
                        (true, true) => &locale.previous_year,
                        (true, false) => &locale.next_year,
                    };
                    name.clone()
                })
            })
            .activate_on_keys()
            .on_press(move || speak.announce(press.step(by), Politeness::Polite))
            .child(mark(shape))
    };
    let title = {
        let (named, shown) = (state.clone(), state.clone());
        let (opens, open) = (state.months.clone(), state.months.clone());
        row()
            .style_name("calendar-title")
            .role(Role::Button)
            .accessible_label(move || named.title())
            .accessible_expanded(move || open.get())
            .activate_on_keys()
            .on_press(move || opens.update(|open| *open = !*open))
            .child(label(move || shown.title()))
    };
    let header = row()
        .style_name("calendar-header")
        .child(step(Shape::Back, -1))
        .child(title)
        .child(step(Shape::Forward, 1));
    let wants_focus = config.wants_focus.clone();
    let mut grid =
        grid(&state, picked, !autofocus).focus_on_request(move || wants_focus.get(), || true);
    if autofocus {
        grid = grid.autofocus();
    }
    let calendar = Element::new(Calendar(()))
        .style_name("calendar")
        .default_stylesheet(crate::default_stylesheet())
        .default_stylesheet(stylesheet())
        .role(Role::Group)
        .announcer(&announcer)
        .bind(
            Follow,
            move || {
                date.with(|_| ());
                if moved.read(Option::is_some) {
                    moved.set(None);
                }
            },
            |_, ()| Dirty::Clean,
        )
        .child(header)
        .child(grid);
    config.on(calendar)
}

/// Builds the days of a month and the months of a year, of which one shows.
/// With `passes_enter`, Enter on the picked day goes on to the handlers around.
fn grid(state: &State, picked: Rc<dyn Fn()>, passes_enter: bool) -> Element<Panel> {
    let pick: Rc<dyn Fn(Date)> = {
        let state = state.clone();
        Rc::new(move |date| {
            if state.config.allows(date) {
                state.date.set(Some(date));
                state.go(Some(date));
                picked();
            }
        })
    };
    let open: Rc<dyn Fn(Date)> = {
        let state = state.clone();
        Rc::new(move |date| {
            state.go(Some(date));
            state.months.set(false);
        })
    };
    let (days_hidden, months_shown) = (state.months.clone(), state.months.clone());
    let weekdays = (0..7).map(|at: usize| {
        let (short, full) = (Rc::clone(&state.locale), Rc::clone(&state.locale));
        let place = move |locale: &CalendarLocale| (locale.first_weekday as usize + at) % 7;
        row()
            .style_name("calendar-weekday")
            .role(Role::ColumnHeader)
            .accessible_column_index(at)
            .accessible_label(move || full.with(|locale| locale.weekdays[place(locale)].clone()))
            .child(label(move || {
                short.with(|locale| locale.short_weekdays[place(locale)].clone())
            }))
    });
    let weeks = (0..WEEKS).map(|week| {
        let days = (0..7).map(|at| day(state, week * 7 + at, &pick));
        line().children(days)
    });
    let days = column()
        .hidden(move || days_hidden.get())
        .child(line().children(weekdays))
        .children(weeks);
    let months = column()
        .style_name("calendar-months")
        .hidden(move || !months_shown.get())
        .children((0..4).map(|quarter| {
            line().children((0..3).map(|at| month(state, quarter * 3 + at, &open)))
        }));
    let (keys, focused) = (state.clone(), state.focused.clone());
    column()
        .style_name("calendar-grid")
        .role(Role::Table)
        .accessible_column_count(7_usize)
        .focus_on_descendant_press()
        .on_focus(move |inside| focused.set(inside))
        .on_key_with_direction(move |event, direction| {
            let held = event.modifiers;
            if !event.pressed || held.control || held.meta || held.alt {
                return Handled::No;
            }
            let cursor = keys.cursor();
            let months = keys.months.get();
            let into = |first| cursor.days_into_week(first);
            let to = match crate::reading_key(&event.key, direction) {
                Key::Enter | Key::Space if event.repeat => return Handled::Yes,
                Key::Enter | Key::Space if months => {
                    keys.months.set(false);
                    return Handled::Yes;
                }
                Key::Enter if passes_enter && keys.date.get() == Some(cursor) => {
                    return Handled::No;
                }
                Key::Enter | Key::Space => {
                    pick(cursor);
                    return Handled::Yes;
                }
                Key::Escape if months => {
                    keys.months.set(false);
                    return Handled::Yes;
                }
                Key::PageUp => cursor.add_months(if months || held.shift { -12 } else { -1 }),
                Key::PageDown => cursor.add_months(if months || held.shift { 12 } else { 1 }),
                Key::ArrowLeft if months => cursor.add_months(-1),
                Key::ArrowRight if months => cursor.add_months(1),
                Key::ArrowUp if months => cursor.add_months(-3),
                Key::ArrowDown if months => cursor.add_months(3),
                Key::Home if months => cursor.add_months(1 - cursor.month() as i32),
                Key::End if months => cursor.add_months(12 - cursor.month() as i32),
                Key::ArrowLeft => cursor.add_days(-1),
                Key::ArrowRight => cursor.add_days(1),
                Key::ArrowUp => cursor.add_days(-7),
                Key::ArrowDown => cursor.add_days(7),
                Key::Home => {
                    cursor.add_days(-keys.locale.with(|locale| into(locale.first_weekday)))
                }
                Key::End => {
                    cursor.add_days(6 - keys.locale.with(|locale| into(locale.first_weekday)))
                }
                _ => return Handled::No,
            };
            keys.go(to);
            Handled::Yes
        })
        .child(days)
        .child(months)
}

fn line() -> Element<Panel> {
    row().style_name("calendar-week").role(Role::Row)
}

/// Builds the cell of the day in the place `at`.
fn day(state: &State, at: i64, pick: &Rc<dyn Fn(Date)>) -> Element<Panel> {
    let date = {
        let state = state.clone();
        move || state.day(at)
    };
    let (outside, allowed, named) = (state.clone(), state.clone(), state.clone());
    let (shown, blocked) = (date.clone(), date.clone());
    let (around, full) = (date.clone(), date.clone());
    let numbers = Rc::clone(&state.locale);
    cell(state, false, date, pick, |date, other| date == other)
        .style_name("calendar-day")
        .accessible_column_index((at % 7) as usize)
        .class_if("outside", move || {
            around().is_some_and(|date| date.month() != outside.cursor().month())
        })
        .disabled(move || !blocked().is_some_and(|date| allowed.config.allows(date)))
        .accessible_label(move || {
            let date = full();
            named.locale.with(|locale| {
                date.map_or_else(String::new, |date| locale.write(&locale.full_date, date))
            })
        })
        .child(text(move || {
            shown().map_or_else(String::new, |date| {
                numbers.with(|locale| locale.number(date.day()))
            })
        }))
}

/// Builds the cell of the month `at` of the year that shows.
fn month(state: &State, at: i32, open: &Rc<dyn Fn(Date)>) -> Element<Panel> {
    let date = {
        let state = state.clone();
        move || {
            let cursor = state.cursor();
            cursor.add_months(at + 1 - cursor.month() as i32)
        }
    };
    let (short, full) = (Rc::clone(&state.locale), Rc::clone(&state.locale));
    cell(state, true, date, open, |date, other| {
        (date.year(), date.month()) == (other.year(), other.month())
    })
    .style_name("calendar-month")
    .accessible_column_index((at % 3) as usize)
    .accessible_label(move || full.with(|locale| locale.months[at as usize].clone()))
    .child(text(move || {
        short.with(|locale| locale.short_months[at as usize].clone())
    }))
}

/// Builds the text of a cell in the box that carries the mark of today.
fn text(text: impl Fn() -> String + 'static) -> Element<Panel> {
    panel().style_name("calendar-text").child(label(text))
}

/// Builds the cell of `date`, which `pick` picks. It lies in the months when
/// `is_month` holds and in the days otherwise. `same` tells whether the cell
/// of the first date is the one of the second.
fn cell(
    state: &State,
    is_month: bool,
    date: impl Fn() -> Option<Date> + Clone + 'static,
    pick: &Rc<dyn Fn(Date)>,
    same: fn(Date, Date) -> bool,
) -> Element<Panel> {
    let is = |other: fn(&State) -> Option<Date>| {
        let (state, date) = (state.clone(), date.clone());
        move || {
            date()
                .zip(other(&state))
                .is_some_and(|(date, other)| same(date, other))
        }
    };
    let today = is(|state| state.config.today());
    let (says_today, locale) = (today.clone(), Rc::clone(&state.locale));
    let reached = is(|state| Some(state.cursor()));
    let (focused, months) = (state.focused.clone(), state.months.clone());
    let pick = Rc::clone(pick);
    row()
        .role(Role::Cell)
        .class_if("today", today)
        .class_if("active", reached.clone())
        .accessible_active(move || focused.get() && months.get() == is_month && reached())
        .accessible_selected(is(|state| state.date.get()))
        .accessible_description(move || {
            if says_today() {
                locale.with(|locale| locale.today.clone())
            } else {
                String::new()
            }
        })
        .on_press(move || {
            if let Some(date) = date() {
                pick(date);
            }
        })
}

/// Returns the default look of a calendar, which only apps with one load.
pub(crate) fn stylesheet() -> Stylesheet {
    thread_local! {
        static CALENDAR: Stylesheet = Stylesheet::parse_default(
            "smudge-widgets/calendar.css",
            include_str!("calendar.css"),
        );
    }
    CALENDAR.with(Clone::clone)
}

/// Builds the calendar that a field opens.
pub(crate) fn popup(
    date: RwSignal<Option<Date>>,
    config: Config,
    picked: impl Fn() + 'static,
) -> Element<Panel> {
    panel()
        .style_name("calendar-popup")
        .default_stylesheet(stylesheet())
        .sheet_when_narrow()
        .role(Role::Dialog)
        .trap_focus()
        .child(build(date, config, true, picked))
}
