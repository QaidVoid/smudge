# Testing headless

<p class="lead">The window is optional. An `App` runs the same interface without one: you advance it frame by frame, feed it input, and check what it did, all inside an ordinary `cargo test`.</p>

## Driving an app

```rust
use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::input::{InputEvent, PointerButton};
use smudge::prelude::*;

#[test]
fn a_press_repaints_the_button_and_the_label_only() {
    TextSystem::bundled_only().install();

    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();

    let mut app = App::new(
        AppConfig {
            viewport: Size::new(280.0, 140.0),
            scale: 1.0,
            clear_color: Color::rgb(16, 17, 21).into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            column()
                .padding(px(24.0))
                .child(button("Count up").on_press(move || press.update(|n| *n += 1)))
                .child(label(move || format!("Clicked {} times", shown.get())))
        },
    );
    app.set_color_scheme(Some(ColorScheme::Dark));
    app.frame();

    let at = Point { x: 40.0, y: 36.0 };
    app.handle_event(InputEvent::PointerDown { position: at, button: PointerButton::Primary });
    app.frame();
    // The pressed color repaints the button alone, with no layout.
    assert!(!app.stats().layout_ran);
    assert_eq!(app.stats().nodes_painted, 1);

    app.handle_event(InputEvent::PointerUp { position: at, button: PointerButton::Primary });
    app.frame();
    // The release counts, and the new text lays out and repaints the label.
    assert_eq!(count.get(), 1);
    assert_eq!(app.stats().nodes_painted, 2);
}
```

`TextSystem::bundled_only().install()` makes text use only the embedded fonts, so a test lays text out the same way on every machine.

`app.frame()` runs one whole frame and returns its `FrameOutput`: the display list, the damage rectangles and the scale. `app.stats()` describes the frame that just ran.

## Testing what a control does

A pointer coordinate pins the test to where the layout happened to put a
control, and it breaks when padding changes. The accessibility projection is
public, so a test can find a control by the role and name a screen reader
hears, then drive it the way a keyboard does.

```rust
use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge::core::semantics::{Checked, Role};
use smudge::prelude::*;
use smudge::widgets::checkbox;

#[test]
fn space_toggles_the_focused_checkbox() {
    TextSystem::bundled_only().install();

    let wrap = RwSignal::new(false);
    let toggled = wrap.clone();
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(240.0, 80.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || column().padding(px(16.0)).child(checkbox("Wrap lines", toggled.clone())),
    );
    app.frame();

    let checkbox = |app: &mut App| {
        app.semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::CheckBox && node.label.as_deref() == Some("Wrap lines"))
            .expect("the checkbox is projected with its name")
    };
    assert_eq!(checkbox(&mut app).checked, Some(Checked::False));

    let press = |app: &mut App, key: Key| {
        for pressed in [true, false] {
            app.handle_event(InputEvent::Key(KeyEvent {
                key: key.clone(),
                pressed,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }));
        }
    };
    press(&mut app, Key::Tab);
    press(&mut app, Key::Space);
    app.frame();

    assert!(wrap.get(), "Space toggled the bound signal");
    assert_eq!(
        checkbox(&mut app).checked,
        Some(Checked::True),
        "and the state a reader hears"
    );
}
```

Tab moves the focus to the checkbox because it is focusable, and Space runs
its press handler. The test proves the keyboard path end to end: the focus
order, the key, the write to the signal, and the state the projection
reports on the next frame.

`App::press(id)` is the shortcut when a test only cares that a control acts.
It sends the accessibility activation a screen reader sends, so the handler
runs without a focus or a key. Use it for a control's effect, and the
keyboard path above for the way a keyboard user reaches that effect.

Neither replaces a screen reader. The projection is the same tree the window
hands to one, but a test never hears speech, moves the reader's cursor, or
sees how the platform reports a name. Those stay a manual check.

## Frame statistics

| Field | Meaning |
|---|---|
| `layout_ran` | Whether the frame laid anything out. |
| `nodes_painted` | How many nodes regenerated their paint. |
| `damage_rects` | How many rectangles the damage was merged into. |
| `damage_pixels` | How many physical pixels the frame repaints. |
| `flush`, `layout`, `paint`, `list`, `damage` | How long each phase took. |

These make performance part of a test. A test can state that a color change skips layout, or that typing a character repaints the input and nothing else, and fail when a change makes the frame do more work than it should.

## Checking pixels

To check the rendered image, add `smudge-cpu` as a dev-dependency and render each frame's output:

```rust
use smudge_cpu::CpuRenderer;

let mut renderer = CpuRenderer::new(280, 140);
let output = app.frame();
renderer.render(&output);

let pixels = renderer.pixels();      // premultiplied RGBA8, row-major
let png = renderer.encode_png();     // for snapshot files
```

The renderer repaints only each frame's damage onto the previous pixels, exactly like the window does, so rendering every frame in order gives the same image a window would show. The surface size is in physical pixels: multiply the viewport by the scale.

## Failure images

`Harness` from [`smudge-test`](/reference/crates) runs an app and the CPU renderer together. Its `assert_matches` compares the surface with that of a second harness, and `assert_matches_full_repaint` compares it with a full repaint of the last frame. When a comparison finds a pixel that differs, it panics with that pixel's position and both values. If the surfaces differ, it also writes both as PNG files, and the panic ends with the directory they are in:

```
target/smudge-test-failures/<project>/<test name>/
```

`damaged.png` is the surface under test. The other image is `expected.png` or `full.png`, after the comparison that failed. A comparison that passes writes nothing, and if the images cannot be written, the panic still reports the pixel and adds the reason. `assert_matches_full_repaint` also checks the window buffer, and a difference only there panics without images.

The harness finds the target directory while the test runs:

- `CARGO_TARGET_DIR` names it when the test process has that variable. A relative path starts at the process's working directory.
- Otherwise it is `target` in the working directory. `cargo test` runs each test in the directory of its package, so in a workspace this is a `target` directory inside the member. Add it to your ignore file.

A target directory set in Cargo's configuration file or with `--target-dir` does not reach the test process, so the harness does not see it. `<project>` is the name of the working directory followed by a hash of its path, which keeps the images of projects that share one target directory apart.

## Window commands

Headless, nothing applies the window commands a handler queues, so they wait in the app for a test to take. `App::take_window_commands` returns them in the order the handlers queued them and empties the queue:

```rust
use smudge::commands::{self, WindowCommand};

#[test]
fn the_close_button_asks_to_close_the_window() {
    TextSystem::bundled_only().install();

    let mut app = App::new(
        AppConfig {
            viewport: Size::new(200.0, 100.0),
            scale: 1.0,
            clear_color: Color::rgb(16, 17, 21).into(),
            repaint: RepaintMode::Damage,
        },
        || column().padding(px(8.0)).child(button("Close").on_press(commands::close)),
    );
    app.frame();

    let at = Point { x: 20.0, y: 20.0 };
    app.handle_event(InputEvent::PointerDown { position: at, button: PointerButton::Primary });
    app.handle_event(InputEvent::PointerUp { position: at, button: PointerButton::Primary });
    assert_eq!(app.take_window_commands(), vec![WindowCommand::Close]);
}
```

`App::set_window_state` lets a test report the unmaximized content size, optional desktop position and maximized state. Bindings that read `commands::size()`, `commands::position()` or `commands::maximized()` rerun at the next frame if the value they read changed. To resize the app's layout viewport, use `App::set_viewport` instead.

## Animation and time

`app.set_tick(|now| ...)` installs a closure that runs at the start of every frame with the frame's time, the same hook a window drives once per display refresh. In a test, call `app.frame()` as many times as the animation needs.
