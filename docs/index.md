---
layout: page
sidebar: false
title: Smudge
titleTemplate: A Rust GUI library that repaints only what changed
---

<Home />

<div class="sm-home-code vp-doc">

## The whole program

A button and a label bound to one signal. Each press writes the signal, the label's text closure runs again, and the next frame repaints the label and the pressed button. Nothing else in the window is touched.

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

<div class="sm-home-next">
  <a href="/guide/quick-start">Build it yourself <span>→</span></a>
  <a href="/internals/frame">See what a frame does <span>→</span></a>
</div>

</div>
