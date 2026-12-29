# If you know immediate mode

<p class="lead">An interface written as a function that runs every frame maps onto Smudge in a few moves. The tree is built once and its bindings rerun, state lives in signals, a write replaces the repaint request, and a drawing goes into a canvas or a widget of your own.</p>

## What changes at a glance

| In a frame function | In Smudge |
|---|---|
| Builds every widget again on every frame | Builds the tree once, when the interface mounts. The closures bound to widget properties rerun, and only on a write to a signal they read. |
| Reads and writes one mutable state struct | Keeps state in signals. A form groups its signals in a struct and passes that struct around as one value. |
| Calls for a repaint after each change | Writes a signal. The frame follows on its own and repaints only what the write reached. |
| Receives a painter on every container, every frame | Offers the `canvas` element for a drawing that reruns on a change, and the `Widget` trait for a new kind of widget. |
| Takes an id per widget so its memory survives the frame | Needs none. A mounted widget keeps its own state, and list rows are keyed by their item. |
| Reaches for a scroll area, a grid, a popup or a second window | Provides `scroll`, `grid`, `overlay` and `modal` as elements of the same tree, and `commands::open` for a window of its own that shares the app's signals. |

The sections after the table take each row in turn.

## A build that runs once

The function of an immediate-mode interface is the frame. It runs from the top as often as the window repaints, and each widget it names exists only while the call runs. Smudge keeps what it is given instead. The build closure runs once, the elements it returns stay mounted in a tree that holds their layout and their last paint, and a frame changes only the parts a write touched.

The frame's role passes to the bindings. A property given a closure instead of a plain value runs once when the widget mounts, records the signals it read, and runs again after any of them is written. What the closure does not read takes no part in the frame.

```rust
let name = RwSignal::new(String::from("Ada"));
let typed = name.clone();
let shown = name.clone();

let greeting = column()
    .child(text_input(typed).accessible_label("Name"))
    .child(label(move || format!("Hello, {}!", shown.get())));
```

The build code above runs once. A keystroke changes the input and writes the signal. The label is the other control that reads that signal, so its binding updates the greeting without rebuilding the column. [Anatomy of a frame](/internals/frame) follows one write from the signal to the pixels it moves.

## State in signals instead of a mutated struct

The mutable struct at the top of the frame function becomes signals. A signal is a value that knows who read it, so a write reruns exactly the closures that read it, and two parts of the interface that read different signals never wake each other.

