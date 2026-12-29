//! Numbers as their decimal digits, so that none is too large or loses digits.

/// The most digits after the point that a number is written with.
const MOST_PLACES: usize = 100;

/// A number to write, made of any integer or float.
///
/// Without [`decimals`](Number::decimals) it shows up to three digits after the
/// point, and those that its kind has: none for a percentage and as many as the
/// currency for an amount. The last one is rounded, with a half going away from
/// zero.
///
/// ```
/// use smudge_locale::{Formats, Number, languages};
///
/// let german = Formats::from(&languages::DE);
/// assert_eq!(german.number(1234.5), "1.234,5");
/// assert_eq!(german.number(Number::from(1234.5).decimals(2)), "1.234,50");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub(crate) negative: bool,
    pub(crate) digits: Digits,
    places: Option<usize>,
}

/// The size of a number.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Digits {
    /// The digits with a point between them, such as `12.5`.
    Finite(String),
    Infinite,
    None,
}

impl Number {
    /// Shows exactly `places` digits after the point, but no more than 100.
    #[must_use]
    pub fn decimals(self, places: usize) -> Number {
        Number {
            places: Some(places.min(MOST_PLACES)),
            ..self
        }
    }

    /// Returns the number times a hundred.
    pub(crate) fn hundredfold(self) -> Number {
        let Digits::Finite(digits) = &self.digits else {
            return self;
        };
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let (moved, rest) = fraction.split_at(fraction.len().min(2));
        let whole = format!("{whole}{moved:0<2}");
        let digits = match whole.trim_start_matches('0') {
            "" => format!("0.{rest}"),
            whole => format!("{whole}.{rest}"),
        };
        Number {
            digits: Digits::Finite(digits),
            ..self
        }
    }

    /// Rounds the number, with `least` to `most` digits after the point unless
    /// it has a number of its own. Returns whether it is below zero and its
    /// digits, or `None` for an infinite one and one that is no number.
    pub(crate) fn rounded(&self, least: usize, most: usize) -> Option<(bool, String)> {
        let Digits::Finite(digits) = &self.digits else {
            return None;
        };
        let (least, most) = self.places.map_or((least, most), |places| (places, places));
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        let kept = &fraction[..fraction.len().min(most)];
        let mut all = format!("0{whole}{kept}").into_bytes();
        if fraction
            .as_bytes()
            .get(most)
            .is_some_and(|next| *next >= b'5')
        {
            for digit in all.iter_mut().rev() {
                if *digit < b'9' {
                    *digit += 1;
                    break;
                }
                *digit = b'0';
            }
        }
        let all: String = all.into_iter().map(char::from).collect();
        let (whole, fraction) = all.split_at(all.len() - kept.len());
        let whole = match whole.trim_start_matches('0') {
            "" => "0",
            whole => whole,
        };
        let fraction = format!("{:0<least$}", fraction.trim_end_matches('0'));
        let zero = whole == "0" && fraction.bytes().all(|digit| digit == b'0');
        let text = match &*fraction {
            "" => whole.to_owned(),
            fraction => format!("{whole}.{fraction}"),
        };
        Some((self.negative && !zero, text))
    }
}

macro_rules! from_numbers {
    ($($kind:ty),*) => {$(
        impl From<$kind> for Number {
            fn from(number: $kind) -> Number {
                let text = number.to_string();
                let (negative, digits) = match text.strip_prefix('-') {
                    Some(digits) => (true, digits),
                    None => (false, &*text),
                };
                Number {
                    negative,
                    digits: match digits {
                        "NaN" => Digits::None,
                        "inf" => Digits::Infinite,
                        digits => Digits::Finite(digits.to_owned()),
                    },
                    places: None,
                }
            }
        }
    )*};
}

from_numbers!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);
