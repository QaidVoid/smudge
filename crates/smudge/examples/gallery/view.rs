//! The gallery's shared view: the library's widgets and controls in their
//! states, in both built-in themes.
//!
//! The example and the integration test in `tests/gallery.rs` build the
//! same sections from [`Gallery`], whose signals seed one specimen of each
//! state. A section shows its rest, focused, checked, disabled and invalid
//! specimens side by side, and the ones the public APIs can drive are
//! bound to live signals, so no state needs a hover to show. The focused
//! specimen of every section stands first among its focusable controls,
//! so a Tab into the section reaches it.

use std::rc::Rc;

use smudge::core::clipboard;
use smudge::core::image::Image;
use smudge::core::theme::ColorValue;
use smudge::prelude::*;
use smudge::widgets::chart::{
    Axis, Chart, ChartExt, ChartKind, LiveSeries, Series, chart, live_line,
};
#[cfg(feature = "terminal")]
use smudge::widgets::terminal::{TerminalIo, terminal};
use smudge::widgets::{
    CalendarExt, Command, CommandPaletteExt, ContextMenuExt, Date, Time, TooltipExt, autocomplete,
    checkbox, combobox, command, command_palette, date_field, dropdown, menu, menu_check_item,
    menu_item, menu_separator, number_field, range_slider, slider, submenu, switch, tabs,
    time_field,
};

/// The plan a radio group picks.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Plan {
    /// The free plan.
    Free,
    /// The team plan.
    Team,
    /// The studio plan.
    Studio,
}

/// The drink a second radio group picks.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Drink {
    /// Tea.
    Tea,
    /// Coffee.
    Coffee,
}

/// One folder of the tree specimen's model.
#[derive(Clone)]
pub(crate) struct Node {
    /// The key of the folder.
    pub(crate) id: u64,
    /// The folder's name.
    pub(crate) name: &'static str,
    /// The folders inside it.
    pub(crate) folders: Vec<Node>,
}

/// One row of the table specimen.
#[derive(Clone)]
pub(crate) struct Doc {
    /// The row's key and first cell.
    pub(crate) name: &'static str,
    /// The size shown in the second cell.
    pub(crate) size: usize,
    /// The kind shown in the third cell.
    pub(crate) kind: &'static str,
}

/// The tree specimen's model.
fn tree_roots() -> Rc<[Node]> {
    Rc::from(vec![Node {
        id: 1,
        name: "project",
        folders: vec![
            Node {
                id: 2,
                name: "assets",
                folders: vec![Node {
                    id: 3,
                    name: "icons",
                    folders: Vec::new(),
                }],
            },
            Node {
                id: 4,
                name: "src",
                folders: Vec::new(),
            },
        ],
    }])
}

/// The table specimen's rows.
fn docs() -> Rc<[Doc]> {
    Rc::from(vec![
        Doc {
            name: "report.md",
            size: 18,
            kind: "Markdown",
        },
        Doc {
            name: "poster.pdf",
            size: 1240,
            kind: "Pdf",
        },
        Doc {
            name: "photo.png",
            size: 830,
            kind: "Image",
        },
        Doc {
            name: "notes.txt",
            size: 4,
            kind: "Text",
        },
    ])
}

/// The signals every section binds its specimens to.
#[derive(Clone)]
pub(crate) struct Gallery {
    /// The dark theme switch of the page's top bar.
    pub(crate) dark: RwSignal<bool>,
    /// The right-to-left direction switch of the page's top bar.
    pub(crate) rtl: RwSignal<bool>,
    /// Whether every disabled specimen is switched off.
    pub(crate) locked: RwSignal<bool>,
    /// Whether every flag-driven invalid specimen is marked rejected.
    pub(crate) rejected: RwSignal<bool>,
    /// The name in the editable name field.
    pub(crate) name: RwSignal<String>,
    /// The address the invalid input shows, seeded half typed.
    pub(crate) email: RwSignal<String>,
    /// The secret the password field masks.
    pub(crate) secret: RwSignal<String>,
    /// The notes the text area holds.
    pub(crate) notes: RwSignal<String>,
    /// The checked checkbox.
    pub(crate) daily: RwSignal<bool>,
    /// The unchecked checkbox.
    pub(crate) digest: RwSignal<bool>,
    /// The on switch.
    pub(crate) wifi: RwSignal<bool>,
    /// The off switch.
    pub(crate) bluetooth: RwSignal<bool>,
    /// The menu check item.
    pub(crate) autosave: RwSignal<bool>,
    /// The plan the vertical radio group picks.
    pub(crate) plan: RwSignal<Plan>,
    /// The drink the horizontal radio group picks.
    pub(crate) drink: RwSignal<Drink>,
    /// The drink the disabled radio group picks.
    pub(crate) taste: RwSignal<Drink>,
    /// The volume the first slider holds.
    pub(crate) volume: RwSignal<f64>,
    /// The brightness the disabled slider holds.
    pub(crate) brightness: RwSignal<f64>,
    /// The low end of the range slider.
    pub(crate) low: RwSignal<f64>,
    /// The high end of the range slider.
    pub(crate) high: RwSignal<f64>,
    /// The count the number field holds.
    pub(crate) count: RwSignal<f64>,
    /// The share the determinate progress bar shows.
    pub(crate) done: RwSignal<Option<f32>>,
    /// The brush the dropdown picks.
    pub(crate) brush: RwSignal<usize>,
    /// The city the combobox picks.
    pub(crate) city: RwSignal<Option<usize>>,
    /// The day the date field holds.
    pub(crate) day: RwSignal<Option<Date>>,
    /// The time the time field holds.
    pub(crate) hour: RwSignal<Option<Time>>,
    /// The text of the autocomplete field.
    pub(crate) tag: RwSignal<String>,
    /// The face the disabled dropdown picks.
    pub(crate) face: RwSignal<usize>,
    /// The size the invalid dropdown picks.
    pub(crate) grade: RwSignal<usize>,
    /// The color the color picker holds.
    pub(crate) tint: RwSignal<Color>,
    /// The color the disabled color picker holds.
    pub(crate) fixed: RwSignal<Color>,
    /// The pane the tabs show.
    pub(crate) pane: RwSignal<usize>,
    /// Whether the details section is folded out.
    pub(crate) details_open: RwSignal<bool>,
    /// Whether the extras section is folded out.
    pub(crate) extras_open: RwSignal<bool>,
    /// Where the split's divider sits.
    pub(crate) ratio: RwSignal<f32>,
    /// Where the vertical scroll view rests.
    pub(crate) offset: RwSignal<f32>,
    /// The offset of the list with sticky headers.
    pub(crate) sections: RwSignal<f32>,
    /// Whether the delete dialog is open.
    pub(crate) confirm_open: RwSignal<bool>,
    /// Whether the command palette is open.
    pub(crate) palette_open: RwSignal<bool>,
    /// The ids of the commands the palette ran last.
    pub(crate) recent: RwSignal<Vec<String>>,
    /// The picture the image specimens show.
    pub(crate) picture: RwSignal<Option<Image>>,
    /// The toast stack the buttons report into.
    pub(crate) toasts: Toasts,
}

