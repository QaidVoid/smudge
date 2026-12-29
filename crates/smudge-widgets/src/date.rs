//! Plain dates and times of day, and the words and orders that a language
//! writes them with.

use std::fmt;

/// The days from the first of March of the year 0 to the first of January of
/// 1970.
const DAYS_TO_1970: i32 = 719_468;

/// A day of the week.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weekday {
    /// Monday.
    #[default]
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

/// A day of the Gregorian calendar between the years 1 and 9999, without a
/// time zone.
///
/// Dates compare in the order of time, and show as `2026-03-09`.
///
/// ```
/// use smudge_widgets::{Date, Weekday};
///
/// let date = Date::new(2024, 2, 29).expect("2024 is a leap year");
/// assert_eq!(date.weekday(), Weekday::Thursday);
/// assert_eq!(date.to_string(), "2024-02-29");
/// assert_eq!(Date::new(2023, 2, 29), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// The last date there is.
    pub(crate) const LAST: Date = Date {
        year: 9999,
        month: 12,
        day: 31,
    };

    /// Returns the date, or `None` when there is no such day.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        let fits = (1..=9999).contains(&year) && (1..=12).contains(&month);
        let exists = fits && (1..=days_in_month(year, month)).contains(&day);
        exists.then_some(Date {
            year: year as u16,
            month: month as u8,
            day: day as u8,
        })
    }

    /// Returns the date `days` after the first of January of 1970, or `None`
    /// past the years 1 to 9999.
    ///
    /// This makes a date of the clock. The clock of the system counts in UTC,
    /// so add the offset of the person's time zone, which the app knows:
    ///
    /// ```
    /// use smudge_widgets::Date;
    ///
    /// let (now, offset) = (1_775_084_400_i64, 2 * 3600);
    /// let today = Date::from_unix_days((now + offset).div_euclid(86_400));
    /// assert_eq!(today, Date::new(2026, 4, 2));
    /// ```
    pub fn from_unix_days(days: i64) -> Option<Date> {
        let days = i32::try_from(days).ok()?.checked_add(DAYS_TO_1970)?;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        let year = era * 400 + year + i32::from(month <= 2);
        Date::new(year, month as u32, day as u32)
    }

    /// Returns the days since the first of January of 1970, which are negative
    /// before it.
    pub fn unix_days(self) -> i64 {
        let (month, day) = (i32::from(self.month), i32::from(self.day));
        let year = i32::from(self.year) - i32::from(month <= 2);
        let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
        let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
        i64::from(era * 146_097 + days - DAYS_TO_1970)
    }

    /// Returns the year.
    pub fn year(self) -> i32 {
        self.year.into()
    }

    /// Returns the month, from 1 to 12.
    pub fn month(self) -> u32 {
        self.month.into()
    }

    /// Returns the day of the month, from 1.
    pub fn day(self) -> u32 {
        self.day.into()
    }

    /// Returns the day of the week.
    pub fn weekday(self) -> Weekday {
        use Weekday::{Friday, Monday, Saturday, Sunday, Thursday, Tuesday, Wednesday};
        let days = [
            Thursday, Friday, Saturday, Sunday, Monday, Tuesday, Wednesday,
        ];
        days[self.unix_days().rem_euclid(7) as usize]
    }

    /// Returns the date `days` later, or earlier when they are negative, or
    /// `None` past the years 1 to 9999.
    pub fn add_days(self, days: i64) -> Option<Date> {
        Date::from_unix_days(self.unix_days().checked_add(days)?)
    }

    /// Returns the date `months` later, or earlier when they are negative, or
    /// `None` past the years 1 to 9999. A day that the month does not have
    /// becomes its last one.
    ///
    /// ```
    /// use smudge_widgets::Date;
    ///
    /// let end = Date::new(2026, 1, 31).expect("a date");
    /// assert_eq!(end.add_months(1), Date::new(2026, 2, 28));
    /// ```
    pub fn add_months(self, months: i32) -> Option<Date> {
        let months = (self.year() * 12 + self.month() as i32 - 1).checked_add(months)?;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
        Date::new(year, month, self.day().min(days_in_month(year, month)))
    }

    /// Returns how many days after the last `first` of a week it is.
    pub(crate) fn days_into_week(self, first: Weekday) -> i64 {
        (self.weekday() as i64 - first as i64).rem_euclid(7)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A time of day in hours and minutes, without a time zone.
///
/// Times compare in the order of the day, and show as `09:05`.
///
/// ```
/// use smudge_widgets::Time;
///
/// let lunch = Time::new(12, 30).expect("a time");
/// assert!(lunch > Time::new(9, 5).expect("a time"));
/// assert_eq!(Time::new(24, 0), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    hour: u8,
    minute: u8,
}

