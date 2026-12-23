# Desktop shells

<p class="lead">A bar, a wallpaper or a notification sits at a fixed place on a monitor instead of in a window that people move. On a Wayland compositor that offers the layer shell protocol, a Smudge app can show such surfaces.</p>

The protocol is `zwlr_layer_shell_v1` in version 4 or newer. X11, macOS, Windows, the web and Android have no such surfaces here.

A surface that covers the whole monitor does not lock the session. When the program ends, everything behind it is open again.

## Starting without a window

```rust
let options = WindowOptions {
    window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
    run_until: RunUntil::Quit,
    ..WindowOptions::default()
};
```

The first window of a shell stays hidden, because it lives as long as the app while monitors and the strips on them come and go. A hidden window has no surface, reserves no space and appears in no list of the compositor. Its build closure still runs, and what that creates lives until the run ends.

The role of the first window chooses what the app can show. After `layer`, every window of the app has to be a layer surface.

On a compositor without the protocol the run ends at once with `PlatformError::Unsupported(Capability::LayerShell)`, also when the first window is hidden.

## A strip on every monitor

This app keeps one strip along the top edge of each monitor:

```rust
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
```

The effect reads `commands::outputs()`, so it runs again when a monitor comes or goes. When a monitor disconnects, the compositor closes the surfaces on it and their handles read `Closed`. A monitor that comes back has a new `OutputId`, so it gets a new strip. With no monitor left, the app sleeps until one appears.

A compositor may also close a surface whose monitor stays, for example when its settings change. The app decides whether to open it again. This one does so a second later, because a compositor that closes the strip every time would otherwise keep both of them busy.

The example `strip` adds a panel that a button opens:

```sh
cargo run -p smudge --example strip
```

## Where a surface sits

`LayerAttributes` describe the place, and `WindowAttributes` the size and the monitor.

| Setting | Meaning |
|---|---|
| `layer` | How high the surface sits: `Background`, `Bottom`, `Top`, the default, or `Overlay`. Ordinary windows are between `Bottom` and `Top`. |
| `anchor` | The edges of the monitor that the surface touches. With none, it is in the middle. |
| `exclusive_zone` | The space it keeps free of windows, see below. |
| `margin` | The distance to the edges it touches, in logical pixels, rounded to whole ones. |
| `keyboard` | Whether it wants the keyboard. Keys do not reach a surface yet, so leave it at `KeyboardInteractivity::None`. `Exclusive` would keep them from every other window for nothing. |
| `namespace` | A name by which a compositor's settings can find the surface. |
| `WindowAttributes::size` | The size in logical pixels. Between two opposite edges that it touches, the compositor stretches the surface and that length has no effect. |
| `WindowAttributes::output` | The monitor. Without one, the compositor chooses. |

| `ExclusiveZone` | Effect |
|---|---|
| `None` | Reserves nothing, and moves out of the way of surfaces that do. The default. |
| `Auto` | Reserves the thickness that the compositor gave the surface, along the one edge it is docked to, and nothing without such an edge. |
| `Pixels(length)` | Reserves this much along that edge. |
| `Ignore` | Reserves nothing and does not move for others, as a wallpaper needs it. |

`commands::update_layer` changes these settings of the surface whose code calls it, and gets the present ones to start from. This strip slides behind the edge and gives its space back while `hidden` is true:

```rust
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
```

To rearrange a strip from the hidden first window, write a signal that an effect in the strip follows, as `hidden` is here.

A new namespace takes the surface off the screen and opens it again, because the protocol fixes the name while it is open, and so does `commands::set_output` with another monitor. The widgets and their state stay.

## What does not work yet

- **Ordinary windows and layer surfaces cannot share an app.** A window without the `layer` role, such as the settings of a shell, fails with `SurfaceError::Unsupported(Capability::Toplevel)` beside layer surfaces, and a layer surface fails with `Capability::LayerShell` beside ordinary windows. Start a second program for the settings until then.
- **Input is the mouse and the touchpad.** Keys, input methods and touch do not reach layer surfaces, and an app cannot lock the pointer there.
- **The cursor needs `cursor-shape-v1` or a cursor theme.** Without the protocol, Smudge reads the theme that `XCURSOR_THEME` and `XCURSOR_SIZE` name, or the one called `default`, and shows the first picture of an animated cursor. Without either, the compositor decides what the cursor looks like, and `Cursor::Hidden` does not hide it.
- **Only the CPU renderer draws them.** Asking for the GPU renderer ends the run with an error before the first window opens. A small change is cheap, but one that repaints a whole monitor in every frame is expensive.
- **Screen readers do not see them.**
- **The size stays as it was opened.** Only the compositor changes it.
