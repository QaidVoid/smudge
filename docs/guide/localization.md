# Languages and formats

<p class="lead">With the <code>locale</code> feature, an app shows its texts in the language of the person, and writes numbers, amounts, dates and times as that language does. Only the languages that you name are in the program.</p>

```toml
[dependencies]
smudge = { version = "0.8", features = ["locale"] }
```

The feature is new in 0.8.

## A file for each language

The texts lie in one file for each language, which a translator can edit without Rust. This is `src/locales/en.ftl`:

```text
# $name: the first name of the person
greeting = Hello, { $name }!

photos = { $count ->
    [one] One photo
   *[other] { $count } photos
}

taken = Taken on { $date }
price = Print it for { $amount }
ad = Ad
```

And `src/locales/de.ftl`:

```text
greeting = Hallo, { $name }!

photos = { $count ->
    [one] Ein Foto
   *[other] { $count } Fotos
}

taken = Aufgenommen am { $date }
price = Drucken für { $amount }
ad = Anzeige
smudge-close = Schließen
```

`messages!` compiles the files into the program and makes a function of every text. Name the languages first, with the one to fall back to at the start, then the texts with their values:

```rust
use smudge::locale::{DateStyle, messages};
use smudge::prelude::*;
use smudge::widgets::Date;

messages! {
    /// The texts of the app.
    mod texts {
        languages:
            EN = include_str!("locales/en.ftl"),
            DE = include_str!("locales/de.ftl"),
            DE_CH;

        /// Greets the person.
        greeting(name);
        /// Counts the photos of an album.
        photos(count);
        /// Says when a photo was taken.
        taken(date);
        /// Says what a print costs.
        price(amount);
        /// Marks an ad.
        ad();
    }
}

fn album(count: RwSignal<u32>, day: Date) -> Element<Panel> {
    column()
        .child(label(|| texts::greeting("Ada")))
        .child(label(move || texts::photos(count.get())))
        .child(label(move || texts::taken(texts::formats().date(day, DateStyle::Long))))
        .child(label(|| texts::price(texts::formats().currency(0.29, "EUR"))))
}

fn main() -> Result<(), PlatformError> {
    let day = Date::new(2026, 3, 9).expect("a date");
    run_with(
        WindowOptions::new("Album", Size::new(420.0, 240.0)).languages(texts::LANGUAGES),
        move || album(RwSignal::new(3), day),
        |app| app.set_widget_texts(texts::widget_text),
    )
}
```

