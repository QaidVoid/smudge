//! A strip along the top edge of every monitor, with a button that opens a
//! panel below it.
//!
//! Run with `cargo run -p smudge --example strip`. It needs X11, or a Wayland
//! compositor with `zwlr_layer_shell_v1`.
use std::collections::HashMap;
use std::time::Duration;

use smudge::commands::{self, ExclusiveZone, LayerAttributes, OutputId, WindowHandle};
use smudge::core::style::Edges;
use smudge::core::timer;
use smudge::prelude::*;
use smudge::window::{RunUntil, WindowOptions, run_with};

const HEIGHT: f32 = 40.0;

fn main() -> Result<(), PlatformError> {
    let options = WindowOptions {
        window: WindowAttributes::new()
            .layer(LayerAttributes::new())
            .visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
    run_with(options, strips, |_| {})
}

/// Keeps one strip on every monitor that is connected. A strip that the
/// compositor closes opens again a second later.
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
        .anchor(Edges {
            bottom: false,
            ..Edges::all(true)
        })
        .exclusive_zone(ExclusiveZone::Auto)
        .namespace("smudge-strip");
    let attributes = WindowAttributes::new()
        .size(Size::new(0.0, HEIGHT))
        .output(output)
        .layer(layer);
    commands::open(attributes, move || {
        let mut shown: Option<WindowHandle> = None;
        let toggle = move || match shown.take().filter(|panel| !panel.state().is_over()) {
            Some(panel) => panel.close(),
            None => shown = Some(open_panel(output)),
        };
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .padding(px(4.0))
            .child(button("Open").on_press(toggle))
            .child(spacer())
            .child(button("Quit").on_press(commands::quit))
    })
}

fn open_panel(output: OutputId) -> WindowHandle {
    let layer = LayerAttributes::new()
        .anchor(Edges {
            top: true,
            left: true,
            ..Edges::all(false)
        })
        .namespace("smudge-panel");
    let attributes = WindowAttributes::new()
        .size(Size::new(240.0, 120.0))
        .output(output)
        .layer(layer);
    commands::open(attributes, || {
        column()
            .padding(px(16.0))
            .gap(Size::new(0.0, 12.0))
            .child(label("A panel below the strip"))
            .child(button("Close").on_press(commands::close))
    })
}