impl Time {
    /// Returns the time, or `None` when a day has no such minute.
    pub fn new(hour: u32, minute: u32) -> Option<Time> {
        (hour < 24 && minute < 60).then_some(Time {
            hour: hour as u8,
            minute: minute as u8,
        })
    }

    /// Returns the hour, from 0 to 23.
    pub fn hour(self) -> u32 {
        self.hour.into()
    }

    /// Returns the minute, from 0 to 59.
    pub fn minute(self) -> u32 {
        self.minute.into()
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// How a language counts the hours of a day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HourCycle {
    /// From 0 to 23.
    #[default]
    Hours24,
    /// From 1 to 12, twice a day.
    Hours12,
}

/// The words, the orders and the first day of the week that a calendar and the
/// fields for dates and times show.
///
/// The default is English with weeks from Monday, the 24 hour clock and dates
/// such as `2026-03-09`. Change what differs:
///
/// ```
/// use smudge_widgets::{CalendarLocale, HourCycle, Weekday};
///
/// let mut american = CalendarLocale::default();
/// american.first_weekday = Weekday::Sunday;
/// american.hour_cycle = HourCycle::Hours12;
/// american.short_date = "{mm}/{dd}/{yyyy}".into();
/// american.full_date = "{weekday}, {month} {day}, {year}".into();
/// ```
///
/// The patterns replace `{weekday}` and `{month}` with their names, `{day}` and
/// `{year}` with numbers, and `{yyyy}`, `{mm}` and `{dd}` with numbers of four
/// and two digits.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarLocale {
    /// The day that weeks start with.
    pub first_weekday: Weekday,
    /// How hours count.
    pub hour_cycle: HourCycle,
    /// The names of the months, from January.
    pub months: [String; 12],
    /// The names of the months beside a day, from January, in a language that
    /// changes them there, as in `9 марта` for `март`. `None` where they are
    /// the same.
    pub months_in_date: Option<[String; 12]>,
    /// The short names of the months, from January.
    pub short_months: [String; 12],
    /// The names of the days, from Monday.
    pub weekdays: [String; 7],
    /// The names of the days over the columns of a calendar, from Monday.
    pub short_weekdays: [String; 7],
    /// The pattern of the month over a calendar.
    pub title: String,
    /// The pattern of a day as a screen reader says it.
    pub full_date: String,
    /// The pattern of a date in a field, with `{yyyy}`, `{mm}` and `{dd}`. A
    /// typed date is read in the same order.
    pub short_date: String,
    /// The pattern of a time, with `{hour}` or, in two digits, `{hh}`, with
    /// `{mm}` for the minute and with `{half}` for the word of the half of the
    /// day. `None` writes `15:05`, or `3:05 PM` with [`HourCycle::Hours12`].
    pub time: Option<String>,
    /// The digit zero of the script that numbers are written in. The other nine
    /// digits follow it in Unicode. A person can type these and the ones from
    /// `0` to `9`.
    pub zero: char,
    /// The word after a time before noon, with [`HourCycle::Hours12`].
    pub am: String,
    /// The word after a time from noon, with [`HourCycle::Hours12`].
    pub pm: String,
    /// What a screen reader says after the day that is today.
    pub today: String,
    /// The name of the button that goes back by a month.
    pub previous_month: String,
    /// The name of the button that goes on by a month.
    pub next_month: String,
    /// The name of the button that goes back by a year.
    pub previous_year: String,
    /// The name of the button that goes on by a year.
    pub next_year: String,
}

impl Default for CalendarLocale {
    fn default() -> CalendarLocale {
        let months = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let weekdays = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];
        CalendarLocale {
            first_weekday: Weekday::Monday,
            hour_cycle: HourCycle::Hours24,
            months: months.map(Into::into),
            months_in_date: None,
            short_months: months.map(|name| name[..3].into()),
            weekdays: weekdays.map(Into::into),
            short_weekdays: weekdays.map(|name| name[..2].into()),
            title: "{month} {year}".into(),
            full_date: "{weekday} {day} {month} {year}".into(),
            short_date: "{yyyy}-{mm}-{dd}".into(),
            time: None,
            zero: '0',
            am: "AM".into(),
            pm: "PM".into(),
            today: "Today".into(),
            previous_month: "Previous month".into(),
            next_month: "Next month".into(),
            previous_year: "Previous year".into(),
            next_year: "Next year".into(),
        }
    }
}

