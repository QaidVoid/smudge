# Devtools

<p class="lead">With the `devtools` feature, a key opens a panel over your running window. It shows what each frame cost and what it repainted, lets you pick any node to see where it came from and how it was laid out, explains why a binding ran, checks focus and accessibility, follows hot reload, and lets you tune the theme from a file. The app keeps working underneath, and its own frames and pixels stay its own.</p>

## Turning it on

Turn the feature on for one run, from the directory of an app that depends on `smudge`:

```sh
cargo run --features smudge/devtools
```

Under hot reload, pass the same feature to the builder: `cargo smudge dev --features smudge/devtools`.

The manifest stays as it is, so a plain `cargo build --release` leaves the panel out. Only features decide this, not the profile. Cargo builds `smudge` once with every feature any part of the build asks for, so these put the panel into release builds too:

- `devtools` or `dev`, which turns on `devtools` and `hot-reload` together, in the `features` list of a `smudge` dependency, whether in your manifest or in that of another crate you depend on.
- A feature of your own that forwards to either one, when it is on by default or the build passes `--all-features`.

If you added the feature with `cargo add smudge --features devtools` before, remove `"devtools"` from the `features` list of the `smudge` dependency in `Cargo.toml`. Running `cargo add` again keeps it.

Once the app is running, press Ctrl+Shift+D, or Cmd+Shift+D on macOS, to show and hide the panel. Two environment variables change how it starts:

- `SMUDGE_DEVTOOLS=1` opens the panel when the window opens.
- `SMUDGE_DEVTOOLS_KEY` picks another key, such as `ctrl+alt+i`: modifiers named `ctrl`, `shift`, `alt` or `cmd`, then one character, joined by `+`.

The panel moves with a drag on its title bar, and **Hide** folds it to the bar. It stays inside the window. Pointer input reaches the panel only over it, and keys reach it only after you click it, so the app underneath keeps its input. A press belongs to the side it began on until you release it. If the window loses the focus first, the press ends on both sides. If you hide the panel during a press on it, the press ends there. A release that arrives after a press ended this way reaches neither side. The title bar shows what the app's frames cost on average, in red once that is over the budget of 60 frames a second.

The window draws the panel as a separate app. It keeps its own colors and
the widget libraries' default stylesheets. Your app's sheets and the
desktop theme cannot hide the panel you need to diagnose them. If you
mount `smudge::devtools::overlay` in your own tree instead, that element
takes your app's stylesheets, including its desktop theme.

The panel has six tabs, and each starts with a line that says what it is for.

## Frames

![The frames tab, with the frame timeline and a frame broken down by stage](/devtools-frames.png)

The panel records the frames the app draws while the panel is open. Frames that only redraw the panel are left out, so a still app records none, and the tab says so until you hover, type or scroll in the app. The tiles at the top sum up the last 240 frames: the newest, the average, the slowest, and how many took longer than 16.7 ms, the budget of a frame at 60 frames a second.

The window leaves the panel's pending effects for its next visible overlay frame, even if you close the panel before that redraw. Pending panel effects alone do not make the application need a frame. A frame that skips the panel leaves its wake outstanding, including when application work or cleanup panics. Recording adds no flush round to a settled application tick. The next overlay frame updates the timeline, including on the one redraw an idle window requests to show its last sample.

Flush time and rounds measure the work the application frame performs. Effects outside both trees can run there. A memo shared between the trees can be evaluated by its first reader. Calling `reactive::flush()` when no flush is running drains pending effects across the thread. A nested call returns `false` and leaves delivery to the running flush.

The timeline below them draws a bar per frame, newest at the right. Each bar stacks the stages of its frame in their colors, and the dashed line marks the budget, so a bar that crosses it missed 60 frames a second. A gap is a frame that presented nothing.

The card under the timeline is its legend. It names each stage in its color with what it took on average: running the effects, layout, paint, the display list, damage, drawing, waiting for a buffer, and presenting. Hover a bar, and the card breaks down that frame instead, with how many nodes it painted and how much damage it had.

What **Draw** covers depends on the renderer. The GPU renderer draws the app and the panel in one render, so its Draw time includes the panel, and there is no separate figure for the panel's part. The CPU renderer draws the panel apart and leaves that time out of every stage. It also copies the whole frame on each present while the panel shows, and that copy counts under **Present**. Keep this in mind when you compare frames from the two renderers.