impl Gallery {
    /// Creates the gallery's signals, seeded so every state specimen shows
    /// its state at once.
    pub(crate) fn new() -> Self {
        Self {
            dark: RwSignal::new(false),
            rtl: RwSignal::new(false),
            locked: RwSignal::new(true),
            rejected: RwSignal::new(true),
            name: RwSignal::new(String::from("Ada Lovelace")),
            email: RwSignal::new(String::from("ada@")),
            secret: RwSignal::new(String::from("s3cret words")),
            notes: RwSignal::new(String::from("Line one\nLine two\nLine three")),
            daily: RwSignal::new(true),
            digest: RwSignal::new(false),
            wifi: RwSignal::new(true),
            bluetooth: RwSignal::new(false),
            autosave: RwSignal::new(true),
            plan: RwSignal::new(Plan::Team),
            drink: RwSignal::new(Drink::Coffee),
            taste: RwSignal::new(Drink::Tea),
            volume: RwSignal::new(40.0),
            brightness: RwSignal::new(70.0),
            low: RwSignal::new(20.0),
            high: RwSignal::new(80.0),
            count: RwSignal::new(12.0),
            done: RwSignal::new(Some(0.45)),
            brush: RwSignal::new(1),
            city: RwSignal::new(Some(1)),
            day: RwSignal::new(Date::new(2026, 3, 9)),
            hour: RwSignal::new(Time::new(14, 30)),
            tag: RwSignal::new(String::new()),
            palette_open: RwSignal::new(false),
            recent: RwSignal::new(vec![String::from("file.save")]),
            face: RwSignal::new(0),
            grade: RwSignal::new(2),
            tint: RwSignal::new(Color::rgb(230, 150, 60)),
            fixed: RwSignal::new(Color::rgb(94, 132, 214)),
            pane: RwSignal::new(1),
            details_open: RwSignal::new(true),
            extras_open: RwSignal::new(false),
            ratio: RwSignal::new(0.4),
            offset: RwSignal::new(0.0),
            sections: RwSignal::new(44.0),
            confirm_open: RwSignal::new(false),
            picture: RwSignal::new(Some(sample_image())),
            toasts: Toasts::new(),
        }
    }
}

/// Whether the address holds a name, one at sign and a host.
fn complete_address(email: RwSignal<String>) -> impl Fn() -> bool {
    move || {
        email.with(|text| {
            text.split_once('@').is_some_and(|(name, host)| {
                !name.is_empty() && !host.is_empty() && !host.contains('@')
            })
        })
    }
}

/// The error an address carries while it is neither empty nor complete.
fn address_error(email: RwSignal<String>) -> impl Fn() -> String {
    let complete = complete_address(email.clone());
    move || {
        email.with(|text| {
            if text.is_empty() || complete() {
                String::new()
            } else {
                String::from("Enter a full address")
            }
        })
    }
}

/// The spans of the rich text specimen.
fn spans() -> Rc<[Span]> {
    vec![
        Span::new("A ", SpanStyle::default()),
        Span::new(
            "bold",
            SpanStyle {
                weight: Some(FontWeight::BOLD),
                ..SpanStyle::default()
            },
        ),
        Span::new(", an ", SpanStyle::default()),
        Span::new(
            "italic",
            SpanStyle {
                italic: true,
                ..SpanStyle::default()
            },
        ),
        Span::new(", a ", SpanStyle::default()),
        Span::new(
            "monospace",
            SpanStyle {
                monospace: true,
                ..SpanStyle::default()
            },
        ),
        Span::new(" span, a ", SpanStyle::default()),
        Span::new(
            "link",
            SpanStyle {
                link: Some(Rc::new(|| {})),
                ..SpanStyle::default()
            },
        ),
        Span::new(", and a ", SpanStyle::default()),
        Span::new(
            "colored",
            SpanStyle {
                color: Some(ColorValue::from(ColorToken::ACCENT)),
                ..SpanStyle::default()
            },
        ),
        Span::new(" span.", SpanStyle::default()),
    ]
    .into()
}

/// A card with a title and one group of specimens.
fn card(title: &str, body: impl IntoElement) -> Element<Panel> {
    panel().width(pct(100.0)).child(
        column()
            .width(pct(100.0))
            .padding(px(18.0))
            .gap(Size {
                width: 0.0,
                height: 12.0,
            })
            .child(label(title).font_size(16.0).font_weight(600))
            .child(body),
    )
}

/// A caption above one kind of specimen.
fn group(caption: &str, body: impl IntoElement) -> Element<Panel> {
    panel().child(
        column()
            .width(pct(100.0))
            .gap(Size {
                width: 0.0,
                height: 6.0,
            })
            .child(
                label(caption)
                    .font_size(12.0)
                    .font_weight(600)
                    .text_color(ColorToken::TEXT_MUTED),
            )
            .child(body),
    )
}

/// A row of controls with room between them.
fn spread(children: impl IntoIterator<Item = impl IntoElement>) -> Element<Panel> {
    row()
        .gap(Size {
            width: 24.0,
            height: 0.0,
        })
        .align_items(Align::Start)
        .children(children)
}

/// A filled box for the layout specimens.
fn chip(text: &str) -> Element<Panel> {
    panel()
        .padding(px(8.0))
        .background(ColorToken::SURFACE_SELECTED)
        .corner_radius(RadiusToken::SMALL)
        .child(label(text))
}

