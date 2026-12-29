//! Numbers, amounts, dates and times in the way of a language.

use std::fmt;

use smudge_core::window::Locale;
use smudge_widgets::{CalendarLocale, Date, HourCycle, NumberLocale, Time, Weekday};

use crate::language::{Field, Language, first_day, region};
use crate::languages::{CURRENCIES, CURRENCY_DIGITS};
use crate::number::{Digits, Number};

/// How much of a date to write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DateStyle {
    /// All of it, as `Monday, March 9, 2026`.
    Full,
    /// Without the day of the week, as `March 9, 2026`.
    Long,
    /// With a short name of the month, as `Mar 9, 2026`.
    #[default]
    Medium,
    /// In numbers, as `3/9/26`.
    Short,
}

/// A unit of time to count in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Seconds.
    Second,
    /// Minutes.
    Minute,
    /// Hours.
    Hour,
    /// Days.
    Day,
    /// Weeks.
    Week,
    /// Months.
    Month,
    /// Years.
    Year,
}

/// What a number counts, which decides how its digits are grouped.
#[derive(Clone, Copy)]
enum Kind {
    Plain,
    Money,
    Share,
}

/// The formats of a language, with the clock and the first day of the week of
/// the person.
///
/// The `formats` function of [`messages!`](crate::messages) returns the ones to
/// show. A [`Language`] makes the usual ones of it:
///
/// ```
/// use smudge_locale::{DateStyle, Formats, Unit, languages};
/// use smudge_widgets::{Date, Time};
///
/// let date = Date::new(2026, 3, 9).expect("a date");
/// let time = Time::new(15, 5).expect("a time");
///
/// let american = Formats::from(&languages::EN);
/// assert_eq!(american.number(1234567.891), "1,234,567.891");
/// assert_eq!(american.percent(0.25), "25%");
/// assert_eq!(american.currency(-9.5, "EUR"), "-€9.50");
/// assert_eq!(american.date(date, DateStyle::Medium), "Mar 9, 2026");
///
/// let french = Formats::from(&languages::FR);
/// assert_eq!(french.date(date, DateStyle::Full), "lundi 9 mars 2026");
/// assert_eq!(french.time(time), "15:05");
/// assert_eq!(french.relative(-3, Unit::Day), "il y a 3 jours");
/// ```
#[derive(Clone, Copy)]
pub struct Formats {
    language: &'static Language,
    first_weekday: Weekday,
    hours: HourCycle,
}

impl From<&'static Language> for Formats {
    fn from(language: &'static Language) -> Formats {
        Formats::new(language, &Locale::default())
    }
}

impl fmt::Debug for Formats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Formats")
            .field("language", self.language)
            .field("first_weekday", &self.first_weekday)
            .field("hours", &self.hours)
            .finish()
    }
}

impl Formats {
    /// Returns the formats of `language` for a person who chose `locale` in the
    /// system. The clock of the system counts, and the region decides the first
    /// day of the week, also for a language that is not the one of the system.
    pub fn new(language: &'static Language, locale: &Locale) -> Formats {
        let person = locale.formats.as_ref().or(locale.languages.first());
        let region = person.and_then(|tag| region(tag));
        let usual = language.get(Field::Hours) == "H";
        Formats {
            language,
            first_weekday: first_day(region.unwrap_or(language.get(Field::Region))),
            hours: if locale.hours_24.unwrap_or(usual) {
                HourCycle::Hours24
            } else {
                HourCycle::Hours12
            },
        }
    }