## Overlays

![The overlays tab, with a switch for each mark](/devtools-overlays.png)

Each switch draws something over the app, under the panel, in the color its swatch shows:

- **Damage tint** tints in red what the app's last frame repainted, and the tint stays until the app's next frame. It is the run-time form of `WindowOptions::show_damage`, and it works on the GPU renderer too.
- **Paint flashing** flashes green over what each frame repainted and fades it out, so a burst of changes stays visible after it ends.
- **Layout bounds** outlines every node, in a color for its depth. A node a scroll view or a clip hides is outlined too, where layout put it.
- **Focus** outlines every node Tab visits, numbers it in the tab order, and marks the focused node and the trap that holds the keyboard.
- **Hit testing** outlines every node that takes a press, the hovered node and its ancestors, and fills the node a held press began on.

Under **Rendering**, **Full repaint** makes the app repaint the whole window on every frame, so the frames tab shows what damage tracking saves.

## Inspector

![The inspector tab, with the tree and the details of a node](/devtools-inspector.png)

Press **Pick** and point at the app: the node under the pointer shows its margin, border, padding and content boxes, and a click selects it without the app hearing it. If you hide the panel before you release that click, its release still never reaches the app. The tree lists every node with its size, hidden ones muted, and pressing a row selects it too.

The details of the selected node name its widget and its accessibility role, and give the file, line and column that built it. Below them:

- **Box model** draws the node's margin, border and padding as nested bands around its content, with the width of each side, in the colors the overlay outlines them in.
- **State** gives where the node is, its size, what it last painted, its interaction states and what is out of date.
- **Bindings** lists each binding with how often it ran, the signals it read and where they were created, and the write that woke it last.
- **Style summary** compares common layout and paint properties with their defaults.
- **Styles** explains which rules and inline values won, including explicit values that happen to equal a default.

**Copy as test** writes two files for the selected node to `target/smudge-devtools/`, so a bug found by hand becomes a snapshot test. They cover different things:

- The text file is the node's subtree alone, in the format of `smudge-test`'s `layout_dump`, measured from the node's corner. A harness as large as the node, built from the same element with the same inherited style, dumps the same text, unless its layout depends on the size of a parent.
- The image is a crop of the whole app: the node's rectangle of the last frame, drawn at a scale of 1. It shows the node as the app composes it, not the element on its own.

To draw the same image in a test, use a harness at a scale of 1, as large as the node, and give it whatever reaches those pixels in the app:

- **Inherited style**: the stylesheets, the color scheme, the tokens and the text properties the node inherits.
- **Clipping**: a scroll view or a rounded ancestor that cuts into the node.
- **Opacity**: the opacity of every ancestor. An ancestor that paints nothing still fades the node, so a red box under a transparent parent at an opacity of 0.5 is pink on a white window.
- **Backdrop**: the clear color and the backgrounds of ancestors, which show through wherever the node is not opaque.
- **Overlap**: anything drawn over the node, such as a sibling or a popup.

An opaque node with none of these around it matches a harness built from its element alone. If you want to test the element and not its surroundings, take the image from that harness instead of the copied one.

### Styles

Select a numbered tree row with a click or Enter. Tab to **Inspector
details** and scroll with the Up and Down arrows, Page Up and Page Down,
Home or End. The details pane also takes the wheel.

**Styles** starts with the node's style name, its slot name if a container
supplies one, and its active classes. Both names can match a type selector.
The inspector lists matches for the node itself, not its painted parts.

**Matched rules and inline values** runs from weakest to strongest. Each
group names the interaction layer and origin. Within a normal layer the
order is default, desktop, app, then inline. A hover group can therefore
override an inline base value. App `!important` declarations come after
the normal groups, followed by desktop `!important` declarations. One
rule can appear twice if only some declarations are important.

Look for the selector and its source, line and column. Typed token builders
and inline values have no CSS location. **Overridden** means a later
declaration replaced the whole value. **Partly overridden** names the
fields it replaced. For example, a later `padding-left` can replace one
side of `padding` without disturbing the other three.

**Computed text** shows the current color, font families, size, weight,
style and line height after inheritance. **Custom properties** shows the
CSS values in scope after substitution. Each names the tree row that
supplied it. For a token with an invalid desktop type, a typed Rust lookup
can fall back even though CSS still sees the desktop value.

