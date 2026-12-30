<p align="center">
  <img src="docs/public/logo.svg" alt="" width="128" height="128">
</p>

<h1 align="center">Smudge</h1>

<p align="center">
  A native Rust GUI library that repaints only what changed.<br>
  Retained widgets, fine-grained signals, and a CPU renderer that needs no GPU.
</p>

<p align="center">
  <a href="https://crates.io/crates/smudge"><img src="https://img.shields.io/crates/v/smudge.svg" alt="crates.io"></a>
  <a href="https://docs.rs/smudge"><img src="https://img.shields.io/docsrs/smudge" alt="docs.rs"></a>
  <a href="https://github.com/QaidVoid/smudge/actions/workflows/ci.yml"><img src="https://github.com/QaidVoid/smudge/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
</p>

---

Smudge builds your interface once as a tree of widgets and keeps it. State lives in signals, and a widget property given a closure updates when the signals it reads change. Each frame, the library works out which pixels those updates touched and redraws exactly those, so a click that changes one label repaints that label and the button you pressed, and a frame where nothing changed draws nothing at all.

## Features

- **Damage-tracked repainting.** Only the rectangles that changed are rasterized and presented. Scrolled content keeps its paint and only moves.
- **Fine-grained signals.** Bindings are per property, so a write updates exactly what reads it, and layout runs only when a size could have changed.
- **Async work.** Tasks and loading states that belong to a view and end with it, without an async runtime.
- **Two renderers.** A CPU renderer that repaints only the damage, and a GPU renderer behind the `gpu` feature. An app can draw its own wgpu content, such as a 3D view, into the interface.
- **Widgets.** Rows, columns, stacks, buttons, labels, images, scroll views, split panes and virtual lists with rows of any height. Trees, tables, charts and a terminal. Checkboxes, switches, sliders, number fields and tabs. Menus, menu bars, context menus, tooltips, dropdowns, comboboxes, date and time fields with a calendar, and a command palette, on an overlay layer that escapes every clip.
- **Drawing.** Gradients, transforms, blur and color filters on any node. A canvas that strokes and fills paths, with curves, arcs, joins, caps and dashes, in its own coordinates.
- **Text.** Shaped text with variable fonts at any weight, from the bundled fonts, the system's or the app's own. Rich text with links, text that selects and copies, a text input and a text area with undo and input method composition. Markdown rendered while it streams in, and an editor for source code.
- **Motion.** Springs that move paint properties, and nodes that fade in and out as they mount and leave, following the system's reduced-motion setting.
- **Input.** Every pointer button, pointer lock with raw motion, arrow-key navigation, focus traps, autofocus and app-wide shortcuts. Fingers scroll, pinch, press long and select text with handles.
- **Clipboard and drags.** Text is copied and pasted everywhere. On the desktop and the web so are images, and files, text and links drop into an app. On the desktop, text and files also drag out into other apps.
- **Accessibility.** The widget tree reaches screen readers on the desktop and on Android with roles, names, states, values and announcements, and works from the keyboard.
- **Hot reload and devtools.** On x86-64 Linux, `cargo smudge dev` patches a running app on every save. A devtools panel over the app shows what each frame cost, what repainted, why a binding reran, the focus order and the accessibility tree.
- **Desktop and web.** One window API for the desktop, and the CPU renderer in a browser canvas.
- **Several windows.** An app opens tool windows and dialogs on the desktop. They share its signals, timers and styles. A window can be transparent, and a menu can reach past its edge. On Linux, an app also sends notifications with buttons.
- **Android.** `cargo smudge android` makes an app, packs it into an APK or an app bundle, and runs it on a phone. The phone's keyboard, permissions, notifications, files and views of Android work in it. The separate crate `smudge-ads` shows ads from AdMob, after it asked for consent.
- **Desktop shells.** On Linux, an app shows bars, launchers and wallpapers, and on Wayland a lock screen, with menus, popups and ordinary windows beside them.
- **Kiosks.** On Linux, an app fills a monitor without a window system.
- **Embedding.** A compositor, a game or a plugin runs an app inside itself, brings the input and gets the pixels.
- **Several languages.** Texts from one file for each language, and numbers, dates and times in the way of each.
- **Testable headless.** An `App` runs without a window, frame by frame, and reports what each frame did.

