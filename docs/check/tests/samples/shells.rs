//! Mirrors docs/guide/shells.md: its Rust samples, held as functions.
#![allow(dead_code)]
#![allow(unused_variables)]

use std::collections::HashMap;
use std::time::Duration;

use smudge::commands::{self, ExclusiveZone, LayerAttributes, OutputId, WindowHandle};
use smudge::core::style::Edges;
use smudge::core::timer;
use smudge::prelude::*;
use smudge::window::{RunUntil, WindowOptions, run_with};

fn main() -> Result<(), PlatformError> {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
    run_with(options, strips, |_| {})
}

fn strips() -> Element<Panel> {
    let mut strips: HashMap<OutputId, WindowHandle> = HashMap::new();
    let (retries, mut tried) = (RwSignal::new(0), 0);
    RenderEffect::new(move || {
        let retry = retries.get() != tried;
        tried = retries.get();
        let outputs: Vec<OutputId> = commands::outputs().iter().map(|one| one.id).collect();
        strips.retain(|output, strip| {
            let stays = outputs.contains(output) && !(retry && strip.state().is_over());
            if !stays {
                strip.close();
            }
            stays
        });
        for output in outputs {
            strips.entry(output).or_insert_with(|| open_strip(output));
        }
        if strips.values().any(|strip| strip.state().is_over()) {
            let retries = retries.clone();
            timer::after(Duration::from_secs(1), move || retries.set(tried + 1));
        }
    });
    panel()
}

fn open_strip(output: OutputId) -> WindowHandle {
    let layer = LayerAttributes::new()
        .anchor(Edges { bottom: false, ..Edges::all(true) })
        .exclusive_zone(ExclusiveZone::Auto)
        .namespace("my-strip");
    let attributes = WindowAttributes::new()
        .size(Size::new(0.0, 40.0))
        .output(output)
        .layer(layer);
    commands::open(attributes, || {
        row()
            .width(pct(100.0))
            .child(label("Hello"))
            .child(spacer())
            .child(button("Quit").on_press(commands::quit))
    })
}

fn slides(hidden: RwSignal<bool>) -> Element<Panel> {
    RenderEffect::new(move || {
        let (top, zone) = if hidden.get() {
            (-40.0, ExclusiveZone::None)
        } else {
            (0.0, ExclusiveZone::Auto)
        };
        commands::update_layer(|layer| {
            let margin = Edges { top, ..layer.margin };
            layer.margin(margin).exclusive_zone(zone)
        });
    });
    row().width(pct(100.0)).child(label("Hello"))
}

fn start_hidden() {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
}