### Desktop theme

The inspector shows **Desktop theme** even with no node selected. It
lists files in load order, including imports, and the last load's read,
parse and cascade diagnostics. It includes diagnostics past the console
warning limit and can gain new ones as you interact with the app.
Reloading replaces the report. The web has no desktop theme loader.
This report is separate from the app stylesheet watched on the Live tab.

To keep the panel responsive when many rules repeat a long selector or
path, each Styles and Desktop theme text block has a 64 KiB display
budget. A notice at the end of a shortened block gives the total count.
The complete records remain available with the `devtools` feature through
`App::node_details(id)` in its `styles` field and `App::desktop_theme_status()`.

## Reactive

![The reactive tab, with the busiest effects](/devtools-reactive.png)

**Busiest effects** lists the places whose effects ran most, in runs a second, each with a bar for its share of the busiest. **Cycles** shows only when a frame cut a cycle short, with where its effect was created and the write that kept waking it. **Owners** sums up what the app's owners hold and lists them as a tree.

## Access

![The access tab, with its warnings and the core widget semantics](/devtools-access.png)

The access tab counts the warnings and the core widget nodes, then explains each warning and how to fix it: a node that takes the focus but has no name, a node that takes a press but reports no role, and a text input with no name. Below them, **Core widget semantics** lists the first 300 widgets that report a role, in paint order, with their role, name and value. Press a warning or a row to see its widget in the inspector.

These are the semantics a platform adapter starts from, and the tab works without one. The tree a screen reader receives can hold more nodes. The desktop adapter adds nodes such as the window itself, one for each stretch of text and one for each link in a text. A paragraph with two links is therefore one row here and has two named link nodes in the adapter's tree. The added nodes have no widget of their own, so the tab neither counts nor lists them.

## Live

![The live tab, with hot reload and the theme file](/devtools-live.png)

**Hot reload** lists the last few steps of `cargo smudge dev`, newest first: a patch being built, a build that failed with the compiler's message, and a patch applied with its time and what the remount kept. **Keep tree** applies patches without remounting the root, so all state stays. An edit to what the build creates shows at the next remount, and a closure created after the first patch keeps that patch's code.

**Stylesheet** shows the file the app watches and the diagnostics from its last read. With several watches running, it shows the newest. When that watch stops, the panel's next update shows the one started before it that still runs, or that no file is watched.

## Tuning the theme from a file

Pass `configure` to `run_with` to watch a CSS file and apply it as an app
stylesheet. The watcher polls every 250 ms. Detach the timer to keep watching
for the life of the app, or keep the handle and drop it to stop watching:

```rust
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

fn configure(app: &mut smudge::core::app::App) {
    let sheet = RwSignal::new(Stylesheet::new());
    let shown = sheet.clone();
    app.bind_stylesheet(move || shown.get());
    smudge::devtools::watch_stylesheet("theme.css", sheet).detach();
}
```

`smudge::devtools` exists only with the feature on. To keep the call out of release builds, give the app a feature of its own, put the code behind `#[cfg(feature = "devtools")]`, and run with `--features devtools`:

```toml
[features]
devtools = ["smudge/devtools"]
```

```css
:root {
  --accent: #e07a3a;
  --radius-medium: 10px;
  --space-medium: 12px;
}
```

Each successful read replaces the previous sheet. Valid declarations apply
even if another declaration is invalid. An unreadable file leaves the last
sheet in place.

**Write stylesheet** saves the inspected app's effective root tokens for the
current scheme as a `:root` rule in `target/smudge-devtools/theme.css`.
Devtools checks the generated CSS before writing it. If the sheet fails to
parse or reloading it would change a declaration, its value or its priority,
the Live tab shows a diagnostic and the existing file stays untouched.

## What it costs

Nothing, with the feature off: none of this code is compiled in, and no field the devtools read exists. With it on, the panel runs as an app of its own, drawn over the window after the app's frame, and the time its own frame takes is kept apart from the app's frame statistics. Drawing it is kept apart from the present statistics on the CPU renderer only. The GPU renderer draws both in one render, so `PresentStats::raster` includes the panel there. While the panel shows on the CPU renderer, each present copies the whole frame, because the panel is composited in the window's buffer alone. That copy counts in `PresentStats::present`.