/// A closure that reads `signal`, for a builder that binds a flag.
fn when(signal: RwSignal<bool>) -> impl Fn() -> bool {
    move || signal.get()
}

/// A one-line field with the box, padding and border a field shows, and
/// the focus ring while it holds the keyboard focus.
fn dressed_input(value: RwSignal<String>) -> Element<TextInput> {
    dressed(text_input(value))
}

/// Gives a one-line field the look of [`dressed_input`].
fn dressed(input: Element<TextInput>) -> Element<TextInput> {
    input
        .height(px(32.0))
        .padding_xy(Size {
            width: 8.0,
            height: 6.0,
        })
        .border(1.0)
        .border_color(ColorToken::BORDER)
        .focused(|patch| patch.border(2.0).border_color(ColorToken::FOCUS_RING))
}

/// A multiline field with the same box as the one-line fields.
fn dressed_area(value: RwSignal<String>) -> Element<TextArea> {
    text_area(value)
        .padding_xy(Size {
            width: 8.0,
            height: 6.0,
        })
        .border(1.0)
        .border_color(ColorToken::BORDER)
        .focused(|patch| patch.border(2.0).border_color(ColorToken::FOCUS_RING))
}

/// A column of groups of specimens.
fn stack_of(groups: impl IntoIterator<Item = impl IntoElement>) -> Element<Panel> {
    column()
        .gap(Size {
            width: 0.0,
            height: 16.0,
        })
        .children(groups)
}

/// One path without its start, its middle and its end.
pub(crate) fn truncated_specimen() -> Element<Panel> {
    let cuts = [Truncate::Start, Truncate::Middle, Truncate::End];
    spread(cuts.map(|cut| {
        label("/home/ada/projects/orbit/notes.md")
            .truncate(cut)
            .width(px(150.0))
    }))
}

/// The labels, rich text and field specimens.
pub(crate) fn text_section(g: &Gallery) -> Element<Panel> {
    let invalid_input = RwSignal::new(String::from("ada@"));
    let disabled_input = RwSignal::new(String::from("Ada Lovelace"));
    card(
        "Text",
        stack_of([
            group(
                "Labels",
                spread([
                    label("Heading").font_size(18.0).font_weight(600),
                    label("A muted caption").text_color(ColorToken::TEXT_MUTED),
                    label("Plain text"),
                ]),
            ),
            group("Truncated labels", truncated_specimen()),
            group("Rich text", rich_text(spans())),
            group(
                "Inputs",
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 10.0,
                    })
                    .child(
                        field(
                            "Name",
                            dressed_input(g.name.clone()).placeholder("Full name"),
                        )
                        .hint("How the gallery greets you"),
                    )
                    .child(
                        field("Email", dressed_input(g.email.clone()))
                            .error(address_error(g.email.clone())),
                    )
                    .child(
                        dressed_input(invalid_input.clone())
                            .invalid(move || !complete_address(invalid_input.clone())())
                            .accessible_label("Invalid address"),
                    )
                    .child(
                        dressed_input(disabled_input)
                            .disabled(when(g.locked.clone()))
                            .disabled_style(|patch| patch.opacity(0.5))
                            .placeholder("Locked while the gallery is locked"),
                    )
                    .child(dressed_input(g.secret.clone()).password(true))
                    .child(
                        dressed_area(g.notes.clone())
                            .placeholder("Notes")
                            .height(px(72.0)),
                    ),
            ),
        ]),
    )
}

/// The gallery's outlined button, with room for a keyboard focus ring.
fn gallery_button(text: &str) -> Element<Panel> {
    button(text)
        .padding_xy(Size::new(16.0, 8.0))
        .min_height(px(36.0))
        .justify_content(Justify::Center)
        .align_items(Align::Center)
        .border_color(ColorToken::BORDER)
}

/// The button and link specimens.
pub(crate) fn buttons_section(g: &Gallery) -> Element<Panel> {
    card(
        "Buttons and links",
        stack_of([
            group(
                "Buttons",
                spread([
                    gallery_button("Save"),
                    gallery_button("Publish")
                        .primary()
                        .border_color(ColorToken::ACCENT),
                    gallery_button("Disabled")
                        .disabled(when(g.locked.clone()))
                        .disabled_style(|patch| patch.opacity(0.5))
                        .accessible_label("Disabled button"),
                    gallery_button("Rejected")
                        .invalid(when(g.rejected.clone()))
                        .invalid_style(|patch| patch.border_color(ColorToken::ERROR))
                        .accessible_label("Invalid button"),
                ]),
            ),
            group(
                "Links",
                spread([
                    hyperlink("Read the guide", || {})
                        .destination("https://smudge.example/guide/widgets/links.html"),
                    hyperlink("Unreachable", || {})
                        .disabled(when(g.locked.clone()))
                        .disabled_style(|patch| patch.opacity(0.5))
                        .accessible_label("Disabled link"),
                ]),
            ),
        ]),
    )
}

/// The checkbox, switch and radio specimens.
pub(crate) fn toggles_section(g: &Gallery) -> Element<Panel> {
    card(
        "Toggles",
        stack_of([
            group(
                "Checkboxes",
                spread([
                    checkbox("Daily digest", g.daily.clone()),
                    checkbox("Weekly digest", g.digest.clone()),
                    checkbox("Locked off", RwSignal::new(false))
                        .disabled(when(g.locked.clone()))
                        .accessible_label("Disabled unchecked box"),
                    checkbox("Locked on", RwSignal::new(true))
                        .disabled(when(g.locked.clone()))
                        .accessible_label("Disabled checked box"),
                    checkbox("Rejected", RwSignal::new(true))
                        .invalid(when(g.rejected.clone()))
                        .invalid_style(|patch| patch.border_color(ColorToken::ERROR))
                        .accessible_label("Invalid checkbox"),
                ]),
            ),
            group(
                "Switches",
                spread([
                    switch("Bluetooth", g.bluetooth.clone()),
                    switch("Wi-Fi", g.wifi.clone()),
                    switch("Locked hotspot", RwSignal::new(true))
                        .disabled(when(g.locked.clone()))
                        .accessible_label("Disabled switch"),
                    switch("Rejected firewall", RwSignal::new(false))
                        .invalid(when(g.rejected.clone()))
                        .invalid_style(|patch| patch.border_color(ColorToken::ERROR))
                        .accessible_label("Invalid switch"),
                ]),
            ),
            group(
                "Radio groups",
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 10.0,
                    })
                    .child(
                        radio_group(g.plan.clone())
                            .option(Plan::Free, "Free")
                            .option(Plan::Team, "Team")
                            .option_disabled(Plan::Studio, "Studio", when(g.locked.clone()))
                            .accessible_label("Plans"),
                    )
                    .child(
                        radio_group(g.drink.clone())
                            .horizontal()
                            .option(Drink::Tea, "Tea")
                            .option(Drink::Coffee, "Coffee")
                            .accessible_label("Drinks"),
                    )
                    .child(
                        radio_group(g.taste.clone())
                            .option_disabled(Drink::Tea, "Tea", when(g.locked.clone()))
                            .option_disabled(Drink::Coffee, "Coffee", when(g.locked.clone()))
                            .accessible_label("Drinks of the locked group"),
                    ),
            ),
        ]),
    )
}

