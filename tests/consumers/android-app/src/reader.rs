//! What a screen reader meets in an app: names, fields, a password, a list that
//! builds its rows as it scrolls, a dialog with a link, a long list of choices, views of Android, and a
//! handler that calls Java.

use smudge::core::semantics::Role;
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge::prelude::*;
use smudge::widgets::{checkbox, dropdown, field, virtual_list};

/// Runs the scene.
pub(crate) fn run_scene(options: WindowOptions) -> Result<(), PlatformError> {
    run(options, || {
        let open = RwSignal::new(false);
        let close = open.clone();
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .background(ColorToken::SURFACE)
            .child(controls(open.clone()))
            .child(rows())
            .child(modal(open, move || question(close.clone())))
    })
}

fn controls(open: RwSignal<bool>) -> Element<Panel> {
    let shown = RwSignal::new(false);
    let hidden = shown.clone();
    let name = RwSignal::new(String::new());
    let (named, checked) = (name.clone(), name.clone());
    let presses = RwSignal::new(0);
    let count = presses.clone();
    let asked = RwSignal::new(String::from("Nobody asked"));
    let answer = asked.clone();
    column()
        .shrink(0.0)
        .gap(px(8.0))
        .padding(px(16.0))
        .child(
            label("Account")
                .role(Role::Heading)
                .accessible_level(1_usize),
        )
        .child(
            row()
                .gap(px(8.0))
                .child(
                    panel()
                        .size(Size::new(40.0, 40.0))
                        .background(ColorToken::ACCENT)
                        .focusable()
                        .role(Role::Button)
                        .accessible_label("Settings")
                        .on_press(move || presses.update(|presses| *presses += 1)),
                )
                .child(hosted("row 1", 40.0))
                .child(hosted("pair", 220.0)),
        )
        .child(label(move || format!("Pressed {}", count.get())))
        .child(
            field(
                "Name",
                text_input(name)
                    .placeholder("First and last")
                    .max_length(30),
            )
            .error(move || {
                if checked.with(|name| name.contains('4')) {
                    String::from("A name has no digits")
                } else {
                    String::new()
                }
            }),
        )
        .child(label(move || format!("Hello {}", named.get())))
        .child(
            text_input(RwSignal::new(String::new()))
                .password(move || !hidden.get())
                .accessible_label("Password"),
        )
        .child(checkbox("Show the password", shown))
        .child(dropdown(sizes, RwSignal::new(0)).accessible_label("Size"))
        .child(button("Delete").on_press(move || open.set(true)))
        .child(button("Ask Java").on_press(move || asked.set(ask())))
        .child(label(move || answer.get()))
}

/// More choices than the screen has room for.
fn sizes() -> Vec<String> {
    let numbered = (3..=24).map(|size| format!("Size {size}"));
    let named = ["Small", "Large"].map(String::from);
    named.into_iter().chain(numbered).collect()
}

fn rows() -> Element<ScrollView> {
    virtual_list(|| 100, 48.0, |row| label(format!("Row {row}")))
        .grow(1.0)
        .accessible_label("Rows")
}

fn question(open: RwSignal<bool>) -> Element<Panel> {
    let rules = MarkdownSource::new();
    rules.push("Read [the rules](rules) first");
    column()
        .gap(px(12.0))
        .padding(px(20.0))
        .background(ColorToken::SURFACE)
        .accessible_label("Delete the account?")
        .child(label("This cannot be undone"))
        .child(markdown(&rules, MarkdownOptions::default().on_link(|_| {})))
        .child(hosted("row 2", 40.0))
        .child(button("Keep it").on_press(move || open.set(false)))
}

/// Shows a view of Android with this name and width.
#[cfg(target_os = "android")]
fn hosted(name: &str, width: f32) -> impl IntoElement + 'static {
    consumer_android_bridge::hosted::sized(name, width, 40.0)
}

#[cfg(not(target_os = "android"))]
fn hosted(name: &str, _: f32) -> impl IntoElement + 'static {
    label(String::from(name))
}

/// Calls Java from a handler, which asks for what is on the screen.
#[cfg(target_os = "android")]
fn ask() -> String {
    consumer_android_bridge::ask_for_the_screen()
}

#[cfg(not(target_os = "android"))]
fn ask() -> String {
    String::from("There is no Java")
}
