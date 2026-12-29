//! How a language writes numbers, for the widgets that show and read them.

use std::rc::Rc;

/// How a [`number_field`](crate::number_field) and the
/// [charts](crate::chart) write and read numbers.
///
/// The default writes `1234.5`. Change what differs and give it to a widget
/// with [`NumberExt::locale`].
///
/// ```
/// use smudge_widgets::NumberLocale;
///
/// let mut german = NumberLocale::default();
/// german.decimal = ",".into();
/// german.group = ".".into();
/// assert_eq!(german.write(-1234.5), "-1.234,5");
/// assert_eq!(german.read("1.234,5"), Some(1234.5));
/// assert_eq!(german.read("1.234"), Some(1234.0));
/// assert_eq!(german.read("1.5"), Some(1.5));
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct NumberLocale {
    /// The mark before the decimals.
    pub decimal: String,
    /// The mark between groups of digits, or an empty text for none.
    pub group: String,
    /// How many digits a group has, but for the last one, which has three.
    /// Zero counts as three.
    pub group_size: usize,
    /// How many digits a number has before the decimals when they are grouped
    /// first. It is five where `1234` has no mark and `12 345` has one.
    pub group_from: usize,
    /// The sign before a number below zero.
    pub minus: String,
    /// The pattern of a share in percent, with `{number}`.
    pub percent: String,
    /// The digit zero of the script that numbers are written in. The other nine
    /// digits follow it in Unicode. A person can type these and the ones from
    /// `0` to `9`.
    pub zero: char,
}

impl Default for NumberLocale {
    fn default() -> NumberLocale {
        NumberLocale {
            decimal: ".".into(),
            group: String::new(),
            group_size: 3,
            group_from: 4,
            minus: "-".into(),
            percent: "{number}%".into(),
            zero: '0',
        }
    }
}

impl NumberLocale {
    /// Writes a number with all its decimals. A number that is not finite stands
    /// as `inf` or `NaN`.
    pub fn write(&self, number: f64) -> String {
        self.localized(&number.to_string(), true)
    }

    /// Reads a number that a person typed, or returns `None` for any other text.
    ///
    /// The marks between groups can be left out, and where they stand, the
    /// groups must have their size, so `1,5` is no number in English. A space
    /// also parts groups. A point starts the decimals in every language, unless
    /// it parts groups in this one and stands where it does so.
    pub fn read(&self, text: &str) -> Option<f64> {
        let text = simple(&plain_digits(self.zero, text));
        let text = text.trim();
        let (sign, text) = match text.strip_prefix(['-', '+']) {
            Some(rest) => (&text[..1], rest.trim_start()),
            None => ("", text),
        };
        let (decimal, group) = (simple(&self.decimal), simple(&self.group));
        let point_groups = group == "." && self.whole(text, ".").is_some();
        let (whole, fraction) = text
            .split_once(&*decimal)
            .or_else(|| text.split_once('.').filter(|_| !point_groups))
            .unwrap_or((text, ""));
        let whole = match whole {
            "" if !fraction.is_empty() => "0".to_owned(),
            whole => self.whole(whole, &group)?,
        };
        if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        format!("{sign}{whole}.{fraction}0").parse().ok()
    }

    fn size(&self) -> usize {
        match self.group_size {
            0 => 3,
            size => size,
        }
    }

    /// Returns the digits of `text`, in which `group` or a space may part them.
    fn whole(&self, text: &str, group: &str) -> Option<String> {
        let spaced = if group.is_empty() {
            text.to_owned()
        } else {
            text.replace(group, " ")
        };
        let parts: Vec<&str> = spaced.split(' ').collect();
        let digits = |part: &&str| part.bytes().all(|byte| byte.is_ascii_digit());
        if spaced.is_empty() || !parts.iter().all(digits) {
            return None;
        }
        let fits = match &*parts {
            [first, middle @ .., last] => {
                let sized = |part: &&str| part.len() == 3 || part.len() == self.size();
                (1..=3).contains(&first.len())
                    && !first.starts_with('0')
                    && middle.iter().all(sized)
                    && last.len() == 3
            }
            _ => true,
        };
        fits.then(|| parts.concat())
    }
}