    /// Returns the language of the formats.
    pub fn language(&self) -> &'static Language {
        self.language
    }

    /// Returns the day that weeks start with.
    pub fn first_weekday(&self) -> Weekday {
        self.first_weekday
    }

    /// Returns how hours count.
    pub fn hour_cycle(&self) -> HourCycle {
        self.hours
    }

    /// Writes a number, such as `1,234.5`.
    pub fn number(&self, number: impl Into<Number>) -> String {
        self.decimal(&number.into())
    }

    pub(crate) fn decimal(&self, number: &Number) -> String {
        self.fill("0", number, (0, 3), Kind::Plain, "")
    }

    /// Writes a share of one in percent, so 0.25 is `25%`.
    pub fn percent(&self, share: impl Into<Number>) -> String {
        let number = share.into().hundredfold();
        self.fill(
            self.language.get(Field::Percent),
            &number,
            (0, 0),
            Kind::Share,
            "",
        )
    }

    /// Writes an amount of money in the currency with the ISO 4217 code
    /// `code`, such as `EUR`.
    ///
    /// The amount has as many digits after the point as the currency. A code
    /// that nobody uses stands in the text as it is.
    pub fn currency(&self, amount: impl Into<Number>, code: &str) -> String {
        let places = CURRENCY_DIGITS.iter().find(|(_, codes)| {
            let mut codes = codes.split(' ');
            codes.any(|known| known.eq_ignore_ascii_case(code))
        });
        let places = places.map_or(2, |(places, _)| *places);
        let symbols = self.language.get(Field::Currencies).split('|');
        let symbol = symbols.chain(CURRENCIES.split('|')).find_map(|entry| {
            let (known, symbol) = entry.split_at_checked(3)?;
            known.eq_ignore_ascii_case(code).then_some(symbol)
        });
        let pattern = self.language.get(Field::Currency);
        let symbol = symbol.unwrap_or(code);
        self.fill(
            pattern,
            &amount.into(),
            (places, places),
            Kind::Money,
            symbol,
        )
    }

    /// Writes `number` into a pattern with `0` in its place, `¤` for `symbol`
    /// and, after a semicolon, another pattern for what is below zero.
    fn fill(
        &self,
        pattern: &str,
        number: &Number,
        (least, most): (usize, usize),
        kind: Kind,
        symbol: &str,
    ) -> String {
        let (negative, digits) = match (&number.rounded(least, most), &number.digits) {
            (Some((negative, digits)), _) => (*negative, self.grouped(digits, kind)),
            (None, Digits::Infinite) => (number.negative, "∞".into()),
            (None, _) => (false, self.language.get(Field::Nan).into()),
        };
        let (above, below) = pattern.split_once(';').unwrap_or((pattern, ""));
        let minus = self.language.get(Field::Minus);
        let mut text = String::new();
        let pattern = match (negative, below) {
            (true, "") => {
                text.push_str(minus);
                above
            }
            (true, below) => below,
            (false, _) => above,
        };
        let word = |character: Option<char>| {
            character.is_some_and(|character| character.is_alphanumeric() || character == '.')
        };
        let mut before = None;
        for character in pattern.chars() {
            match character {
                '0' => {
                    if before == Some('¤') && word(symbol.chars().next_back()) {
                        text.push('\u{a0}');
                    }
                    text.push_str(&digits);
                }
                '¤' => {
                    if before == Some('0') && word(symbol.chars().next()) {
                        text.push('\u{a0}');
                    }
                    text.push_str(symbol);
                }
                '-' => text.push_str(minus),
                other => text.push(other),
            }
            before = Some(character);
        }
        text
    }

    /// Writes digits with the separators and in the script of the language.
    fn grouped(&self, digits: &str, kind: Kind) -> String {
        let of = |field| self.language.get(field);
        let (decimal, group) = match kind {
            Kind::Money => of(Field::Money).split_once('|').unwrap_or_default(),
            Kind::Plain | Kind::Share => (of(Field::Decimal), of(Field::Group)),
        };
        let size = |at: usize| usize::from(of(Field::Groups).as_bytes()[at] - b'0');
        let (rest, least) = (size(kind as usize), size(3));
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let mut text = String::new();
        for (at, digit) in whole.chars().enumerate() {
            let left = whole.len() - at;
            let ends = left >= 3 && (left - 3).is_multiple_of(rest);
            if at > 0 && ends && whole.len() >= 3 + least {
                text.push_str(group);
            }
            text.push(self.digit(digit));
        }
        if !fraction.is_empty() {
            text.push_str(decimal);
            text.extend(fraction.chars().map(|digit| self.digit(digit)));
        }
        text
    }

    /// Returns a digit in the script of the language.
    fn digit(&self, digit: char) -> char {
        let native = digit
            .to_digit(10)
            .and_then(|value| char::from_u32(self.zero() as u32 + value));
        native.unwrap_or(digit)
    }

    fn zero(&self) -> char {
        self.language.get(Field::Zero).chars().next().unwrap_or('0')
    }

    /// Writes a date.
    pub fn date(&self, date: Date, style: DateStyle) -> String {
        let pattern = self.language.get(match style {
            DateStyle::Full => Field::FullDate,
            DateStyle::Long => Field::LongDate,
            DateStyle::Medium => Field::MediumDate,
            DateStyle::Short => Field::ShortDate,
        });
        self.moment(pattern, Some(date), None)
    }

    /// Writes the month and the year of a date, as `March 2026`.
    pub fn month(&self, date: Date) -> String {
        self.moment(self.language.get(Field::Month), Some(date), None)
    }

    /// Writes a time of day, with the clock that the person chose.
    pub fn time(&self, time: Time) -> String {
        self.moment(self.time_pattern(), None, Some(time))
    }

    fn time_pattern(&self) -> &'static str {
        self.language.get(match self.hours {
            HourCycle::Hours24 => Field::Time24,
            HourCycle::Hours12 => Field::Time12,
        })
    }

    /// Writes a date and a time of that day, as `Mar 9, 2026, 3:05 PM`.
    pub fn date_time(&self, date: Date, time: Time, style: DateStyle) -> String {
        let pattern = self.language.part(Field::Joined, style as usize);
        let (date, time) = (self.date(date, style), self.time(time));
        let mut text = String::new();
        let mut quoted = false;
        let mut rest = pattern;
        while let Some(character) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("{0}") {
                text.push_str(&time);
                rest = after;
            } else if let Some(after) = rest.strip_prefix("{1}") {
                text.push_str(&date);
                rest = after;
            } else {
                if character == '\'' {
                    quoted = !quoted;
                } else {
                    text.push(character);
                }
                rest = &rest[character.len_utf8()..];
            }
        }
        text
    }

    /// Writes a date and a time as a pattern of letters says.
    fn moment(&self, pattern: &str, date: Option<Date>, time: Option<Time>) -> String {
        let mut text = String::new();
        for (letter, count) in letters(pattern) {
            let mut number = |value: u32, places: usize| {
                let digits = format!("{value:0places$}");
                text.extend(digits.chars().map(|digit| self.digit(digit)));
            };
            let part = |field, at| self.language.part(field, at);
            let Letter::Field(letter) = letter else {
                if let Letter::Text(character) = letter {
                    text.push(character);
                }
                continue;
            };
            match (letter, date, time) {
                ('y', Some(date), _) if count == 2 => number(date.year() as u32 % 100, 2),
                ('y', Some(date), _) => number(date.year() as u32, count),
                ('M' | 'L', Some(date), _) if count < 3 => number(date.month(), count),
                ('M' | 'L', Some(date), _) => {
                    let field = month_names(self.language, letter == 'L', count == 3);
                    text.push_str(part(field, date.month() as usize - 1));
                }
                ('d', Some(date), _) => number(date.day(), count),
                ('E' | 'c', Some(date), _) => {
                    let field = match (count, letter) {
                        (4, 'c') => self.language.either(Field::DaysAlone, Field::Days),
                        (4, _) => Field::Days,
                        _ => Field::ShortDays,
                    };
                    text.push_str(part(field, date.weekday() as usize));
                }
                ('H', _, Some(time)) => number(time.hour(), count),
                ('h', _, Some(time)) => number((time.hour() + 11) % 12 + 1, count),
                ('K', _, Some(time)) => number(time.hour() % 12, count),
                ('m', _, Some(time)) => number(time.minute(), count),
                ('a', _, Some(time)) => {
                    text.push_str(part(Field::Halves, usize::from(time.hour() >= 12)));
                }
                _ => {}
            }
        }
        text
    }

    /// Writes how far away something is, as `3 days ago` for minus three days
    /// and `in 2 hours` for two hours.
    ///
    /// The days around today have words, as `yesterday`, and no seconds are
    /// `now`.
    pub fn relative(&self, amount: i64, unit: Unit) -> String {
        match (unit, amount) {
            (Unit::Day, -1..=1) => {
                let at = (amount + 1) as usize;
                self.language.part(Field::NearDays, at).into()
            }
            (Unit::Second, 0) => self.language.get(Field::Now).into(),
            _ => self.counted(amount, unit),
        }
    }

    /// Writes how far away a moment is that lies `seconds` from now, in the
    /// largest unit that fits, as `5 minutes ago` for minus 340.
    pub fn relative_seconds(&self, seconds: i64) -> String {
        const UNITS: [(i64, Unit); 6] = [
            (365 * 86_400, Unit::Year),
            (30 * 86_400, Unit::Month),
            (7 * 86_400, Unit::Week),
            (86_400, Unit::Day),
            (3600, Unit::Hour),
            (60, Unit::Minute),
        ];
        let unit = UNITS.iter().find(|(size, _)| seconds / size != 0);
        match unit {
            Some((size, unit)) => self.counted(seconds / size, *unit),
            None => self.relative(seconds, Unit::Second),
        }
    }

    fn counted(&self, amount: i64, unit: Unit) -> String {
        let future = usize::from(amount >= 0);
        let line = Field::Relative as usize + 2 * unit as usize + future;
        let forms = self.language.line(line);
        let number = Number::from(amount.unsigned_abs());
        let form = self.language.plural(&amount.unsigned_abs().to_string());
        let names = self.language.plurals().map(|(name, _)| name);
        let at = names.chain(["other"]).position(|name| name == form);
        let pattern = at.and_then(|at| forms.split('|').nth(at));
        let pattern = pattern.unwrap_or(forms);
        pattern.replace("{0}", &self.decimal(&number))
    }

    /// Returns how a [`number_field`](smudge_widgets::number_field) and the
    /// [charts](smudge_widgets::chart) write numbers, and how the field reads
    /// them.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_locale::{Formats, languages, messages};
    /// use smudge_widgets::{NumberExt, number_field};
    ///
    /// messages! {
    ///     mod texts {
    ///         languages: EN, DE;
    ///     }
    /// }
    ///
    /// let price = number_field("Price", RwSignal::new(9.5), 0.0..=1e6, 0.01)
    ///     .locale(|| texts::formats().numbers());
    ///
    /// let german = Formats::from(&languages::DE).numbers();
    /// assert_eq!(german.read("1.234,5"), Some(1234.5));
    /// ```
    pub fn numbers(&self) -> NumberLocale {
        let of = |field| self.language.get(field).to_owned();
        let digits = |at: usize| usize::from(of(Field::Groups).as_bytes()[at] - b'0');
        let mut numbers = NumberLocale::default();
        numbers.decimal = of(Field::Decimal);
        numbers.group = of(Field::Group);
        numbers.group_size = digits(Kind::Plain as usize);
        numbers.group_from = digits(3) + 3;
        numbers.minus = of(Field::Minus);
        numbers.percent = of(Field::Percent).replace('0', "{number}");
        numbers.zero = self.zero();
        numbers
    }

    /// Returns what a [`calendar`](smudge_widgets::calendar), a
    /// [`date_field`](smudge_widgets::date_field) and a
    /// [`time_field`](smudge_widgets::time_field) show.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_locale::messages;
    /// use smudge_widgets::{CalendarExt, calendar};
    ///
    /// messages! {
    ///     mod texts {
    ///         languages: EN, DE;
    ///     }
    /// }
    ///
    /// let days = calendar(RwSignal::new(None)).locale(|| texts::formats().calendar());
    /// ```
    pub fn calendar(&self) -> CalendarLocale {
        let of = |field| self.language.get(field);
        let part = |field, at| self.language.part(field, at).to_owned();
        fn names<const N: usize>(language: &Language, field: Field) -> [String; N] {
            std::array::from_fn(|at| language.part(field, at).to_owned())
        }
        let title = of(Field::Month);
        let alone = month_names(self.language, true, false);
        let full = of(Field::FullDate);
        let day_names = if full.contains("cccc") {
            self.language.either(Field::DaysAlone, Field::Days)
        } else {
            Field::Days
        };
        let title_names = if title.contains('L') {
            alone
        } else {
            Field::Months
        };
        let mut calendar = CalendarLocale::default();
        calendar.first_weekday = self.first_weekday;
        calendar.hour_cycle = self.hours;
        calendar.months = names(self.language, title_names);
        calendar.months_in_date =
            (title_names != Field::Months).then(|| names(self.language, Field::Months));
        calendar.short_months = names(self.language, month_names(self.language, true, true));
        calendar.weekdays = names(self.language, day_names);
        calendar.short_weekdays = names(self.language, Field::ColumnDays);
        calendar.title = braces(title, false);
        calendar.full_date = braces(full, false);
        calendar.short_date = braces(of(Field::ShortDate), true);
        calendar.time = Some(braces(self.time_pattern(), false));
        calendar.zero = self.zero();
        calendar.am = part(Field::Halves, 0);
        calendar.pm = part(Field::Halves, 1);
        calendar.today = part(Field::NearDays, 1);
        calendar.previous_month = part(Field::NearMonths, 0);
        calendar.next_month = part(Field::NearMonths, 1);
        calendar.previous_year = part(Field::NearYears, 0);
        calendar.next_year = part(Field::NearYears, 1);
        calendar
    }
}