impl CalendarLocale {
    /// Writes `date` as `pattern` says.
    pub(crate) fn write(&self, pattern: &str, date: Date) -> String {
        let in_date = self.months_in_date.as_ref();
        let months = in_date.filter(|_| pattern.contains("{day}"));
        let month = &months.unwrap_or(&self.months)[date.month() as usize - 1];
        let (year, day) = (date.year(), date.day());
        [
            ("{weekday}", self.weekdays[date.weekday() as usize].clone()),
            ("{month}", month.clone()),
            ("{day}", self.number(day)),
            ("{year}", self.number(year)),
            ("{yyyy}", self.digits(format!("{year:04}"))),
            ("{mm}", self.digits(format!("{:02}", date.month()))),
            ("{dd}", self.digits(format!("{day:02}"))),
        ]
        .iter()
        .fold(pattern.to_owned(), |text, (name, value)| {
            text.replace(name, value)
        })
    }

    /// Writes a number of a date.
    pub(crate) fn number(&self, number: impl fmt::Display) -> String {
        self.digits(number.to_string())
    }

    /// Writes the digits in `text` in the script of the language.
    fn digits(&self, text: String) -> String {
        if self.zero == '0' {
            return text;
        }
        let native = |digit: u32| char::from_u32(self.zero as u32 + digit);
        let written = text.chars().map(|character| {
            let digit = character.to_digit(10).and_then(native);
            digit.unwrap_or(character)
        });
        written.collect()
    }

    /// Returns `text` with the digits of the language as the ones from 0 to 9.
    fn plain(&self, text: &str) -> String {
        let zero = self.zero as u32;
        let plain = text.chars().map(|character| {
            let digit = (character as u32).checked_sub(zero);
            digit
                .and_then(|digit| char::from_digit(digit, 10))
                .unwrap_or(character)
        });
        plain.collect()
    }

    /// Reads a date that a person typed: three numbers in the order of the
    /// short date, or with a year of four digits first.
    pub(crate) fn read_date(&self, text: &str) -> Option<Date> {
        let text = self.plain(text);
        let numbers = numbers(&text);
        let &[first, second, third] = &*numbers else {
            return None;
        };
        let mut order = ["{yyyy}", "{mm}", "{dd}"].map(|name| self.short_date.find(name));
        if first.len() == 4 {
            order = [Some(0), Some(1), Some(2)];
        }
        let mut places = order;
        places.sort_unstable();
        let number = |part: usize| {
            let at = places.iter().position(|place| *place == order[part])?;
            [first, second, third][at].parse::<u32>().ok()
        };
        let year = number(0).filter(|year| *year > 99)?;
        Date::new(year.try_into().ok()?, number(1)?, number(2)?)
    }

    /// Writes `time` as the hours count.
    pub(crate) fn write_time(&self, time: Time) -> String {
        let (hour, usual) = match self.hour_cycle {
            HourCycle::Hours24 => (time.hour(), "{hh}:{mm}"),
            HourCycle::Hours12 => ((time.hour() + 11) % 12 + 1, "{hour}:{mm} {half}"),
        };
        let half = if time.hour() < 12 { &self.am } else { &self.pm };
        self.time
            .as_deref()
            .unwrap_or(usual)
            .replace("{hour}", &self.number(hour))
            .replace("{hh}", &self.digits(format!("{hour:02}")))
            .replace("{mm}", &self.digits(format!("{:02}", time.minute())))
            .replace("{half}", half)
    }

    /// Reads a time that a person typed, such as `9`, `9:30`, `0930` or
    /// `9.30 pm`.
    pub(crate) fn read_time(&self, text: &str) -> Option<Time> {
        let text = self.plain(text).to_lowercase();
        let has = |word: &str| !word.is_empty() && text.contains(&word.to_lowercase());
        let (afternoon, morning) = (
            has(&self.pm) || text.ends_with('p') || has("pm"),
            has(&self.am) || text.ends_with('a') || has("am"),
        );
        let (hour, minute) = match *numbers(&text) {
            [hour] if hour.len() < 3 => (hour, "0"),
            [both] if both.len() < 5 => both.split_at(both.len() - 2),
            [hour, minute] => (hour, minute),
            _ => return None,
        };
        let (hour, minute) = (hour.parse::<u32>().ok()?, minute.parse().ok()?);
        let hour = match (afternoon, morning) {
            (false, false) => hour,
            (afternoon, _) => {
                let hour = (1..=12).contains(&hour).then_some(hour % 12)?;
                if afternoon { hour + 12 } else { hour }
            }
        };
        Time::new(hour, minute)
    }
}

/// Returns the runs of digits in `text`.
fn numbers(text: &str) -> Vec<&str> {
    let runs = text.split(|character: char| !character.is_ascii_digit());
    runs.filter(|run| !run.is_empty()).collect()
}

#[cfg(test)]
#[path = "date_tests.rs"]
mod tests;
