# A settings form

<p class="lead">A first real app keeps its settings in signals, lays them out as rows of named controls, rejects what does not parse before anything saves, and writes the good values out as plain data. This page builds one form from those parts.</p>

The form follows the [signals guide](/guide/signals#keeping-state-in-a-struct): one struct holds a signal per setting, and the methods on the struct validate and snapshot. The port is text until it parses, so its error is computed from the text whenever it is read:

```rust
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
```

## The rows

Each text setting is a [`field`](/guide/widgets#text-input). Its name labels the control for a screen reader, and its message line reserves room for a reason. An error replaces the hint and marks the control invalid, and a reader hears the field announced as invalid with the reason on the line under it. The settings that need no message line sit in a [grid](/guide/data-views#grid-layout), a label column beside a control column, so the rows line up:

```rust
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
```

A write to the port reruns the error closure, and the field marks the input and shows the reason in the same frame. An error closure returns the empty string while the value is acceptable, which puts the hint back and clears the invalid mark. The workspace name field here carries only a hint.

## Saving

Save stays disabled while any field rejects its value, and a press writes the plain values out as one snapshot. Nothing in the snapshot borrows the interface:

```rust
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
```

The snapshot is plain values, so writing it to a configuration file or to browser storage is the same job as saving the app state in [Remembering state between runs](/guide/rendering#remembering-state-between-runs). That guide observes a snapshot with an effect and writes it on close or on change. A toast after the save is the last section of [Dialogs and menus](/guide/recipes/dialogs-and-menus).