/// Returns the names of the months of `language`, those that stand `alone` or
/// those beside a day.
fn month_names(language: &Language, alone: bool, short: bool) -> Field {
    match (alone, short) {
        (true, true) => language.either(Field::ShortMonthsAlone, Field::ShortMonths),
        (true, false) => language.either(Field::MonthsAlone, Field::Months),
        (false, true) => Field::ShortMonths,
        (false, false) => Field::Months,
    }
}

/// A part of a pattern for a date or a time.
#[derive(Clone, Copy, PartialEq)]
enum Letter {
    /// A character that stands for itself.
    Text(char),
    /// A letter that stands for a value.
    Field(char),
    /// The end of a quoted text or the start of one.
    Quote,
}

/// Splits a pattern such as `d. MMMM 'at' y` into its letters, each with how
/// often it stands there.
fn letters(pattern: &str) -> Vec<(Letter, usize)> {
    let mut found: Vec<(Letter, usize)> = Vec::new();
    let mut quoted = false;
    for character in pattern.chars() {
        let letter = match character {
            '\'' => {
                quoted = !quoted;
                Letter::Quote
            }
            _ if !quoted && character.is_ascii_alphabetic() => Letter::Field(character),
            _ => Letter::Text(character),
        };
        match found.last_mut() {
            Some((last, count)) if *last == letter && matches!(letter, Letter::Field(_)) => {
                *count += 1;
            }
            _ => found.push((letter, 1)),
        }
    }
    found
}

