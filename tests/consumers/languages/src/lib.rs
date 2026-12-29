//! An app with texts in two languages, a date and a calendar.

use smudge::locale::{DateStyle, messages};
use smudge::prelude::*;
use smudge::widgets::{CalendarExt, Date, calendar};

messages! {
    /// The texts of the app.
    pub mod texts {
        languages: EN = include_str!("en.ftl"), DE = include_str!("de.ftl");

        /// Says when something is due.
        due(date);
    }
}

/// Builds the view of the app.
pub fn view(day: Date) -> Element<Panel> {
    column()
        .child(label(move || {
            texts::due(texts::formats().date(day, DateStyle::Long))
        }))
        .child(calendar(RwSignal::new(Some(day))).locale(|| texts::formats().calendar()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_written_in_the_language_of_the_app() {
        let day = Date::new(2026, 3, 9).expect("a date");
        let date = texts::formats().date(day, DateStyle::Long);
        assert_eq!(texts::due(date), "Due March 9, 2026");
        let _ = view(day);
    }
}
