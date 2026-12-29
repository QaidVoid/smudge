//! What a language says about its formats, and the rules for its plurals.

use std::fmt;

use smudge_widgets::Weekday;

use crate::languages::FIRST_DAYS;

/// A language with its names, patterns and plural rules, such as
/// [`DE`](crate::languages::DE).
///
/// An app names the ones it is translated into in
/// [`messages!`](crate::messages).
pub struct Language(pub(crate) &'static str);

impl fmt::Debug for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Language({})", self.tag())
    }
}

/// The lines of the data of a language, in their order.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Field {
    Script = 1,
    Region,
    Zero,
    Decimal,
    Group,
    /// The two before for amounts of money.
    Money,
    Minus,
    Nan,
    /// The digits in a group after the first, in numbers, in money and in
    /// percentages, and how many digits must lie before the first separator.
    Groups,
    Percent,
    Currency,
    Currencies,
    Plurals,
    Months,
    MonthsAlone,
    ShortMonths,
    ShortMonthsAlone,
    Days,
    DaysAlone,
    ShortDays,
    ColumnDays,
    Halves,
    FullDate,
    LongDate,
    MediumDate,
    ShortDate,
    Month,
    Hours,
    Time12,
    Time24,
    Joined,
    NearDays,
    Now,
    NearMonths,
    NearYears,
    /// The first of the patterns for the units of time, the past and the
    /// future of each.
    Relative,
}

impl Language {
    /// Returns the tag of the language, such as `de-CH`.
    pub const fn tag(&self) -> &'static str {
        let mut end = 0;
        while self.0.as_bytes()[end] != b'\n' {
            end += 1;
        }
        self.0.split_at(end).0
    }

    pub(crate) fn right_to_left(&self) -> bool {
        matches!(self.get(Field::Script), "Arab" | "Hebr")
    }

    pub(crate) fn get(&self, field: Field) -> &'static str {
        self.line(field as usize)
    }

    pub(crate) fn line(&self, at: usize) -> &'static str {
        self.0.split('\n').nth(at).unwrap_or_default()
    }

    /// Returns one of the names in `field`.
    pub(crate) fn part(&self, field: Field, at: usize) -> &'static str {
        self.get(field).split('|').nth(at).unwrap_or_default()
    }

    /// Returns `alone`, or `usual` for a language that has no names of its own
    /// for that.
    pub(crate) fn either(&self, alone: Field, usual: Field) -> Field {
        if self.get(alone).is_empty() {
            usual
        } else {
            alone
        }
    }

    /// Returns whether a person who reads one of the two reads the other.
    pub(crate) fn is_kin(&self, other: &Language) -> bool {
        self.subtag() == other.subtag() && self.get(Field::Script) == other.get(Field::Script)
    }

    fn subtag(&self) -> &'static str {
        self.tag().split('-').next().unwrap_or_default()
    }

    /// Returns the forms of the language with their rules, without `other`.
    pub(crate) fn plurals(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let rules = self.get(Field::Plurals).split('|');
        rules.filter_map(|rule| rule.split_once(':'))
    }

    /// Returns the form for the number that is written as `digits`, such as
    /// `12` or `1.50`.
    pub(crate) fn plural(&self, digits: &str) -> &'static str {
        let operands = Operands::of(digits);
        self.plurals()
            .find(|(_, rule)| operands.fit(rule))
            .map_or("other", |(name, _)| name)
    }
}

/// Returns whether two tags are the same but for their case and the character
/// between their parts.
pub(crate) fn same(tag: &str, other: &str) -> bool {
    let plain = |byte: u8| match byte {
        b'_' => b'-',
        byte => byte.to_ascii_lowercase(),
    };
    tag.bytes().map(plain).eq(other.bytes().map(plain))
}

/// Returns the region that `tag` names.
pub(crate) fn region(tag: &str) -> Option<&str> {
    let parts = tag.split(['-', '_']).skip(1);
    parts
        .take_while(|part| part.len() > 1)
        .find(|part| match part.len() {
            2 => part.bytes().all(|byte| byte.is_ascii_alphabetic()),
            3 => part.bytes().all(|byte| byte.is_ascii_digit()),
            _ => false,
        })
}

/// Returns the day that weeks start with in `region`.
pub(crate) fn first_day(region: &str) -> Weekday {
    let lists = |regions: &str| {
        let mut regions = regions.split(' ');
        regions.any(|known| known.eq_ignore_ascii_case(region))
    };
    let found = FIRST_DAYS.iter().find(|(_, regions)| lists(regions));
    match found {
        Some((4, _)) => Weekday::Friday,
        Some((5, _)) => Weekday::Saturday,
        Some((6, _)) => Weekday::Sunday,
        _ => Weekday::Monday,
    }
}

/// The largest power of ten that a rule divides by.
const LARGEST: u64 = 1_000_000;

/// What the rules for plurals ask about a number.
struct Operands {
    /// The digits before the point.
    whole: u64,
    /// The digits after the point.
    fraction: u64,
    /// How many digits lie after the point.
    places: u64,
    /// The digits after the point without the zeros at the end.
    trimmed: u64,
}

impl Operands {
    fn of(digits: &str) -> Operands {
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        Operands {
            whole: number(whole),
            fraction: number(fraction),
            places: fraction.len() as u64,
            trimmed: number(fraction.trim_end_matches('0')),
        }
    }

    /// Returns whether the number fits a rule such as `n % 10 = 2..4 and v = 0`.
    fn fit(&self, rule: &str) -> bool {
        let holds = |relation: &str| {
            let (left, right, wanted) = match relation.split_once(" != ") {
                Some((left, right)) => (left, right, false),
                None => {
                    let (left, right) = relation.split_once(" = ").unwrap_or_default();
                    (left, right, true)
                }
            };
            let (operand, divisor) = left.split_once(" % ").unwrap_or((left, ""));
            let value = match operand {
                "n" if self.trimmed == 0 => Some(self.whole),
                "n" => None,
                "i" => Some(self.whole),
                "v" => Some(self.places),
                "f" => Some(self.fraction),
                "t" => Some(self.trimmed),
                _ => Some(0),
            };
            let divisor: Option<u64> = divisor.parse().ok();
            let value = value.map(|value| value % divisor.unwrap_or(u64::MAX));
            let within = right.split(',').any(|range| {
                let (from, to) = range.split_once("..").unwrap_or((range, range));
                let bounds = from.parse::<u64>().ok().zip(to.parse().ok());
                value
                    .zip(bounds)
                    .is_some_and(|(value, (from, to))| (from..=to).contains(&value))
            });
            within == wanted
        };
        rule.split(" or ").any(|all| all.split(" and ").all(holds))
    }
}

/// Reads digits. Of a number that is too long only the last ones stay, with
/// others before them, which is all that a rule can tell.
fn number(digits: &str) -> u64 {
    digits.parse().unwrap_or_else(|_| {
        let last = digits.len().saturating_sub(6);
        let tail = digits.get(last..).and_then(|tail| tail.parse::<u64>().ok());
        tail.map_or(0, |tail| LARGEST * LARGEST + tail)
    })
}

#[cfg(test)]
#[path = "language_tests.rs"]
mod tests;
