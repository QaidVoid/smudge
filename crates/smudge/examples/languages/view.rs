use smudge::core::App;
use smudge::locale::{DateStyle, messages};
use smudge::prelude::*;
use smudge::widgets::{CalendarExt, Date, calendar, dropdown};

messages! {
    /// The texts of the app.
    pub(super) mod texts {
        languages:
            EN = include_str!("en.ftl"),
            DE = include_str!("de.ftl"),
            DE_CH = include_str!("de-CH.ftl"),
            AR = include_str!("ar.ftl");

        /// Names the menu of the languages.
        language();
        /// Leaves the language to the system.
        system();
        /// Greets the person.
        greeting(name);
        /// Counts the photos of a trip.
        photos(count);
        /// Says what the trip cost.
        cost(amount);
        /// Says when the trip starts.
        start(date);
        /// Asks for a day before one is picked.
        pick();
    }
}

/// The initial size of the window.
pub(super) const WINDOW_SIZE: Size = Size {
    width: 420.0,
    height: 620.0,
};

/// The tags of the languages with the names that their readers know. The first
/// place of the menu, before them, is the one of the system.
const NAMES: [(&str, &str); 4] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("de-CH", "Deutsch (Schweiz)"),
    ("ar", "العربية"),
];

/// Lets the app show the language at the place `chosen` of the menu.
pub(super) fn setup(app: &mut App, chosen: RwSignal<usize>) {
    app.set_widget_texts(texts::widget_text);
    app.bind_language(move || {
        let (tag, _) = NAMES.get(chosen.get().checked_sub(1)?)?;
        Some((*tag).to_owned())
    });
}

/// Builds the menu and a page of texts below it.
pub(super) fn page(chosen: RwSignal<usize>) -> Element<Panel> {
    let day = RwSignal::new(Date::new(2026, 3, 9));
    let count = RwSignal::new(1_u32);
    let (picked, shown, more) = (day.clone(), count.clone(), count);
    let languages = || {
        let names = NAMES.iter().map(|(_, name)| (*name).to_owned());
        [texts::system()].into_iter().chain(names).collect()
    };
    column()
        .padding(px(24.0))
        .gap(Size::new(0.0, 14.0))
        .align_items(Align::Start)
        .child(
            dropdown(languages, chosen)
                .accessible_label(texts::language)
                .width(px(200.0)),
        )
        .child(label(|| texts::greeting("Ada")).font_size(20.0))
        .child(
            row()
                .gap(Size::new(10.0, 0.0))
                .align_items(Align::Center)
                .child(label(move || texts::photos(shown.get())))
                .child(
                    button("+")
                        .on_press(move || more.update(|count| *count = (*count * 3 + 1) % 5000)),
                ),
        )
        .child(label(|| {
            texts::cost(texts::formats().currency(1249.5, "EUR"))
        }))
        .child(label(move || match picked.get() {
            Some(day) => texts::start(texts::formats().date(day, DateStyle::Full)),
            None => texts::pick(),
        }))
        .child(calendar(day).locale(|| texts::formats().calendar()))
}