/// The slider, range slider, number field, progress and spinner specimens.
pub(crate) fn values_section(g: &Gallery) -> Element<Panel> {
    let shown = g.volume.clone();
    let span = (g.low.clone(), g.high.clone());
    let counted = g.count.clone();
    let dimmed = g.brightness.clone();
    let done = g.done.clone();
    card(
        "Values",
        stack_of([
            group(
                "Sliders",
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 10.0,
                    })
                    .child(
                        row()
                            .gap(Size {
                                width: 12.0,
                                height: 0.0,
                            })
                            .align_items(Align::Center)
                            .child(
                                slider(g.volume.clone(), 0.0..=100.0, 1.0)
                                    .accessible_label("Volume")
                                    .width(px(220.0)),
                            )
                            .child(label(move || format!("{}%", shown.get().round() as u32))),
                    )
                    .child(
                        slider(dimmed, 0.0..=100.0, 1.0)
                            .disabled(when(g.locked.clone()))
                            .accessible_label("Brightness")
                            .width(px(220.0)),
                    ),
            ),
            group("Range slider", {
                let (low, high) = (span.0.clone(), span.1.clone());
                row()
                    .gap(Size {
                        width: 12.0,
                        height: 0.0,
                    })
                    .align_items(Align::Center)
                    .child(
                        panel().width(px(220.0)).child(
                            range_slider(g.low.clone(), g.high.clone(), 0.0..=100.0)
                                .step(5.0)
                                .accessible_labels(
                                    move || format!("Low {}", low.get()),
                                    move || format!("High {}", high.get()),
                                ),
                        ),
                    )
                    .child(label({
                        let (low, high) = (span.0.clone(), span.1.clone());
                        move || format!("{} to {}", low.get(), high.get())
                    }))
            }),
            group(
                "Number field",
                row()
                    .gap(Size {
                        width: 12.0,
                        height: 0.0,
                    })
                    .align_items(Align::Center)
                    .child(panel().width(px(140.0)).child(number_field(
                        "Count",
                        g.count.clone(),
                        0.0..=99.0,
                        1.0,
                    )))
                    .child(label(move || format!("Wanted {}", counted.get()))),
            ),
            group(
                "Progress",
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 10.0,
                    })
                    .child(progress(move || done.get()).width(pct(100.0)))
                    .child(progress(None::<f32>).width(pct(100.0)))
                    .child(
                        progress(0.8)
                            .disabled(when(g.locked.clone()))
                            .accessible_label("Disabled progress")
                            .width(pct(100.0)),
                    ),
            ),
            group(
                "Spinner",
                spread([spinner().into_any(), label("Working").into_any()]),
            ),
        ]),
    )
}

/// The dropdown and color picker specimens.
pub(crate) fn choosers_section(g: &Gallery) -> Element<Panel> {
    let held = g.tint.clone();
    card(
        "Choosers",
        stack_of([
            group(
                "Dropdowns",
                spread([
                    dropdown_specimen(g),
                    dropdown(
                        || vec![String::from("Serif"), String::from("Mono")],
                        g.face.clone(),
                    )
                    .disabled(when(g.locked.clone()))
                    .accessible_label("Locked face"),
                    dropdown(
                        || ["S", "M", "L", "XL"].map(String::from).to_vec(),
                        g.grade.clone(),
                    )
                    .invalid(when(g.rejected.clone()))
                    .invalid_style(|patch| patch.border_color(ColorToken::ERROR))
                    .accessible_label("Rejected size"),
                ]),
            ),
            group(
                "Fields that filter",
                spread([
                    combobox_specimen(g).into_any(),
                    dressed(autocomplete(
                        || ["draft", "done", "later"].map(String::from).to_vec(),
                        g.tag.clone(),
                    ))
                    .width(px(160.0))
                    .placeholder("Tag")
                    .accessible_label("Tag")
                    .into_any(),
                ]),
            ),
            group(
                "Dates and times",
                spread([
                    date_specimen(g).into_any(),
                    time_field(g.hour.clone())
                        .width(px(160.0))
                        .accessible_label("Time")
                        .into_any(),
                ]),
            ),
            group(
                "Color pickers",
                spread([
                    color_specimen(g).into_any(),
                    color_picker(g.fixed.clone())
                        .disabled(when(g.locked.clone()))
                        .accessible_label("Locked color")
                        .into_any(),
                    label(move || {
                        let held = held.get();
                        format!("#{:02X}{:02X}{:02X}", held.r, held.g, held.b)
                    })
                    .into_any(),
                ]),
            ),
        ]),
    )
}

/// The dropdown specimen, which opens its list on a press.
pub(crate) fn dropdown_specimen(g: &Gallery) -> Element<Panel> {
    dropdown(
        || ["Round", "Square", "Spray"].map(String::from).to_vec(),
        g.brush.clone(),
    )
    .accessible_label("Brush")
}

/// The combobox specimen, which opens its list on a press.
pub(crate) fn combobox_specimen(g: &Gallery) -> Element<Panel> {
    panel().child(
        combobox(
            || {
                ["Kathmandu", "Lisbon", "Osaka", "Oslo", "San Francisco"]
                    .map(String::from)
                    .to_vec()
            },
            g.city.clone(),
        )
        .placeholder("City")
        .accessible_label("City")
        .width(px(200.0)),
    )
}