/// Returns a pattern of letters as one of a [`CalendarLocale`]. A `typed` one
/// has all digits of each number and no marks for the direction.
fn braces(pattern: &str, typed: bool) -> String {
    let mut text = String::new();
    for (letter, count) in letters(pattern) {
        match letter {
            Letter::Field(letter) => text.push_str(match (letter, count) {
                ('y', _) if typed => "{yyyy}",
                ('M' | 'L', _) if typed => "{mm}",
                ('d', _) if typed => "{dd}",
                ('y', _) => "{year}",
                ('M' | 'L', 1 | 2) => "{mm}",
                ('M' | 'L', _) => "{month}",
                ('d', 1) => "{day}",
                ('d', _) => "{dd}",
                ('E' | 'c', _) => "{weekday}",
                ('H' | 'h' | 'K', 1) => "{hour}",
                ('H' | 'h' | 'K', _) => "{hh}",
                ('m', _) => "{mm}",
                ('a', _) => "{half}",
                _ => "",
            }),
            Letter::Text('\u{200e}' | '\u{200f}' | '\u{61c}') if typed => {}
            Letter::Text(character) => text.push(character),
            Letter::Quote => {}
        }
    }
    text
}

#[cfg(test)]
#[path = "formats_tests.rs"]
mod tests;