When several parts of the interface work on the same form, group the signals in a struct and give the struct the actions, as [Signals](/guide/signals#keeping-state-in-a-struct) shows:

```rust
#[derive(Clone)]
struct Draft {
    title: RwSignal<String>,
    body: RwSignal<String>,
}

impl Draft {
    fn clear(&self) {
        self.title.update(String::clear);
        self.body.update(String::clear);
    }
}

let draft = Draft {
    title: RwSignal::new(String::new()),
    body: RwSignal::new(String::new()),
};
let wipe = draft.clone();

let editor = column()
    .child(text_input(draft.title.clone()).accessible_label("Title"))
    .child(text_area(draft.body.clone()).accessible_label("Body"))
    .child(button("Discard").on_press(move || wipe.clear()));
```

Each closure gets its own clone of the struct, and every clone names the same signals. If your app already has a plain model struct, you can keep it. Put the whole struct in one signal. Write it with `update` from a message or a timer and read it with `with`, as [a plain struct in one signal](/guide/signals#a-plain-struct-in-one-signal) shows. A struct of signals wakes only the bindings of the field that changed. One signal wakes every binding that reads it, and each of those then skips its own update when its output did not change. Either is a fair translation.

## A write instead of a repaint request

A change in immediate mode ends by asking for the next frame, because nothing happens without one. In Smudge the write is the whole request. It marks the bindings that read the signal, they run before the frame, and the frame lays out, repaints and presents what they changed. Two writes before the frame cost one frame. When nothing changed, no frame runs and the window sleeps.

```rust
let degrees = RwSignal::new(18.0_f32);
let shown = degrees.clone();

let readout = label(move || format!("{:.1} °C", shown.get()));

degrees.set(21.5);
```

How much of the window this touches depends on what changed. A color repaints its node and skips layout. A text or a size lays the affected part of the tree out again and repaints what moved, and the CPU renderer redraws the damaged rectangles. The GPU renderer redraws the whole frame when a frame is needed. To see those rectangles on screen while an application runs, turn on the [devtools](/guide/devtools) damage tint.

## Drawing without a painter per frame

Nothing hands out a painter each frame, because a typical frame repaints a small part of the window. Use a `canvas` for a drawing that follows state. Its closure paints shapes, paths and text in its own coordinates. It runs again when a signal it read changes or when the canvas moves or resizes. Reading `painter.theme()` also makes it redraw on theme changes. An animating canvas can redraw on every frame:

```rust
let picked = RwSignal::new(false);
let shown = picked.clone();

let swatch = canvas(move |painter| {
    let size = painter.size();
    let color = if shown.get() {
        Color::rgb(80, 150, 255)
    } else {
        Color::rgb(60, 64, 72)
    };
    painter.fill_rect(
        Rect::new(4.0, 4.0, size.width - 4.0, size.height - 4.0),
        Corners::all(8.0),
        color,
    );
})
.width(px(48.0))
.height(px(48.0));
```

A new kind of widget, one that holds state of its own and answers the layout engine, implements the `Widget` trait instead. `measure` answers a measure call, `paint` appends operations when the node is marked, and `semantics` describes the widget to a screen reader. The element around it carries the style, the size and the event handlers, as [Widgets](/guide/widgets#writing-your-own) shows:

```rust
use smudge::core::paint::PaintOp;
use smudge::core::widget::{PaintCx, Widget};

struct Swatch {
    color: Color,
}

impl Widget for Swatch {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: self.color.into(),
        });
    }
}

let swatch = Element::new(Swatch { color: Color::rgb(80, 150, 255) })
    .size(Size::new(48.0, 48.0));
```

Paint coordinates leave out the scroll offsets of the views around the widget, so a scroll moves what it painted without painting it again. Inside the rows of a virtual list they start at the top of the row, so a row is not painted again either when other rows come and go. Between marks, a widget draws nothing. If a custom widget needs to prepare state from its final size, use [`Widget::laid_out`](/guide/widgets#writing-your-own) instead of doing it in paint. The hook runs before paint when the rectangle or content box changes.

A widget with several keyboard targets can report indexed focus stops. The default is zero; ordinary focusable elements still take one stop. `focus_stops` gives the count in reading order. `stop_rect` names each area in content coordinates for scroll reveal, and `key_at_stop` takes only the keys the stop handles. `PaintCx::focused_stop` tells paint which stop has a visible focus ring.

```rust
use smudge::core::geometry::{Corners, Rect};
use smudge::core::input::{Handled, Key, KeyEvent};
use smudge::core::paint::PaintOp;
use smudge::core::theme::ColorToken;
use smudge::core::widget::{PaintCx, Widget};

struct Pair {
    chosen: usize,
}

impl Widget for Pair {
    fn focus_stops(&self) -> usize {
        2
    }

    fn stop_rect(&self, index: usize) -> Option<Rect> {
        (index < 2).then(|| {
            let left = 24.0 * index as f32;
            Rect::new(left, 0.0, left + 24.0, 24.0)
        })
    }

    fn key_at_stop(&mut self, index: usize, event: &KeyEvent) -> Handled {
        if event.pressed && !event.repeat && event.key == Key::Enter {
            self.chosen = index;
            Handled::Yes
        } else {
            Handled::No
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        if let Some(rect) = cx.focused_stop().and_then(|index| self.stop_rect(index)) {
            out.push(PaintOp::StrokeRect {
                rect: rect.translated(cx.content.origin()),
                radius: Corners::ZERO,
                width: 1.5,
                brush: cx.theme.color(ColorToken::FOCUS_RING).into(),
            });
        }
    }
}
```

## Memory without ids

A widget of an immediate-mode interface has no life between frames, so what it remembers, where a scroll sits or whether a menu is open, is stored outside it under an id the call passes. A widget of Smudge is mounted and alive, and its memory is its own. A scroll view keeps its own offset, a dropdown keeps its own open state, and removing the widget from the tree frees the lot. Nothing is passed in, nothing evicts, and no id collides.

Bind a signal only when the application itself reads or sets the value:

```rust
let position = RwSignal::new(0.0_f32);
let to_top = position.clone();

let reader = scroll(
    column().children((0..200).map(|line| label(format!("line {line}")))),
)
.offset(position.clone())
.height(px(320.0));
let back = button("Back to top").on_press(move || to_top.set(0.0));
```

Where the id really earns its keep is a list, and there the key plays its part. A key names the item, not the frame: a key that moves keeps its row, and a row that leaves the list is unmounted with everything it created. `for_each` keeps one child per key of a list, and `virtual_list_keyed` does the same for a list too long to mount at once, as [Dynamic content](/guide/dynamic-content) shows:

```rust
#[derive(Clone)]
struct Note { id: u32, title: String }

let notes = RwSignal::new(vec![
    Note { id: 1, title: String::from("Read the guide") },
    Note { id: 2, title: String::from("Try the tour") },
]);
let listed = notes.clone();

let rows = for_each(
    move || listed.get(),
    |note| note.id,
    |note| label(note.title).padding(px(6.0)),
);
let notebook = column().child(rows.direction(Direction::Column));
```

## The containers are elements too

A scroll area, a grid and a popup are elements in one tree. The window hosts that tree. `scroll` clips and scrolls its content, and can follow its end or scroll sideways as well. `grid` lays its children out on tracks, which is how a form lines its labels up with its fields:

```rust
let side = scroll(
    column().children((0..64).map(|row| label(format!("Row {row}")))),
)
.height(px(200.0));

let form = grid([Track::Px(110.0), Track::Fr(1.0)])
    .gap(Size::new(12.0, 8.0))
    .child(label("Host"))
    .child(text_input(RwSignal::new(String::new())));

let pane = row().child(side).child(form);
```

`overlay` opens an element against the node it is attached to, and writes `false` back to the signal when Escape or a press outside closes it:

```rust
use smudge::core::element::Placement;

let open = RwSignal::new(false);
let toggle = open.clone();

let more = button("More")
    .on_press(move || toggle.update(|open| *open = !*open))
    .overlay(open, Placement::Below, || {
        column()
            .padding(px(8.0))
            .background(ColorToken::SURFACE)
            .border(1.0)
            .border_color(ColorToken::BORDER)
            .child(label("Rename"))
            .child(label("Delete"))
    });
```

`modal` is the dialog form of the same idea, centered over the window with the keyboard held inside:

```rust
let open = RwSignal::new(false);
let ask = open.clone();
let close = open.clone();

let delete = column()
    .child(button("Delete").on_press(move || ask.set(true)))
    .child(modal(open, move || {
        let close = close.clone();
        column()
            .padding(px(16.0))
            .background(ColorToken::SURFACE)
            .accessible_label("Delete the note?")
            .child(label("Delete the note?"))
            .child(button("Keep it").on_press(move || close.set(false)))
    }));
```

The application starts with one window, and everything above lives inside it. `run_with` takes window options, a build closure and an app configuration closure. It runs the interface in that window until it closes. There is no per-window loop to feed. A floating panel can dock into the window, as [Docking](/guide/docking) shows, and a handler can [open more windows](/guide/rendering#opening-more-windows):

```rust
fn main() -> Result<(), PlatformError> {
    let draft = RwSignal::new(String::new());
    run_with(
        WindowOptions::new("Notes", Size::new(640.0, 480.0)),
        move || text_area(draft).placeholder("Write something"),
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
```

## Where to go next

- [Quick start](/guide/quick-start) builds and runs a first window.
- [Signals](/guide/signals) gives the full rules of state and bindings.
- [Widgets](/guide/widgets) tours what the library mounts for you.