/// The date field specimen, which opens its calendar on a press on its button.
/// Its today is a fixed day, so that the pictures of the gallery stay the same.
pub(crate) fn date_specimen(g: &Gallery) -> Element<Panel> {
    panel().child(
        date_field(g.day.clone())
            .today(|| Date::new(2026, 3, 12))
            .accessible_label("Date")
            .width(px(200.0)),
    )
}

/// The color picker specimen.
pub(crate) fn color_specimen(g: &Gallery) -> Element<Panel> {
    color_picker(g.tint.clone()).accessible_label("Brush color")
}

/// The tooltip, menu, dialog, toast and context menu specimens.
pub(crate) fn overlays_section(g: &Gallery) -> Element<Panel> {
    card(
        "Overlays",
        stack_of([
            group("Tooltips", spread([tooltip_specimen(g)])),
            group(
                "Menus",
                spread([menu_specimen(g), checked_menu_specimen(g)]),
            ),
            group("Dialog", spread([dialog_specimen(g)])),
            group("Command palette", spread([palette_specimen(g)])),
            group(
                "Context menu",
                panel()
                    .padding(px(12.0))
                    .background(ColorToken::SURFACE_SELECTED)
                    .corner_radius(RadiusToken::SMALL)
                    .border(2.0)
                    .border_color(Color::TRANSPARENT)
                    .focused(|patch| patch.border_color(ColorToken::FOCUS_RING))
                    .focusable()
                    .child(
                        column()
                            .gap(Size {
                                width: 0.0,
                                height: 4.0,
                            })
                            .child(label("Right click this card"))
                            .child(
                                label("Menu key or Shift+F10 opens it here too")
                                    .text_color(ColorToken::TEXT_MUTED),
                            ),
                    )
                    .context_menu({
                        let name = g.name.clone();
                        move || {
                            let (copied, pasted) = (name.clone(), name.clone());
                            vec![
                                menu_item("Copy the name", move || {
                                    clipboard::with(|slot| slot.set(copied.get()));
                                }),
                                menu_item("Paste as the name", move || {
                                    let pasted = pasted.clone();
                                    clipboard::read(move |text| {
                                        if let Some(text) = text {
                                            pasted.set(text);
                                        }
                                    });
                                }),
                            ]
                        }
                    }),
            ),
            group(
                "Toasts",
                spread([
                    gallery_button("Report a save").on_press({
                        let toasts = g.toasts.clone();
                        move || toasts.show_kind(ToastKind::Success, "Changes saved")
                    }),
                    gallery_button("Report a failure").on_press({
                        let toasts = g.toasts.clone();
                        move || toasts.show_kind(ToastKind::Error, "The save failed")
                    }),
                ]),
            ),
        ])
        .child(toast_host(&g.toasts)),
    )
}

/// The tooltip specimen, whose tooltip opens after the pointer rests on it.
pub(crate) fn tooltip_specimen(_g: &Gallery) -> Element<Panel> {
    gallery_button("Rest here")
        .tooltip_text("The gallery rests a tooltip on this button")
        .accessible_description("The gallery rests a tooltip on this button")
}

/// The menu specimen, whose list opens below its trigger.
pub(crate) fn menu_specimen(g: &Gallery) -> Element<Panel> {
    let locked = g.locked.clone();
    menu("Actions", move || {
        let locked = locked.clone();
        vec![
            menu_item("New file", || {}).shortcut("Ctrl+N"),
            menu_item("Rename", || {}),
            menu_separator(),
            menu_item("Delete", || {}).disabled(when(locked.clone())),
            submenu("Move to", || {
                vec![menu_item("Archive", || {}), menu_item("Trash", || {})]
            }),
        ]
    })
}

/// A second menu specimen with a check item on a live signal.
pub(crate) fn checked_menu_specimen(g: &Gallery) -> Element<Panel> {
    let autosave = g.autosave.clone();
    menu("View", move || {
        let autosave = autosave.clone();
        vec![
            menu_check_item("Autosave", autosave),
            menu_item("Zoom to fit", || {}),
        ]
    })
}

/// The command palette specimen: a trigger and the palette it opens.
pub(crate) fn palette_specimen(g: &Gallery) -> Element<Panel> {
    let (open, shown) = (g.palette_open.clone(), g.palette_open.clone());
    let (toasts, recent) = (g.toasts.clone(), g.recent.clone());
    let entry = move |id: &str, title: &'static str| {
        let toasts = toasts.clone();
        command(id, title, move || {
            toasts.show(title);
        })
    };
    let commands: Rc<[Command]> = Rc::from([
        entry("file.new", "New file")
            .section("File")
            .shortcut("Ctrl+N"),
        entry("file.open", "Open file")
            .section("File")
            .shortcut("Ctrl+O"),
        entry("file.save", "Save")
            .section("File")
            .detail("Write the file to disk")
            .shortcut("Ctrl+S"),
        entry("view.zoom", "Zoom in").section("View"),
        entry("view.full", "Full screen").section("View"),
        entry("view.theme", "Change the theme")
            .section("View")
            .keywords("dark light"),
    ]);
    panel()
        .child(gallery_button("Run a command").on_press(move || open.set(true)))
        .child(modal(shown.clone(), move || {
            let (commands, close) = (Rc::clone(&commands), shown.clone());
            command_palette(RwSignal::new(String::new()), move || Rc::clone(&commands))
                .placeholder("Run a command")
                .recent("Recent", recent.clone())
                .on_run(move |_| close.set(false))
        }))
}