/// Writes and reads numbers in a language. The widgets know a locale by this
/// alone, so an app that sets none carries no code for it.
pub(crate) trait Numbers {
    /// Writes a number of the digits from `0` to `9` with a point before the
    /// decimals, with marks between its groups if `grouped`.
    fn localized(&self, plain: &str, grouped: bool) -> String;

    /// Writes a share, given in percent as [`Numbers::localized`] takes it.
    fn share(&self, plain: &str) -> String;

    /// Reads what a person typed.
    fn typed(&self, text: &str) -> Option<f64>;
}

/// Returns the locale of a widget, as a tracked read.
pub(crate) type Locales = Rc<dyn Fn() -> Rc<dyn Numbers>>;

impl Numbers for NumberLocale {
    fn localized(&self, plain: &str, grouped: bool) -> String {
        let (sign, size) = match plain.strip_prefix('-') {
            Some(size) => (&*self.minus, size),
            None => ("", plain),
        };
        if !size.starts_with(|first: char| first.is_ascii_digit()) {
            return plain.to_owned();
        }
        let (size, power) = size.split_once('e').unwrap_or((size, ""));
        let (whole, fraction) = size.split_once('.').unwrap_or((size, ""));
        let grouped = grouped && whole.len() >= self.group_from.max(4);
        let mut text = sign.to_owned();
        for (at, digit) in whole.char_indices() {
            let left = whole.len() - at;
            if grouped && at > 0 && left >= 3 && (left - 3).is_multiple_of(self.size()) {
                text.push_str(&self.group);
            }
            text.push(digit);
        }
        if !fraction.is_empty() {
            text.push_str(&self.decimal);
            text.push_str(fraction);
        }
        if !power.is_empty() {
            text.push('e');
            text.push_str(&power.replace('-', &self.minus));
        }
        native_digits(self.zero, text)
    }

    fn share(&self, plain: &str) -> String {
        self.percent
            .replace("{number}", &self.localized(plain, true))
    }

    fn typed(&self, text: &str) -> Option<f64> {
        self.read(text)
    }
}

/// Lets a [`number_field`](crate::number_field), a [`chart`](crate::chart::chart)
/// and a [`live_line`](crate::chart::live_line) write numbers as a language
/// does.
pub trait NumberExt: Sized {
    /// Sets how numbers are written and, in a field, read. `locale` runs again
    /// when a signal it reads changes, so it can follow the language of the app.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_widgets::{NumberExt, NumberLocale, number_field};
    ///
    /// let price = number_field("Price", RwSignal::new(9.5), 0.0..=1e6, 0.01).locale(|| {
    ///     let mut locale = NumberLocale::default();
    ///     locale.decimal = ",".into();
    ///     locale
    /// });
    /// ```
    fn locale(self, locale: impl Fn() -> NumberLocale + 'static) -> Self;
}

/// Returns `locale` as the widgets keep it.
pub(crate) fn locales(locale: impl Fn() -> NumberLocale + 'static) -> Locales {
    let locale = smudge_core::hot::wrap(locale);
    Rc::new(move || Rc::new(locale()))
}

/// Writes the digits from `0` to `9` in `text` in the script with `zero`.
pub(crate) fn native_digits(zero: char, text: String) -> String {
    if zero == '0' {
        return text;
    }
    let native = |digit: u32| char::from_u32(zero as u32 + digit);
    let written = text.chars().map(|character| {
        let digit = character.to_digit(10).and_then(native);
        digit.unwrap_or(character)
    });
    written.collect()
}

/// Returns `text` with the digits of the script with `zero` as the ones from
/// `0` to `9`.
pub(crate) fn plain_digits(zero: char, text: &str) -> String {
    let plain = text.chars().map(|character| {
        let digit = (character as u32).checked_sub(zero as u32);
        digit
            .and_then(|digit| char::from_digit(digit, 10))
            .unwrap_or(character)
    });
    plain.collect()
}

/// Returns `text` with one character for each kind of space, minus and
/// apostrophe, and without the marks that only turn its direction.
fn simple(text: &str) -> String {
    let characters = text.chars().filter_map(|character| match character {
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
            None
        }
        '\u{2212}' => Some('-'),
        '\u{2019}' => Some('\''),
        space if space.is_whitespace() => Some(' '),
        other => Some(other),
    });
    characters.collect()
}

#[cfg(test)]
#[path = "number_locale_tests.rs"]
mod tests;
