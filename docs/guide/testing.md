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
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.frame();
    // The pressed color repaints the button alone, with no layout.
    assert!(!app.stats().layout_ran);
    assert_eq!(app.stats().nodes_painted, 1);

    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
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
control, and it breaks when padding changes. Find a control by the role and
the name that a screen reader hears instead:

```rust
use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::selector::{Selector, SelectorError};
use smudge::prelude::*;

#[test]
fn a_name_is_saved() -> Result<(), SelectorError> {
    TextSystem::bundled_only().install();

    let (name, saved) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (typed, shown) = (name.clone(), saved.clone());
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(240.0, 120.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            column()
                .child(text_input(typed).accessible_label("Name"))
                .child(button("Save").on_press(move || saved.set(name.get())))
        },
    );
    app.frame();

    Selector::parse("role:text-input[Name]")?.type_text(&mut app, "Ada")?;
    app.frame();
    Selector::parse("role:button[Save]")?.press(&mut app)?;
    assert_eq!(shown.get(), "Ada");
    Ok(())
}
```

### Selectors

| Selector | What it matches |
|---|---|
| `role:button` | A node of this [role](/guide/accessibility) |
| `role:button[Save]` | A node of this role with this accessible name |
| `text:Ready` | A node with this accessible name or this value |
| `role:dialog[Rename] >> role:button[Save]` | The button inside the one dialog |
| `role:window[Tools] >> role:button[Save]` | The button in the window with this title |

Names are compared whole. A role is written in lower case with hyphens, as
in `text-input` and `menu-item`. There is no selector for the key of a list
row. Name the row and what is inside it by what they show.

A selector has to match exactly one node over all the windows of the app.
`app.find(&selector)` returns the node, or an error that says what is wrong:

| `SelectorError` | Meaning |
|---|---|
| `Parse` | The text is no selector. |
| `NotFound` | Nothing matches. |
| `Ambiguous` | Several nodes match. It lists the window and the role of each. Name the one around it with `>>`. |
| `Gone` | The node or its window went away before it got the whole input. |
| `Refused` | The node is disabled, blocked by a dialog, or takes no such input. |

A selector holds no node. It looks again on each use, so it follows a row
through a reorder and finds a view that was built anew.

`Harness` from [`smudge-test`](/reference/crates) takes selectors as text:
`harness.press("role:button[Save]")`, `harness.type_into(selector, text)`,
`harness.find(selector)`, and `harness.wait_for(selector, frames)`, which
runs frames until the node shows. Each returns a `Result`.

### Scripts

A `Script` holds a step on each line. A closure of yours runs the frames
between them:

```rust
use smudge::core::app::App;
use smudge::core::selector::Script;

fn rename(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let script = Script::parse(
        r#"
        # The dialog opens in the same window.
        press role:button[Rename]
        wait role:dialog[Rename]
        type "Valley" into role:text-input[Name]
        key ArrowLeft
        press role:dialog[Rename] >> role:button[Save]
        "#,
    )?;
    script.run(app, |app| {
        app.frame();
    })?;
    Ok(())
}
```

A step that fails ends the script with a `ScriptError`, which names its line.
`wait` gives up after 120 frames.

A press on something that takes none itself goes to the nearest node around it
that does, so `press text:Alpine` presses the row of a table with that text.
`key` presses a key where the focus is, in the window of the step before, or in
the last one that opened since. The key is a character or a name such as `Enter`,
`Escape`, `ArrowDown`, `PageUp`, `Space` or `F5`, with `Shift+`, `Ctrl+`, `Alt+`
or `Meta+` before it, as in `key Ctrl+End`.