## Example

```sh
cargo add smudge@0.7
```

```rust
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();
    let increment = move || press.update(|count| *count += 1);

    run_with(
        WindowAttributes::new()
            .title("Counter")
            .size(Size::new(280.0, 140.0))
            .clear_color(Color::rgb(16, 17, 21)),
        move || {
            column()
                .padding(px(24.0))
                .gap(Size::new(0.0, 12.0))
                .align_items(Align::Center)
                .child(button("Count up").primary().on_press(increment))
                .child(label(move || format!("Clicked {} times", shown.get())))
        },
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
```

Set `show_damage: true` in `WindowOptions` to tint what each frame repaints.

To start an app that hot-reloads, on x86-64 Linux:

```sh
cargo install cargo-smudge
cargo smudge new counter
cd counter
cargo smudge dev
```

More examples live in [`crates/smudge/examples`](crates/smudge/examples):

```sh
cargo run --example counter -p smudge   # the counter above
cargo run --example form -p smudge      # inputs bound to a live preview
cargo run --example lists -p smudge     # a filtered list of 100,000 rows
cargo run --example editor -p smudge    # menus, a canvas, tabs and controls
cargo run --example pointer -p smudge   # every pointer button and pointer lock
cargo run --example sketch -p smudge    # a sketch pad for a pen or the mouse
cargo run --example scrolling -p smudge # views that scroll sideways and both ways
cargo run --example tour -p smudge      # split panes, a log and the text widgets
cargo run -p smudge --example terminal --features terminal # a recorded terminal session
cargo run -p smudge --example images --features image-gif,image-svg,markdown
cargo run -p smudge --example code_editor --features syntax-highlighting # an editor for source code
```

Add `--features devtools` and press Ctrl+Shift+D in the window for the devtools panel.

## Status

Smudge is young. Minor versions still change the API, and the changelog marks every breaking change. It is developed on Linux, where every change is tested under Wayland and X11. On Windows and macOS a small set of checks opens windows for every change, and the BSDs are only compiled. Android support is not finished. The web has one window and no screen readers. The [known limits](docs/reference/limits.md) list what else is not there yet.

## Documentation

The guide lives in [`docs/`](docs) as Markdown pages, which a static site generator turns into a site. To preview it:

```sh
cd docs
bun install
bun run dev
```

It covers signals, layout, styling, widgets, text and input, windows, the clipboard and drags, rendering, markdown, the web build, Android, ads, desktop shells and kiosks, embedding, small binaries, languages, accessibility, hot reload, devtools, headless testing, and how a frame works inside. The API reference is on [docs.rs](https://docs.rs/smudge).

## Crates

Most apps depend on `smudge` alone, which re-exports the rest.

| Crate | Purpose |
|---|---|
| `smudge` | The facade and prelude. Start here. |
| `smudge-core` | Widget tree, signals, layout, paint and damage. No window or GPU dependency. |
| `smudge-text` | Fonts, text layout, labels, rich text, the text input and the text area. |
| `smudge-widgets` | Containers, controls, menus, tooltips, dropdowns, tabs, the canvas and virtual lists. |
| `smudge-image` | Images from files or bytes, decoded beside the app. |
| `smudge-locale` | Texts in several languages, and formats for numbers, dates and times. |
| `smudge-markdown` | Markdown rendered from a source that grows while it shows. |
| `smudge-cpu` | The CPU renderer. |
| `smudge-gpu` | The GPU renderer, and app-drawn wgpu content. |
| `smudge-platform` | Windows, input, the clipboard, presentation, kiosks and the web build. |
| `smudge-android` | The Android window, drawn through the system's canvas. |
| `smudge-ads` | Ads from AdMob in apps for Android, with consent: full-screen ads, banners and native ads. Not part of the facade. |
| `smudge-a11y` | The bridge to the platform accessibility APIs. |
| `smudge-devtools` | The devtools panel drawn over a running app. |
| `smudge-test` | A harness that drives and renders an app in tests, without a window. |
| `cargo-smudge` | `cargo smudge new`, `cargo smudge dev`, which hot-patches a running app, and `cargo smudge android`, which makes an app for Android, packs it into an APK and runs it on a phone. |

[Crates](docs/reference/crates.md) in the guide shows how they fit together.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
