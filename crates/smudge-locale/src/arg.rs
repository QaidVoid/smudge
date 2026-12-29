//! The values in a message.

use crate::number::Number;

/// A value for a message: a text or a number.
///
/// The functions that [`messages!`](crate::messages) makes take whatever
/// becomes one, such as a `&str`, a `String`, an integer, a float or a
/// [`Number`]. A number chooses the plural and shows in the format of the
/// language. An amount, a date or a time goes in as the text that
/// [`Formats`](crate::Formats) writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// A text.
    Text(String),
    /// A number.
    Number(Number),
}

impl From<&str> for Arg {
    fn from(text: &str) -> Arg {
        Arg::Text(text.to_owned())
    }
}

impl From<&String> for Arg {
    fn from(text: &String) -> Arg {
        Arg::Text(text.clone())
    }
}

impl From<String> for Arg {
    fn from(text: String) -> Arg {
        Arg::Text(text)
    }
}

impl<N: Into<Number>> From<N> for Arg {
    fn from(number: N) -> Arg {
        Arg::Number(number.into())
    }
}