Nothing closes a window in a test, so an app
with several windows needs a closure that applies the
[window commands](#window-commands) and runs a frame of each of
`app.surfaces()`.

### Driving the keyboard

To check the way a keyboard user takes, send the keys themselves and read the
state from the accessibility projection:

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

`Selector::press` and `App::press(id)` are the shortcut when a test only cares
that a control acts. They send the accessibility activation a screen reader
sends, so the handler runs without a focus or a key. Use them for a control's
effect, and the keyboard path above for the way a keyboard user reaches that
effect.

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
| `measure_queries` | How many times the layout asked a widget for its size. |
| `layout_cache_hits` | How many of these a size from before answered. |
| `flush`, `layout`, `paint`, `list`, `damage` | How long each phase took. |

These make performance part of a test. A test can state that a color change skips layout, or that typing a character repaints the input and nothing else, and fail when a change makes the frame do more work than it should.

`TextSystem::frame_counts` runs a frame and counts its text work: how many
texts it shaped, how often it broke lines, and how often a label answered from
what it had.

```rust
let (_, counts) = TextSystem::frame_counts(|| {
    app.frame();
});
assert_eq!(counts.shapes, 1, "only the changed label is shaped");
```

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

Headless, nothing applies the window commands a handler queues, so they wait in the app for a test to take. `App::take_window_commands` returns them in the order the handlers queued them, each with the surface it is for, and empties the queue:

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
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
    let root = app.root_surface();
    assert_eq!(app.take_window_commands(), vec![(root, WindowCommand::Close)]);
}
```

`App::set_window_state` lets a test report the unmaximized content size, optional desktop position and maximized state. Bindings that read `commands::size()`, `commands::position()` or `commands::maximized()` rerun at the next frame if the value they read changed. To resize the app's layout viewport, use `App::set_viewport` instead.

## Running the app headless

The sections above test parts of an app from the inside. With the `headless-cli` feature the finished binary runs without a window as well, on a machine without a display. That is of use for a picture in a bug report, for a check of the whole app in CI, and for a program that looks at what the app shows:

```toml
[features]
headless = ["smudge/headless-cli"]
```

The environment asks for such a run, so the app sees the arguments it was given and no others. With one of these variables set, `run` and its siblings open no window and return when the run is over:

| Variable | Meaning |
|---|---|
| `SMUDGE_HEADLESS_SNAP` | Writes a PNG of the window to this path. |
| `SMUDGE_HEADLESS_TREE` | Writes what a screen reader finds in each window to this path, as JSON. |
| `SMUDGE_HEADLESS_AUDIT` | Writes what is wrong with it for a screen reader, a keyboard, a finger or weak eyes to this path, as JSON. |
| `SMUDGE_HEADLESS_SCRIPT` | Runs the [script](#scripts) in this file first. |
| `SMUDGE_HEADLESS_SIZE` | The size of the first window as `WIDTHxHEIGHT`, in logical pixels. By default it is that of the window options, or [that of the content](./rendering#a-window-as-large-as-its-content). |
| `SMUDGE_HEADLESS_SCALE` | The physical pixels for each logical one, 1 by default. |

```sh
cat > steps.txt <<'STEPS'
type "Ada" into role:text-input[Name]
press role:button[Submit]
wait text:Submitted
STEPS
SMUDGE_HEADLESS_SCRIPT=steps.txt SMUDGE_HEADLESS_SNAP=form.png \
SMUDGE_HEADLESS_TREE=form.json cargo run --features headless
```

The roles and names in the tree are the ones that selectors use, so it tells what a next script can press.

The app comes to rest after each step. A `wait` lets time go on, so it also finds what a timer or a task brings, for about two seconds. Animations end at once, an animation that never ends is cut off after 120 frames, and the look is the app's own without the theme, the colors or the language of the machine. The clipboard stays inside the app. The code of the app runs as always, so it reads and writes its files and talks to its servers.

### Several windows

The first window that is still open at the end goes to the path of `SMUDGE_HEADLESS_SNAP`. The others go beside it in the order they opened, as `form.1.png`, `form.2.png` and so on. The tree and the audit hold an entry for each in the same order, with its place, its role, its title and its nodes. The ids of the nodes count for one window only. Menus and other popups are part of the picture of their window. Surfaces of a desktop shell and popups that an app opens as windows of their own do not open, except for the first window.

### The audit

| Kind | Problem |
|---|---|
| `no-name` | A control takes the focus and has no name. |
| `no-role` | Something can be pressed and does not say what it is. |
| `small-target` | A control is less than 24 by 24 logical pixels. Links in a text do not count. |
| `contrast` | A text has a contrast below 4.5:1 to what is behind it. Disabled controls do not count. |
| `focus-trap` | Neither Tab nor Shift+Tab leaves a control. |

It covers what shows at the end of the script, so run it once for each state that matters. It finds what a program can find. It is no replacement for a try with a screen reader.

### What makes it fail

The run function returns `PlatformError::Headless` with the reason, and an app that returns it from `main` exits with an error. The reasons are a malformed variable, a script that cannot be read, a step that fails, a file that cannot be written, an audit with problems, and a picture that was asked for with no window left to take it of. An app that closes itself at the last step, as a dialog does after its answer, ends the run without an error. A step that comes after that fails. After a step that fails the files are still written, and show the app as it was then.

An app started with `run_with_frame_script` runs its two callbacks after the script, with attempts from 0. The callback after a frame gets `None` for the present, because nothing is presented. The run fails when they have not stopped it after 10,000 attempts.

## Animation and time

`app.set_tick(|now| ...)` installs a closure that runs at the start of every frame with the frame's time, the same hook a window drives once per display refresh. In a test, call `app.frame()` as many times as the animation needs.