/// The dialog specimen: a trigger and the modal it opens.
pub(crate) fn dialog_specimen(g: &Gallery) -> Element<Panel> {
    let open = g.confirm_open.clone();
    let content_open = g.confirm_open.clone();
    let cancel = g.confirm_open.clone();
    let delete = g.confirm_open.clone();
    panel().child(
        column()
            .gap(Size {
                width: 0.0,
                height: 8.0,
            })
            .child(gallery_button("Delete the draft").on_press(move || open.set(true)))
            .child(modal(content_open, move || {
                let cancel = cancel.clone();
                let delete = delete.clone();
                column()
                    .padding(px(16.0))
                    .gap(Size {
                        width: 0.0,
                        height: 10.0,
                    })
                    .background(ColorToken::SURFACE)
                    .border(1.0)
                    .border_color(ColorToken::BORDER)
                    .corner_radius(RadiusToken::LARGE)
                    .accessible_label("Delete the draft?")
                    .child(label("Delete the draft? This cannot be undone."))
                    .child(
                        row()
                            .gap(Size {
                                width: 8.0,
                                height: 0.0,
                            })
                            .child(gallery_button("Cancel").on_press(move || cancel.set(false)))
                            .child(
                                gallery_button("Delete")
                                    .primary()
                                    .border_color(ColorToken::ACCENT)
                                    .on_press(move || delete.set(false)),
                            ),
                    )
            })),
    )
}

/// The virtual list, tree, table, collapsible and tab specimens.
pub(crate) fn lists_section(g: &Gallery) -> Element<Panel> {
    let tree = tree_view(
        tree_roots,
        |node| Rc::from(node.folders.as_slice()),
        |node| node.id,
        24.0,
        |node, depth| label(format!("{}{}", "  ".repeat(depth), node.name)),
    )
    .width(pct(100.0))
    .height(px(140.0));
    tree.expanded().update(|open| {
        open.insert(1);
        open.insert(2);
    });
    tree.selected().set(Some(2));

    let table = table(
        [
            Column::new("Name", 150.0, 80.0, Align::Start, true),
            Column::new("Size", 80.0, 56.0, Align::End, true),
            Column::new("Kind", 90.0, 60.0, Align::Start, false),
        ],
        docs,
        |doc| doc.name,
        |doc, column_index| match column_index {
            1 => label(format!("{} kB", doc.size)),
            2 => label(doc.kind),
            _ => label(doc.name).max_lines(Some(1)),
        },
    )
    .width(pct(100.0))
    .height(px(150.0));
    table.selection().update(|picked| {
        picked.insert("report.md");
    });

    card(
        "Lists and data views",
        stack_of([
            group(
                "Virtual list",
                panel().border(1.0).border_color(ColorToken::BORDER).child(
                    virtual_list(|| 200, 24.0, move |row| label(format!("Row {row}")))
                        .width(pct(100.0))
                        .height(px(132.0)),
                ),
            ),
            group(
                "Tree",
                panel()
                    .border(1.0)
                    .border_color(ColorToken::BORDER)
                    .child(tree),
            ),
            group(
                "Table",
                panel()
                    .border(1.0)
                    .border_color(ColorToken::BORDER)
                    .child(table),
            ),
            group(
                "Sections",
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 8.0,
                    })
                    .child(
                        collapsible(g.details_open.clone(), label("Details"), || {
                            grid([Track::Px(72.0), Track::Fr(1.0)])
                                .gap(Size {
                                    width: 8.0,
                                    height: 6.0,
                                })
                                .align_items(Align::Start)
                                .child(label("Folder"))
                                .child(label("project"))
                                .child(label("Files"))
                                .child(label("4"))
                        })
                        .width(pct(100.0)),
                    )
                    .child(
                        collapsible(g.extras_open.clone(), label("Extras"), || {
                            label(String::from("Folded away while the gallery opens"))
                        })
                        .width(pct(100.0)),
                    ),
            ),
            group("Sticky headers", sticky_specimen(g)),
            group(
                "Tabs",
                panel().height(px(64.0)).child(
                    tabs(g.pane.clone())
                        .tab("One", || label("The first pane"))
                        .tab("Two", || label("The second pane"))
                        .tab("Three", || label("The third pane")),
                ),
            ),
            group(
                "Vertical tabs",
                panel().height(px(112.0)).child(
                    tabs(g.pane.clone())
                        .vertical()
                        .tab("General", || label("The general settings"))
                        .tab("Network", || label("The network settings"))
                        .tab("Keyboard", || label("The keyboard settings")),
                ),
            ),
        ]),
    )
}

/// Sections whose headers stay at the top of the list while it scrolls.
pub(crate) fn sticky_specimen(g: &Gallery) -> Element<Panel> {
    let sections = [
        (
            "Drafts",
            ["Letter to Ada", "Shopping", "Ideas for the trip"],
        ),
        ("Sent", ["Invoice 12", "Photos", "The new address"]),
        ("Archive", ["Lease", "Old notes", "Recipes"]),
    ];
    let sections = sections.map(|(name, items)| {
        let line = |text: &str| label(text).padding_xy(Size::new(10.0, 5.0));
        let header = panel()
            .background(ColorToken::SURFACE_SELECTED)
            .sticky(Edge::Top)
            .child(line(name).font_weight(600));
        column().child(header).children(items.map(line))
    });
    column().border(1.0).border_color(ColorToken::BORDER).child(
        scroll(column().children(sections))
            .offset(g.sections.clone())
            .height(px(110.0))
            .accessible_label("Letters"),
    )
}

