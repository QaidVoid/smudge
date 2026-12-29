//! Texts in several languages, and numbers, dates and times in the way of each.
//!
//! [`messages!`] makes a function of every text of an app. The texts come from
//! a file for each language, which a translator edits:
//!
//! ```text
//! # locales/en.ftl
//! greeting = Hello, { $name }!
//! files = { $count ->
//!     [one] One file
//!    *[other] { $count } files
//! }
//! ```
//!
//! ```
//! use smudge_core::App;
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_text::label;
//! use smudge_widgets::column;
//!
//! smudge_locale::messages! {
//!     /// The texts of the app.
//!     pub mod texts {
//!         languages:
//!             EN = "greeting = Hello, { $name }!\n\
//!                   files = { $count ->\n [one] One file\n *[other] { $count } files\n }",
//!             DE = "greeting = Hallo, { $name }!\n\
//!                   files = { $count ->\n [one] Eine Datei\n *[other] { $count } Dateien\n }";
//!
//!         /// Greets the person.
//!         greeting(name);
//!         /// Counts the files.
//!         files(count);
//!     }
//! }
//!
//! let count = RwSignal::new(1200);
//! let view = move || {
//!     let count = count.clone();
//!     column()
//!         .child(label(|| texts::greeting("Ada")))
//!         .child(label(move || texts::files(count.get())))
//! };
//!
//! fn setup(app: &mut App) {
//!     app.set_languages(texts::LANGUAGES);
//!     app.set_widget_texts(texts::widget_text);
//! }
//! assert_eq!(texts::files(1200), "1,200 files");
//! # let _ = (view, setup);
//! ```
//!
//! Such a function reads the language that the app shows, so a label with one
//! follows it, and only the labels whose text changed are laid out again.
//!
//! The formats are from the Unicode CLDR. An app carries those of the languages
//! that it names, at about two kilobytes for each.
//!
//! # License
//!
//! The code has the licenses of the other crates of Smudge, MIT or Apache-2.0.
//! The language data in [`languages`] is generated from the
//! [Unicode CLDR](https://cldr.unicode.org) 48.2 and has the Unicode License v3,
//! `Unicode-3.0`, whose text is in `data/LICENSE-UNICODE` of the package. An app
//! that lists the licenses of its parts names it too.

#![forbid(unsafe_code)]

mod arg;
mod catalog;
mod formats;
mod language;
pub mod languages;
mod number;
mod texts;

pub use arg::Arg;
pub use formats::{DateStyle, Formats, Unit};
pub use language::Language;
pub use number::Number;

/// What the code that [`messages!`] writes needs.
#[doc(hidden)]
pub mod private {
    pub use crate::texts::{Entry, formats, message, problems, source, widget_text};
    pub use smudge_core::widget_text::WidgetText;
}

/// Makes a module with a function for every text of an app.
///
/// The module starts with the [languages], the one of the app first. It is the
/// one to fall back to. Each has the text of its file, which
/// `include_str!("de.ftl")` puts into the program. One without a file, such as
/// `DE_CH` beside `DE`, takes the texts of the same language and has formats of
/// its own.
///
/// Then come the messages with the names of their values. The function of a
/// message takes them in that order, as anything that becomes an [`Arg`]. The
/// name in the file can have `-` in the place of `_`.
///
/// The module has these items beside them:
///
/// - `LANGUAGES`, the tags for
///   [`App::set_languages`](smudge_core::App::set_languages) or the options of
///   the window.
/// - `formats()`, the [`Formats`] to show, which a binding follows as it follows
///   a message.
/// - `widget_text`, for
///   [`App::set_widget_texts`](smudge_core::App::set_widget_texts). It takes the
///   texts of the widgets from the files, by names such as `smudge-close`.
/// - `problems()`, which lists what is wrong with the files: a message that a
///   language lacks, one that the code does not know, a value that there is not,
///   a form of the plural that is missing, and lines that cannot be read. A test
///   with the name `the_messages_are_complete` checks that there are none, so
///   `cargo test` finds them.
///
/// A message without a text in the language that shows takes the one of the first
/// language, and one line on stderr or in the console of the browser says so.
///
/// [languages]: crate::languages
///
/// ```
/// smudge_locale::messages! {
///     mod texts {
///         languages:
///             EN = "\
/// sent = { $name } sent { $count ->
///     [one] a photo
///    *[other] { $count } photos
/// }.",
///             DE = "\
/// sent = { $name } hat { $count ->
///     [one] ein Foto
///    *[other] { $count } Fotos
/// } gesendet.",
///             DE_CH;
///
///         /// Says who sent how many photos.
///         sent(name, count);
///     }
/// }
///
/// assert_eq!(texts::sent("Ada", 1), "Ada sent a photo.");
/// assert_eq!(texts::sent("Ada", 3), "Ada sent 3 photos.");
/// assert_eq!(texts::LANGUAGES, ["en", "de", "de-CH"]);
/// assert_eq!(texts::problems(), [""; 0]);
/// ```
#[macro_export]
macro_rules! messages {
    (
        $(#[$outer:meta])*
        $visible:vis mod $module:ident {
            languages: $($language:ident $(= $source:expr)?),+ $(,)?;
            $($(#[$doc:meta])* $id:ident $(($($value:ident),* $(,)?))?;)*
        }
    ) => {
        $(#[$outer])*
        $visible mod $module {
            const COUNT: usize = [$(stringify!($language)),+].len();

            static ENTRIES: [$crate::private::Entry; COUNT] = [$(
                $crate::private::Entry::new(
                    &$crate::languages::$language,
                    $crate::private::source(&[$($source)?]),
                )
            ),+];

            /// The languages of the app, with the one to fall back to first.
            #[allow(dead_code, reason = "an app may need a part of the module")]
            pub const LANGUAGES: [&str; COUNT] = [$($crate::languages::$language.tag()),+];

            /// Returns the formats of the language that the app shows.
            #[allow(dead_code, reason = "an app may need a part of the module")]
            pub fn formats() -> $crate::Formats {
                $crate::private::formats(&ENTRIES)
            }

            /// Returns the translation of a text that a widget brings itself.
            #[allow(dead_code, reason = "an app may need a part of the module")]
            pub fn widget_text(
                text: $crate::private::WidgetText,
                values: &[(&'static str, &str)],
            ) -> ::std::option::Option<::std::string::String> {
                $crate::private::widget_text(&ENTRIES, text, values)
            }

            /// Returns what is wrong with the files of the languages.
            #[allow(dead_code, reason = "an app may need a part of the module")]
            pub fn problems() -> ::std::vec::Vec<::std::string::String> {
                $crate::private::problems(
                    &ENTRIES,
                    &[$((stringify!($id), &[$($(stringify!($value)),*)?])),*],
                )
            }

            #[cfg(test)]
            #[test]
            fn the_messages_are_complete() {
                let problems = problems();
                assert!(problems.is_empty(), "{}", problems.join("\n"));
            }

            $(
                $(#[$doc])*
                pub fn $id($($($value: impl ::std::convert::Into<$crate::Arg>),*)?)
                    -> ::std::string::String
                {
                    $crate::private::message(
                        &ENTRIES,
                        stringify!($id),
                        &[$($((stringify!($value), $value.into())),*)?],
                    )
                }
            )*
        }
    };
}
