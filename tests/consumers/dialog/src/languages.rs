//! The languages of the calendar.

smudge::locale::messages! {
    /// The texts of the tool, whose formats are what it takes.
    pub(crate) mod texts {
        languages:
            EN = "calendar = Calendar",
            DE = "calendar = Kalender",
            ES = "calendar = Calendario",
            FR = "calendar = Calendrier",
            JA = "calendar = カレンダー";

        /// Names the calendar.
        calendar();
    }
}
