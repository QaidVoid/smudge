//! Mirrors docs/guide/recipes/settings-form.md: its Rust samples, held as
//! functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;

#[derive(Clone)]
struct SavedSettings {
    workspace: String,
    port: u16,
    theme: usize,
    autosave: bool,
}

#[derive(Clone)]
struct Settings {
    workspace: RwSignal<String>,
    port: RwSignal<String>,
    theme: RwSignal<usize>,
    autosave: RwSignal<bool>,
}

impl Settings {
    fn port_error(&self) -> String {
        self.port.with(|text| {
            let parsed = text.parse::<u16>();
            if matches!(parsed, Ok(1024..=65535)) {
                String::new()
            } else {
                String::from("Choose a port from 1024 to 65535")
            }
        })
    }

    fn valid(&self) -> bool {
        !self.workspace.with(|name| name.is_empty()) && self.port_error().is_empty()
    }

    fn snapshot(&self) -> Option<SavedSettings> {
        if !self.valid() {
            return None;
        }
        Some(SavedSettings {
            workspace: self.workspace.get(),
            port: self.port.with(|text| text.parse().ok())?,
            theme: self.theme.get(),
            autosave: self.autosave.get(),
        })
    }
}

#[test]
fn the_rows() {
    use smudge::core::style::Track;
    use smudge::prelude::*;
    use smudge::widgets::{FieldExt, dropdown, switch};

    fn settings_form(settings: Settings) -> Element<Panel> {
        let check = settings.clone();
        let chosen = settings.theme.clone();
        let toggled = settings.autosave.clone();
        column()
            .gap(12.0)
            .child(
                field("Workspace name", text_input(settings.workspace.clone()))
                    .hint("Shown in the window title")
                    .width(pct(100.0)),
            )
            .child(
                field("Port", text_input(settings.port.clone()))
                    .error(move || check.port_error())
                    .width(pct(100.0)),
            )
            .child(
                grid([Track::Px(160.0), Track::Fr(1.0)])
                    .gap(Size::new(12.0, 8.0))
                    .align_items(Align::Center)
                    .child(label("Theme"))
                    .child(
                        dropdown(
                            || vec![String::from("Light"), String::from("Dark")],
                            chosen,
                        )
                        .accessible_label("Theme"),
                    ),
            )
            .child(
                grid([Track::Px(160.0), Track::Fr(1.0)])
                    .gap(Size::new(12.0, 8.0))
                    .align_items(Align::Center)
                    .child(label("Autosave"))
                    .child(switch("Autosave", toggled)),
            )
    }
}

#[test]
fn saving_writes_a_snapshot() {
    use smudge::prelude::*;

    let saved = RwSignal::new(None::<SavedSettings>);
    let settings = Settings {
        workspace: RwSignal::new(String::from("Playground")),
        port: RwSignal::new(String::from("8080")),
        theme: RwSignal::new(0_usize),
        autosave: RwSignal::new(true),
    };

    let check = settings.clone();
    let apply = settings.clone();
    let (write, shown) = (saved.clone(), saved.clone());
    let actions = row()
        .gap(12.0)
        .align_items(Align::Center)
        .child(
            button("Save")
                .primary()
                .disabled(move || !check.valid())
                .on_press(move || write.set(apply.snapshot())),
        )
        .child(label(move || match shown.get() {
            Some(_) => String::from("Settings saved"),
            None => String::from("Nothing saved yet"),
        }));

    settings.workspace.set(String::new());
    assert!(!settings.valid(), "the empty workspace name rejects the form");
    settings.workspace.set(String::from("Playground"));
    assert!(settings.valid(), "the filled form accepts");
    let snapshot = settings.snapshot();
    assert_eq!(
        snapshot.map(|saved| saved.port),
        Some(8080),
        "the snapshot carries the parsed port"
    );
    settings.port.set(String::new());
    assert!(!settings.valid(), "an empty port rejects the form");
    assert!(settings.snapshot().is_none());
    settings.port.set(String::from("80"));
    assert!(!settings.valid(), "a port below the range rejects the form");
}