The languages are the constants of [`smudge::locale::languages`](https://docs.rs/smudge-locale/latest/smudge_locale/languages/index.html). `languages(texts::LANGUAGES)` tells the window which ones the app has. Smudge then picks the first language of the person that is among them, as [Right-to-left interfaces](./layout#right-to-left-interfaces) describes, and mirrors the app in Arabic or Hebrew.

A function such as `texts::photos` reads the language that shows. Pass it in a closure, as above, and the label follows when the person changes the language. Only the labels whose text is another one are laid out again.

### What a text can hold

The files are in a part of the [Fluent](https://projectfluent.org/fluent/guide/) syntax, so editors and translation tools know them:

| In the file | What it is |
|---|---|
| `# A note` | A note for the translator. |
| `name = Text` | A text. It goes on in the lines below it that start with a space. |
| `{ $count }` | A value. A number has the format of the language. |
| `{ $count -> … }` | A choice. Each case has a line of its own, and the one with `*` is for everything else. |
| `{ name }`, `{ -brand }` | Another text of the file. One that only other texts use starts with `-`. |
| `{"{"}` | Characters that have a meaning otherwise, and spaces at an end. |

The cases of a choice are texts, numbers such as `[0]`, or the plural forms `zero`, `one`, `two`, `few`, `many` and `other`. Each language has its own of these: Japanese has one, English two and Arabic all six. Attributes, functions and terms with values are not supported.

A value can be a name that somebody typed. If it is written in the other direction, it gets invisible marks around it, so it cannot reorder the text beside it.

### Finding mistakes

`cargo test` checks the files, because `messages!` adds a test with the name `the_messages_are_complete`. It fails with the language, the line and the name of the text when a language lacks a text or a plural form, when a name or a value is misspelled, and when a line cannot be read. The compiler finds a misspelled name in your code, since each text is a function.

If a text is missing all the same, the app shows the one of the first language and says so once, on stderr or in the console of the browser. It does not panic.

### Regions

A region takes the texts of its language. Give it a file with only what differs, or none, as `DE_CH` above. It still has its own formats: a person in Zurich reads `1'234.50` and one in Berlin `1.234,50`. Without `DE_CH` both read the second one.

`EN` has the formats of the United States. Add `EN_001`, English for the rest of the world, to show dates with the day first there.

## Numbers, dates and times

`texts::formats()` returns the formats of the language that shows:

```rust
let formats = Formats::from(&languages::FR);
let date = Date::new(2026, 3, 9).expect("a date");
let time = Time::new(15, 5).expect("a time");

assert_eq!(formats.number(1234.5), "1\u{202f}234,5");
assert_eq!(formats.number(Number::from(2).decimals(2)), "2,00");
assert_eq!(formats.percent(0.07), "7\u{a0}%");
assert_eq!(formats.currency(9.5, "EUR"), "9,50\u{a0}€");
assert_eq!(formats.date(date, DateStyle::Full), "lundi 9 mars 2026");
assert_eq!(formats.time(time), "15:05");
assert_eq!(formats.date_time(date, time, DateStyle::Long), "9 mars 2026 à 15:05");
assert_eq!(formats.relative(-3, Unit::Day), "il y a 3 jours");
assert_eq!(formats.relative_seconds(7200), "dans 2 heures");
```

Hand an amount, a date or a time to a text as the string that these return, and a plain number as it is, so that it can choose the plural.

The clock follows the setting of the system where there is one, and the first day of the week follows the region of the person, whatever the language is. Dates are in the Gregorian calendar. The app brings the time zone, as [Dates and times](./widgets#dates-and-times) says.

The data is from the [Unicode CLDR](https://cldr.unicode.org) and the same on every system, so a test on Linux shows what a person on Android reads. It has the Unicode License v3, whose text is in `data/LICENSE-UNICODE` of the `smudge-locale` package. Name it where your app lists the licenses of its parts.

## Calendars and fields

`formats().calendar()` gives a calendar, a date field and a time field the names, the order and the first day of the week:

```rust
let day = RwSignal::new(None);
let field = date_field(day).locale(|| texts::formats().calendar());
```

## Number fields and charts

`formats().numbers()` gives a number field and a chart the marks, the digits and the sign of the language:

```rust
use smudge::widgets::chart::{ChartExt, ChartKind, Series, chart};
use smudge::widgets::{NumberExt, number_field};

let price = RwSignal::new(1249.5);
let field = number_field("Price", price, 0.0..=1e6, 0.01).locale(|| texts::formats().numbers());
let shares = chart(|| vec![Series::new("Print", [120.5]), Series::new("Post", [40.0])])
    .kind(ChartKind::Pie)
    .locale(|| texts::formats().numbers());
```

The field then shows `1.249,50` in German. While it has the focus, the marks between the groups go, so the text is `1249,50`. A person can type or paste a number with or without these marks, with the digits of the language or with 0 to 9. A point starts the decimals in every language, unless it parts groups in this one: in German `1.5` is one and a half, but `1.234` is one thousand two hundred and thirty-four. When the focus leaves the field, it shows the number that it understood, and a text that is no number in the language, such as `1,5` in English, goes back to the number before. The signal, the steps and the limits stay plain numbers. On Android the field asks for the keyboard for numbers.

A chart writes the shares of a pie, the values and the vertical axis in the language, and `live_line` the value that a screen reader hears. The horizontal axis has no marks between groups, because its numbers are often years. An axis with a `format` of its own keeps that. Without `locale`, fields and charts write `1249.5` in every language.

## A menu for the language

An app follows the system until it says otherwise. `bind_language` lets it say so with a signal, which you can save with the other settings:

```rust
let chosen = RwSignal::new(None::<String>);
let (menu, shown) = (chosen.clone(), chosen);

run_with(
    WindowOptions::new("Album", Size::new(420.0, 240.0)).languages(texts::LANGUAGES),
    move || {
        let (german, system) = (menu.clone(), menu.clone());
        row()
            .child(button("Deutsch").on_press(move || german.set(Some("de".into()))))
            .child(button("System").on_press(move || system.set(None)))
    },
    move |app| app.bind_language(move || shown.get()),
)
```

A tag that the app has no texts for leaves the choice to the system. The example `languages` has such a menu in English, German, Swiss German and Arabic: `cargo run --example languages -p smudge --features locale,system-fonts`.

## The texts of the widgets

Some widgets bring texts of their own, mostly names that only a screen reader says. They are English until you call `app.set_widget_texts(texts::widget_text)`, as the first example does. The files can then have a text for each, such as `smudge-close` above, and one that is missing stays English. An app without the `locale` feature can pass a closure of its own.

| Name | English |
|---|---|
| `smudge-close`, `smudge-minimize`, `smudge-maximize`, `smudge-restore` | Close, Minimize, Maximize, Restore |
| `smudge-resize` | Resize, on the divider of a split view |
| `smudge-search`, `smudge-no-matches` | Search, No matches |
| `smudge-moved` | Moved to position { $place } of { $count } |
| `smudge-color-square`, `smudge-color-shares`, `smudge-hue`, `smudge-alpha`, `smudge-hex-color`, `smudge-hex-color-help` | The parts of a color picker. `smudge-color-shares` has `$saturation` and `$brightness`. |
| `smudge-chart`, `smudge-live-chart`, `smudge-chart-data`, `smudge-chart-series`, `smudge-chart-value`, `smudge-chart-share` | The names in a chart |
| `smudge-terminal` | Terminal |
| `smudge-copy`, `smudge-diff`, `smudge-old-line`, `smudge-new-line` | The names in Markdown and in a diff. The last two have `$line`. |
| `smudge-code-editor-help` | Press Escape and then Tab to leave the editor |
| `smudge-dock-…` | The commands and messages of a dock, with `$panel` and `$other` |

[`WidgetText`](https://docs.rs/smudge-core/latest/smudge_core/widget_text/struct.WidgetText.html) lists them all with their values. The words of a calendar come with its `locale` instead.

### The word on an ad

The word on a [native ad](./ads#native-ads) is a text of your app, "Ad" if you give none. Take it from a message:

```rust
use smudge_ads::{NativeAdLayout, native_ad, native_ad_view};

let unit = "ca-app-pub-3940256099942544/2247696110";
let ad = native_ad(unit, NativeAdLayout::Card).label(texts::ad());
let view = native_ad_view(&ad);
```

The ad keeps the word that it was made with. To change it with the language, make the ad again, which loads a new one.

### Documents

The numbers of a list in [Markdown](./markdown) and of the lines in a diff stay as they are in every language, because they belong to the document. Only the names around them, such as "Copy", are texts of the widgets.

## Fonts

A translation needs a font with its letters. The bundled fonts have Latin, Greek and Cyrillic ones. For others, turn on `system-fonts` or [register your own](./text-and-input#your-own-fonts), which is the only way on the web. Chinese, Japanese and Thai break lines better with `complex-scripts`.

## What it adds

The texts and formats of two languages add about 48 KB to a program and about 25 KB to its download. Each language more adds about 3 KB. [Shipping a small binary](./small-binary#languages) has the measurements.