/// The row, column, wrap, grid, split and scroll specimens.
pub(crate) fn layout_section(g: &Gallery) -> Element<Panel> {
    let long_line = "A single line long enough to need the horizontal scrollbar of its scroll view, whatever the width it is given.";
    card(
        "Layout",
        stack_of([
            group(
                "Row and column",
                spread([
                    row()
                        .gap(Size {
                            width: 8.0,
                            height: 0.0,
                        })
                        .children([chip("A"), chip("B"), chip("C")]),
                    column()
                        .gap(Size {
                            width: 0.0,
                            height: 8.0,
                        })
                        .children([chip("Top"), chip("Bottom")]),
                ]),
            ),
            group(
                "Wrap",
                row()
                    .wrap(true)
                    .width(px(300.0))
                    .gap(Size {
                        width: 8.0,
                        height: 8.0,
                    })
                    .children([
                        chip("One"),
                        chip("Two"),
                        chip("Three"),
                        chip("Four"),
                        chip("Five"),
                    ]),
            ),
            group(
                "Grid",
                grid([Track::Px(90.0), Track::Fr(1.0), Track::Fr(1.0)])
                    .width(pct(100.0))
                    .gap(Size {
                        width: 8.0,
                        height: 8.0,
                    })
                    .children([
                        chip("Fixed"),
                        chip("Grow"),
                        chip("Grow"),
                        chip("Narrow"),
                        chip("Wide"),
                        chip("Cells"),
                    ]),
            ),
            group(
                "Split",
                split(
                    Direction::Row,
                    panel()
                        .padding(px(8.0))
                        .background(ColorToken::SURFACE_SELECTED)
                        .child(label("First")),
                    panel()
                        .padding(px(8.0))
                        .background(ColorToken::SURFACE_SELECTED)
                        .child(label("Second")),
                )
                .ratio(g.ratio.clone())
                .min_first(80.0)
                .min_second(80.0)
                .width(pct(100.0))
                .height(px(72.0)),
            ),
            group(
                "Scroll",
                spread([
                    scroll(
                        column()
                            .gap(Size {
                                width: 0.0,
                                height: 6.0,
                            })
                            .children((0..8).map(|item| chip(&format!("Item {item}")))),
                    )
                    .height(px(96.0))
                    .width(px(180.0))
                    .offset(g.offset.clone())
                    .accessible_label("Vertical scroll"),
                    scroll(label(long_line))
                        .axis(ScrollAxis::Horizontal)
                        .height(px(44.0))
                        .width(px(300.0)),
                    scroll(
                        row()
                            .gap(Size {
                                width: 8.0,
                                height: 8.0,
                            })
                            .children((0..6).map(|item| chip(&format!("Cell {item}")))),
                    )
                    .axis(ScrollAxis::Both)
                    .height(px(96.0))
                    .width(px(300.0)),
                ]),
            ),
        ]),
    )
}

/// Every kind of chart, each with a crosshair for pointer and keyboard.
pub(crate) fn charts_section(_g: &Gallery) -> Element<Panel> {
    let months = || Axis::new().labels(["April", "May", "June", "July", "August"]);
    let sales = || {
        vec![
            Series::new("Online", [12.0, 19.0, 15.0, 22.0, 27.0]),
            Series::new("In shops", [8.0, 7.0, 11.0, 6.0, 9.0]),
        ]
    };
    let trees = || {
        let points = |up: f64| (1..12).map(f64::from).map(move |x| (x, up + x.sqrt()));
        vec![
            Series::points("Oak", points(1.0)),
            Series::points("Birch", points(2.5)),
        ]
    };
    let shares = || {
        vec![
            Series::new("Rent", [900.0]),
            Series::new("Food", [420.0]),
            Series::new("Travel", [310.0]),
        ]
    };
    let sized = |width: f32, chart: Element<Chart>| chart.width(px(width)).height(px(180.0));
    card(
        "Charts",
        stack_of([
            group(
                "Over time",
                spread([
                    sized(
                        230.0,
                        chart(sales)
                            .x_axis(months())
                            .accessible_label("Sales as lines"),
                    ),
                    sized(
                        230.0,
                        chart(sales)
                            .kind(ChartKind::Area)
                            .x_axis(months())
                            .accessible_label("Sales as areas"),
                    ),
                ]),
            ),
            group(
                "Side by side",
                spread([
                    sized(
                        155.0,
                        chart(sales)
                            .kind(ChartKind::Bar)
                            .x_axis(months())
                            .accessible_label("Sales as bars"),
                    ),
                    sized(
                        155.0,
                        chart(trees)
                            .kind(ChartKind::Scatter)
                            .x_axis(Axis::new().title("Age"))
                            .y_axis(
                                Axis::new()
                                    .format(|value| ((value * 10.0).round() / 10.0).to_string()),
                            )
                            .accessible_label("Trees"),
                    ),
                    sized(
                        155.0,
                        chart(shares)
                            .kind(ChartKind::Pie)
                            .accessible_label("Spending"),
                    ),
                ]),
            ),
            group("Live", live_specimen()),
        ]),
    )
}

/// A live chart of a pulse that lost its signal for a moment.
fn live_specimen() -> Element<Panel> {
    let pulse = LiveSeries::new(240);
    for sample in 0..240_u16 {
        let beat = f32::from(sample % 40);
        let value = match sample {
            130..150 => None,
            _ if beat < 8.0 => Some(70.0 + 6.0 * (4.0 - (beat - 4.0).abs())),
            _ => Some(70.0),
        };
        pulse.push(value);
    }
    column().child(live_line(&pulse).accessible_label("Pulse").height(px(80.0)))
}

/// Gradients, transforms and filters, which change how a node is drawn and
/// not how it is laid out.
pub(crate) fn effects_section(_g: &Gallery) -> Element<Panel> {
    let sky = || {
        BoxGradient::linear(160.0)
            .with_color(ColorToken::ACCENT)
            .with_color_at(Color::rgb(120, 70, 220), pct(70.0))
            .with_color(Color::rgb(230, 90, 140))
    };
    let tile = |name: &str| {
        panel()
            .padding_xy(Size::new(16.0, 12.0))
            .corner_radius(RadiusToken::MEDIUM)
            .child(label(name).font_weight(600))
    };
    let filtered = |name: &str, filter: Filter| {
        tile(name)
            .background_gradient(sky())
            .text_color(Color::WHITE)
            .filter(filter)
    };
    card(
        "Effects",
        stack_of([
            group(
                "Gradients",
                spread([
                    tile("Linear")
                        .background_gradient(sky())
                        .text_color(Color::WHITE),
                    tile("Radial")
                        .background_gradient(
                            BoxGradient::radial()
                                .with_color(Color::rgb(230, 90, 140))
                                .with_color(Color::rgb(120, 70, 220)),
                        )
                        .text_color(Color::WHITE),
                    tile("Border").border(3.0).border_gradient(
                        BoxGradient::conic(90.0)
                            .with_color(Color::rgb(64, 176, 255))
                            .with_color(Color::rgb(128, 64, 255))
                            .with_color(Color::rgb(64, 176, 255)),
                    ),
                    column().child(
                        label("Text")
                            .font_size(28.0)
                            .font_weight(700)
                            .text_gradient(sky()),
                    ),
                ]),
            ),
            group(
                "Transforms",
                spread(
                    [
                        ("Rotated", Transform::new().rotate(-8.0)),
                        ("Scaled", Transform::new().scale(0.8)),
                        ("Skewed", Transform::new().skew(-12.0, 0.0)),
                        ("Moved", Transform::new().translate(0.0, 6.0)),
                    ]
                    .map(|(name, transform)| {
                        tile(name)
                            .border(1.0)
                            .border_color(ColorToken::BORDER)
                            .transform(transform)
                    }),
                ),
            ),
            group(
                "Filters",
                spread([
                    filtered("Blurred", Filter::new().blur(2.0)),
                    filtered("Gray", Filter::new().grayscale(1.0)),
                    filtered("Bright", Filter::new().brightness(1.4)),
                    filtered("Vivid", Filter::new().contrast(1.3).saturate(1.6)),
                ]),
            ),
            group(
                "Glass",
                panel()
                    .padding(px(16.0))
                    .background_gradient(
                        BoxGradient::linear(90.0)
                            .repeating()
                            .with_color_at(Color::rgb(64, 176, 255), px(0.0))
                            .with_color_at(Color::rgb(64, 176, 255), px(16.0))
                            .with_color_at(Color::rgb(230, 90, 140), px(16.0))
                            .with_color_at(Color::rgb(230, 90, 140), px(32.0)),
                    )
                    .child(
                        tile("Now playing")
                            .background(Color::rgba(255, 255, 255, 150))
                            .text_color(Color::BLACK)
                            .backdrop_filter(Filter::new().blur(5.0).saturate(1.4)),
                    ),
            ),
        ]),
    )
}

