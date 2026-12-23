# Quick start

<p class="lead">Create a project, add Smudge, and open a window with a counter in it.</p>

## Requirements

- Rust 1.95 or newer.
- On Linux, a Wayland or X11 desktop session. Building needs no system development packages: the default build embeds its fonts and loads nothing from the system at compile time.

## Create the project

```sh
cargo new hello-smudge
cd hello-smudge
cargo add smudge@0.6
```

The default features give you a window and the CPU renderer. Add `--features gpu` for the GPU renderer as well, see [Cargo features](/reference/features).

## Write the counter

Replace `src/main.rs` with:

```rust release
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();
    let increment = move || press.update(|count| *count += 1);

    run_with(
        WindowOptions {
            clear_color: Color::rgb(16, 17, 21).into(),
            ..WindowOptions::new("Counter", Size::new(280.0, 140.0))
        },
        move || {
            column()
                .padding(px(24.0))
                .gap(Size::new(0.0, 12.0))
                .align_items(Align::Center)
                .child(button("Count up").primary().on_press(increment))
                .child(label(move || format!("Clicked {} times", shown.get())))
        },
        |app| app.set_theme(Theme::dark()),
    )
}
```

The program is written for Smudge 0.6, the release on crates.io. In a checkout of the repository, the window options and the setup closure look like this instead:

```rust
WindowAttributes::new()
    .title("Counter")
    .size(Size::new(280.0, 140.0))
    .clear_color(Color::rgb(16, 17, 21)),
```

```rust
|app| app.set_color_scheme(Some(ColorScheme::Dark)),
```

The checkout's `clear_color` also takes a color token, and defaults to `ColorToken::WINDOW`, which follows the color scheme. Smudge 0.6 has neither.

The window adds no margin around the root element. This example uses `.padding(px(24.0))` on the root column to inset its contents by 24 logical pixels. Omit that padding when the interface should reach the edges.

Run it:

```sh
cargo run --release
```

## What happens

1. `RwSignal::new(0_u32)` creates the state. Cloning a signal handle is cheap and every clone names the same signal, so one clone moves into the button's handler and one into the label.
2. `run_with` opens the window with these options and calls the build closure once. The `column` and its children are mounted and stay mounted. The last closure sets the app up before the first frame; here it picks the dark theme, so the text contrasts with the dark clear color. `run` is the shorter form that takes the options and the build closure, with no setup closure.
3. The label gets a closure instead of a string. Smudge runs it once to get the first text, and records that it read `shown`.
4. A press calls `increment`, which updates the signal through `press` and marks the label's closure to run again. Nothing is drawn yet.
5. The window schedules a frame. The closure runs, the label lays out its new text, and only the label's rectangle and the button's pressed state are repainted and presented.

::: tip See the damage
Set `show_damage: true` and every present tints the pixels that frame repainted. Click the button and watch only the label and the button light up. The overlay works on the CPU renderer.
:::

## The `WindowOptions` fields

Use `WindowOptions::new(title, size)` to set the title and size and leave the other fields at their defaults. To override another field, use struct update syntax as the counter does for `clear_color`. In the checkout, the fields that describe the window itself, such as the title, the size and the clear color, are the `WindowAttributes` in the field `window`, and the functions that open a window take either type. [Windows and renderers](./rendering) describes them all. The ones you will change most:

| Field | What it does |
|---|---|
| `title` | The title bar text. |
| `size` | The content area in logical pixels. |
| `clear_color` | The background behind everything. An opaque `Color`, white by default. |
| `renderer` | `RendererChoice::Cpu` by default. With the `gpu` feature, `Auto` asks for the GPU on a real adapter and the CPU otherwise. |
| `show_damage` | Tints what each frame repainted. |

## Examples in the repository

The repository's examples are complete programs:

```sh
git clone https://github.com/QaidVoid/smudge
cd smudge
cargo run --release --example counter -p smudge
cargo run --release --example data_views -p smudge
cargo run --release --example form -p smudge
cargo run --release --example lists -p smudge
cargo run --release --example tour -p smudge
```

`form` binds two text inputs to signals and shows a live preview. `lists` filters a 100,000-row virtual list as you type. `tour` puts a log that follows its end, selectable rich text and notes into resizable panes. `data_views` is a file browser whose tree fills a sortable, selectable table, with collapsible details beside it.

Next, [Signals](./signals) explains how state reaches the screen in more detail.