/// A terminal with the end of a recorded session.
#[cfg(feature = "terminal")]
pub(crate) fn terminal_section(_g: &Gallery) -> Element<Panel> {
    let io = TerminalIo::new();
    io.feed(
        b"\x1b[1;32mada@engine\x1b[m \x1b[34m~/notes\x1b[m $ ls\r\n\
          \x1b[1;34mdrafts\x1b[m  letter.md  \x1b[1;32mpublish\x1b[m\r\n\
          \x1b[1;32mada@engine\x1b[m \x1b[34m~/notes\x1b[m $ ",
    );
    card(
        "Terminal",
        column().child(terminal(io).width(pct(100.0)).height(px(96.0))),
    )
}

/// The image specimens, bound to one shared source signal.
pub(crate) fn images_section(g: &Gallery) -> Element<Panel> {
    let picture = g.picture.clone();
    card(
        "Images",
        stack_of([group(
            "Sources",
            spread([
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 4.0,
                    })
                    .child(image({
                        let picture = picture.clone();
                        move || picture.get()
                    }))
                    .child(
                        label("Natural")
                            .font_size(12.0)
                            .text_color(ColorToken::TEXT_MUTED),
                    ),
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 4.0,
                    })
                    .child(
                        image({
                            let picture = picture.clone();
                            move || picture.get()
                        })
                        .tint(ColorValue::from(ColorToken::ACCENT)),
                    )
                    .child(
                        label("Tinted")
                            .font_size(12.0)
                            .text_color(ColorToken::TEXT_MUTED),
                    ),
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 4.0,
                    })
                    .child(
                        image({
                            let picture = picture.clone();
                            move || picture.get()
                        })
                        .width(px(120.0))
                        .corner_radius(RadiusToken::MEDIUM),
                    )
                    .child(
                        label("Rounded")
                            .font_size(12.0)
                            .text_color(ColorToken::TEXT_MUTED),
                    ),
                column()
                    .gap(Size {
                        width: 0.0,
                        height: 4.0,
                    })
                    .child(
                        image(None::<Image>)
                            .width(px(96.0))
                            .height(px(64.0))
                            .border(1.0)
                            .border_color(ColorToken::BORDER)
                            .corner_radius(RadiusToken::SMALL),
                    )
                    .child(
                        label("Missing")
                            .font_size(12.0)
                            .text_color(ColorToken::TEXT_MUTED),
                    ),
            ]),
        )]),
    )
}

/// A gradient the view builds from straight-alpha pixels.
fn sample_image() -> Image {
    let (width, height) = (96_u32, 64_u32);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend([
                (x * 255 / (width - 1)) as u8,
                128,
                (y * 255 / (height - 1)) as u8,
                255,
            ]);
        }
    }
    Image::from_straight_rgba(width, height, pixels).expect("the sample buffer matches its size")
}

/// The top bar with the page's own switches.
fn top_bar(g: &Gallery, theme: Option<Element<Panel>>) -> Element<Panel> {
    panel().width(pct(100.0)).child(
        column()
            .width(pct(100.0))
            .gap(Size {
                width: 0.0,
                height: 10.0,
            })
            .child(label("Smudge gallery").font_size(20.0).font_weight(600))
            .child(
                row()
                    .wrap(true)
                    .gap(Size {
                        width: 16.0,
                        height: 8.0,
                    })
                    .align_items(Align::Center)
                    .child(theme.unwrap_or_else(|| switch("Dark theme", g.dark.clone())))
                    .child(switch("Right to left", g.rtl.clone()))
                    .child(checkbox("Lock controls", g.locked.clone()))
                    .child(checkbox("Mark invalid", g.rejected.clone())),
            )
            .child(separator()),
    )
}

/// Every section under a pinned top bar. Supply a theme picker to replace
/// the built-in color scheme switch without changing the gallery controls.
pub(crate) fn gallery_page(g: &Gallery, theme: Option<Element<Panel>>) -> Element<Panel> {
    let direction = g.rtl.clone();
    let sections = column()
        .width(pct(100.0))
        .padding(px(20.0))
        .gap(Size {
            width: 0.0,
            height: 20.0,
        })
        .child(text_section(g))
        .child(buttons_section(g))
        .child(toggles_section(g))
        .child(values_section(g))
        .child(choosers_section(g))
        .child(overlays_section(g))
        .child(lists_section(g))
        .child(layout_section(g))
        .child(charts_section(g))
        .child(effects_section(g))
        .child(images_section(g));
    #[cfg(feature = "terminal")]
    let sections = sections.child(terminal_section(g));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(ColorToken::SURFACE)
        .writing_direction(move || {
            if direction.get() {
                WritingDirection::RightToLeft
            } else {
                WritingDirection::LeftToRight
            }
        })
        .child(
            column()
                .width(pct(100.0))
                .height(pct(100.0))
                .child(top_bar(g, theme))
                .child(scroll(sections).grow(1.0)),
        )
}
