# Data views

<p class="lead">Some content outgrows a column of children. A form aligns labels with fields across rows, a settings page folds into sections, a file picker walks a tree, and a table sorts and selects a hundred thousand rows. The views here hold the mechanics, and the data stays yours.</p>

## Grid layout

`grid(columns)` is a panel laid out on a grid. Each track sizes one column, and children flow into the cells in order, two per row here:

```rust
use smudge::core::style::Track;
use smudge::prelude::*;

let name = RwSignal::new(String::new());
let email = RwSignal::new(String::new());
let name_field = name.clone();
let email_field = email.clone();

let form = grid([Track::Px(110.0), Track::Fr(1.0)])
    .gap(Size::new(12.0, 8.0))
    .child(label("Name"))
    .child(text_input(name_field))
    .child(label("Email"))
    .child(text_input(email_field));
```

A track is one sizing function. `Track::Px` fixes the column, `Track::Fr` shares the space that is left among the fr tracks, and `Auto`, `MinContent` and `MaxContent` fit the content. `Track::MinMax` pairs a minimum with a maximum, which is how a column stays useful across widths:

```rust
let content = grid([
    Track::MinMax(TrackSize::Px(160.0), TrackSize::Fr(1.0)),
    Track::Fr(3.0),
]);
```

A child spans more than one column or row with `column_span` and `row_span`. Rows a template does not name size to their content, and both templates are bindings, so a template can come from a signal like any layout property:

```rust
let form = grid([Track::Px(110.0), Track::Fr(1.0)])
    .child(label("Account").column_span(2))
    .child(label("Name"))
    .child(text_input(name));
```

## Collapsible sections

`collapsible(open, header, content)` folds its content away under a header. The header is a row with a disclosure triangle in front of the header you give it, and a press, Enter or Space toggles `open`. Right opens and Left closes in left-to-right sections. The keys swap in right-to-left sections. While `open` holds, the content mounts below the header, and a closed section holds no content at all, so it costs nothing:

```rust
let advanced = RwSignal::new(false);
let section = collapsible(
    advanced,
    label("Advanced"),
    || column()
        .child(label("Expert settings live here"))
        .child(label("Each section folds on its own")),
);
```

A screen reader hears the header as a button whose expanded state follows `open`.

## Trees

`tree_view(roots, children, key, estimate, row)` shows a tree of nodes as rows in a virtual list, so a tree of a hundred thousand nodes mounts only the rows near the viewport. `row` builds a row from its node and its depth, which an application uses to indent:

```rust
use std::rc::Rc;
use smudge::prelude::*;

#[derive(Clone)]
struct Node {
    id: u64,
    name: String,
    children: Vec<Node>,
}

let tree: RwSignal<Rc<[Node]>> = RwSignal::new(Rc::from(vec![Node {
    id: 1,
    name: String::from("src"),
    children: vec![Node {
        id: 2,
        name: String::from("main.rs"),
        children: Vec::new(),
    }],
}]));

let roots = tree.clone();
let view = tree_view(
    move || roots.get().clone(),
    |node| Rc::from(node.children.as_slice()),
    |node| node.id,
    24.0,
    |node, depth| label(format!("{}{}", "  ".repeat(depth), node.name)),
)
.height(px(320.0));
```

The nodes of a closed branch are never asked for: `children` runs for a node only while the node is open, so a lazy model loads a branch when the user unfolds it and pays for nothing before that. The rows come out in depth-first order, and the flattening is a memo, so a fold re-walks the tree once.

The view keeps its own state and hands it back: `view.expanded()` holds the keys of the open nodes, and `view.selected()` the key of the picked one.

```rust
let opened = view.expanded();
let picked = view.selected();
```

A press on a row picks it, and so do Enter, Space and each move with the keys. `on_activate` runs with the key of a row that the user opens with Enter or a double click, as in a [table](#the-list-of-a-dialog). The forward arrow opens a closed row or moves to its first child. The backward arrow closes an open row or moves to its parent. These are Right and Left in a left-to-right tree and Left and Right in a right-to-left tree. Up, Down, Home and End walk the mounted rows. The whole tree is one Tab stop, which lands on the row with the roving focus, or the picked one, or the first.

The backward arrow goes to the parent the row has now, even if the row moved between branches while it was on screen. The parent can be thousands of rows away: the tree scrolls to it and focuses it. On a closed root the arrow moves nothing.

An arrow asks for the focus once. If the user moves the focus somewhere else first, or the destination leaves the tree, the request ends. A focused row that leaves the viewport or a closed branch gives up the focus and does not take it back when it returns, so typing in a nearby field is safe while the tree changes. Tab is how the user comes back.

## Tables

`table(columns, rows, key, cell)` shows rows of data as a scrollable table under a header. Each `Column` names its title, its starting width, its minimum width, its alignment, and whether pressing its header may sort:

```rust
use std::rc::Rc;
use smudge::prelude::*;

#[derive(Clone)]
struct File {
    name: String,
    size: u64,
}

let files: RwSignal<Rc<[File]>> = RwSignal::new(Rc::from(vec![
    File { name: String::from("main.rs"), size: 4096 },
    File { name: String::from("guide.md"), size: 512 },
]));

let listed = files.clone();
let view = table(
    [
        Column::new("Name", 220.0, 80.0, Align::Start, true),
        Column::new("Size", 90.0, 60.0, Align::End, false),
    ],
    move || listed.get().clone(),
    |file| file.name.clone(),
    |file, column_index| {
        if column_index == 0 {
            label(file.name.clone()).max_lines(Some(1))
        } else {
            label(format!("{} kB", file.size / 1024))
        }
    },
)
.height(px(400.0));
```

The rows are keyed exactly as a keyed virtual list keys them, and only the rows near the viewport mount, so the table scrolls a hundred thousand rows as easily as twenty. All rows have the same height, 28 logical pixels unless `.row_height(height)` sets another, and they grow with the text size that the person wants. The header takes its height and its lines [from a stylesheet](./themes#change-the-sizes-of-a-control).

A drag on a header cell's right edge resizes its column, never below its minimum. Pressing a sortable header cycles its sort through ascending, descending and none. The table never reorders the rows: it writes the column and the direction to `view.sort()`, and the application sorts its rows to match before the next frame. `view.selection()` holds the keys of the selected rows, and `view.widths()` holds the widths the user dragged, which an application can persist:

```rust
let by = view.sort();
let picked = view.selection();
let widths = view.widths();
```

When restoring saved widths, write them in column order. Missing widths use the corresponding columns’ starting widths. A resize saves the new width and fills any missing widths before it. Widths beyond the last column are kept in the signal but do not affect layout. An explicit zero still starts a resize at zero and leaves a 16-pixel target on screen.

A press selects its row. With `.multiple(true)`, Ctrl or Cmd toggles one row, and Shift adds the rows between the anchor and the target. A row press or an arrow, page, Home or End move without Shift anchors its destination. Space sets it at the row it toggles. The anchor follows its row's key when the application reorders the table. If that key is gone, a Shift press or move starts a new range at its target. Without multiple selection, choosing a row replaces the selection, and so does each move with the keys.

Up and Down walk the current row order without wrapping. Page Up and Page Down move by a page, Home and End go to the ends, and Space toggles the focused row. The whole table is one Tab stop. Keyboard moves reveal their destination if it is outside the viewport.

### The list of a dialog

`on_activate` runs with the key of a row that the user opens, with Enter or a double click. Without it Enter goes on to the handlers around the table. A screen reader selects a row with a press, and then opens it with Enter. In a table without a selection its press opens the row.

`Column::fill` lets a column take the space that the others leave, but never less than its minimum. Several such columns share the space. A drag on the edge of the column ends that and gives it a width of its own. Until then `view.widths()` holds an infinite width for it, so filter those out before you save the widths in a format without infinity.

`.header(false)` hides the header. A screen reader still hears the titles.

```rust
let view = table(
    [
        Column::new("Name", 220.0, 80.0, Align::Start, false).fill(),
        Column::new("Size", 90.0, 60.0, Align::End, false),
    ],
    move || listed.get().clone(),
    |file| file.name.clone(),
    |file, column_index| {
        if column_index == 0 {
            label(file.name.clone()).max_lines(Some(1))
        } else {
            label(format!("{} kB", file.size / 1024))
        }
    },
)
.header(false)
.on_activate(|name| println!("opens {name}"))
.height(px(400.0));
```

### The focused row

`view.focused()` holds the key of the row the keyboard focus sits on. Write `Some(key)` to move the focus to a row, however far away it is:

```rust
let focused = view.focused();
focused.set(Some(String::from("guide.md")));
```

Each write scrolls the row into view and focuses it once, so the user can scroll away afterwards. A write made before the first layout waits for it. The newest write or user move of the focus wins, and an open dialog that traps the focus keeps it. Writing `None` cancels a request that is still waiting and leaves the focus where it is. A key that no row has asks for nothing, and a request ends when its row is removed, so a row added later under that key does not take the focus. The signal keeps its key after the focus leaves the table, but only as a record. A row that scrolls away and back does not take the focus, and Tab enters at the selected row, or else at the row that had the focus last, or else at the first row that shows. A selected or last focused row that has scrolled far away does not count.

### A table to read

A table that only shows data needs no selection. Turn it off, and make the rows as tall as their cells or a finger need:

```rust
let view = table(
    [
        Column::new("Day", 140.0, 80.0, Align::Start, false),
        Column::new("Slept", 90.0, 60.0, Align::End, false),
    ],
    move || nights.get().clone(),
    |night| night.day.clone(),
    |night, column_index| {
        if column_index == 0 {
            label(format!("{}\n{}", night.day, night.note)).max_lines(Some(2))
        } else {
            label(format!("{} h", night.hours))
        }
    },
)
.selectable(false)
.row_height(48.0)
.accessible_label("Nights")
.height(px(400.0));
```

A press then only moves the focus, Space goes on to your own handlers, and a screen reader hears no word about a selection. The keys that move, the counts and the single Tab stop stay the same. `view.selection()` keeps what it held, and the table neither writes nor reads it.

`.accessible_label(name)` names a table for a screen reader, which says the name before the rows.

## Charts

`chart` draws data that is all there as lines, areas, bars, points or a pie. Its closure returns the series, each with a name and its values, and runs again when a signal that it reads changes:

```rust
use smudge::prelude::*;
use smudge::widgets::chart::{Axis, Chart, ChartExt, ChartKind, Series, chart};

fn sales() -> Element<Chart> {
    let year = RwSignal::new(vec![12.0, 19.0, 15.0]);
    chart(move || {
        vec![
            Series::new("Online", year.get()),
            Series::new("In shops", [8.0, 7.0, 11.0]),
        ]
    })
    .kind(ChartKind::Bar)
    .x_axis(Axis::new().labels(["April", "May", "June"]))
    .y_axis(Axis::new().title("Sales").format(|value| format!("{value} €")))
    .accessible_label("Sales by month")
    .height(px(280.0))
}
```

`Series::new` puts the values at the places 0, 1, 2 and so on, which `Axis::labels` names. `Series::points` takes pairs of numbers for an axis with a scale of its own. A value that is infinite or not a number leaves a gap in a line and has no bar. For a pie, the values of a series add up to its slice. Bars and areas start at zero, because their length is what a reader compares. Numbers without a `format` are plain, unless `.locale` gives the chart [the language of the app](./localization#number-fields-and-charts).

The numbers along an axis are round, and labels that have no room are left out, so they never overlap. `Axis::format` writes them for a unit, a date or a language, also in the tooltip. An axis follows the data unless you set an end of it with a `Scale`:

```rust
use smudge::prelude::*;
use smudge::widgets::chart::{Axis, ChartExt, ChartKind, Scale, Series, chart};

let trees = chart(|| {
    vec![
        Series::points("Oak", [(3.0, 1.2), (8.0, 4.5), (21.0, 9.8)]),
        Series::points("Birch", [(2.0, 1.9), (9.0, 7.1)]).color(ColorToken::SUCCESS),
    ]
})
.kind(ChartKind::Scatter)
.x_axis(Axis::new().title("Age"))
.y_axis(Axis::new().title("Height").scale(Scale::new().start(0.0).end(12.0)));
```

A mouse, a pen or a finger over the chart shows the values there. The chart also takes the focus. The left and right arrow keys then go from value to value, Page Up and Page Down go ten further, Home and End go to the ends, and Escape hides the values. Only the crosshair and the tooltip repaint, and the plot stays as it was drawn. In a window that reads from right to left, the chart starts at the right.

Assistive technology hears a group with the name you give it and the data as a table in it, fifty rows at a time. The values that a key moves to are announced. The table takes its headings from the names of the series and the titles of the axes, so set those in the language of your app. Without them they are the words "Series", "X", "Y", "Value" and "Share".

The first eight series have the theme colors `--chart-1` to `--chart-8`. Neighbors among them differ for people who do not see all colors, and each has a contrast of at least 3 to 1 with the surface in the light and the dark theme. A series after those has the color of muted text, so put small series together before you show nine. A chart of two series or more names them in a legend, and the points of up to four series also differ in their shape. `Series::color` sets a color of your own, and a stylesheet can change them all:

```css
:root { --chart-1: #6a4ce2; --chart-2: #a87200; }
chart-plot { font-size: 11px; }
```

A chart is 240 pixels high unless you give it a height. A line has at most four points for each pixel column, however many values it has. Every bar and every point is drawn, so show hundreds of them and not thousands.

## A live chart

`live_line` draws a signal while it is measured, such as a pulse or the load of a machine. The samples live in a `LiveSeries`, which keeps the newest ones and forgets the oldest. It belongs to the thread of the user interface and lives as long as you keep a handle to it, also after the view that made it is gone. That thread is busy with drawing, so a thread that measures sends its samples through a channel:

```rust
use smudge::core::channel::channel;
use smudge::prelude::*;
use smudge::widgets::chart::{LiveSeries, live_line};

fn pulse() -> Element<Panel> {
    let series = LiveSeries::new(600);
    let samples = series.clone();
    let sender = channel(move |batch: Vec<f32>| samples.extend(&batch));
    std::thread::spawn(move || measure(sender));

    let empty = series.clone();
    column()
        .child(live_line(&series).accessible_label("Pulse").height(px(160.0)))
        .child(show(move || empty.is_empty(), || label("Nothing measured yet")))
}
```

Here `measure` is your own code, which sends a `Vec<f32>` whenever it has new samples. The width of the chart holds as many samples as the series keeps, here ten seconds of sixty samples each, and the newest one is at the right edge. The chart takes no size of its own, so give it a height. It is blank as long as the series is empty, and the label beside it says why.

`push(None)` leaves a gap in the line, for example while a sensor has lost its signal. A value that is infinite or not a number does the same. `latest()` is the newest sample for a label that shows the number, and `clear()` forgets all samples.

The values from the bottom to the top follow the samples that the chart shows. They end at round numbers, grow as soon as a sample lies outside, and shrink once the samples use less than half of them, so one outlier matters only until it has left the chart. A constant signal runs through the middle. Set the values yourself when they have a meaning of their own:

```rust
use smudge::widgets::chart::{LiveLineExt, LiveSeries, live_line};

let load = LiveSeries::new(120);
let chart = live_line(&load)
    .range(0.0..=100.0)
    .line_width(1.5)
    .height(px(80.0));
```

Drawing a frame costs what the chart is wide and not how many samples it holds. The line has at most four points for each pixel column, the first, the lowest, the highest and the last sample there, so a peak of one sample still shows. Each gap adds a few points, and so does each place where the line leaves a range you set. The chart also reads every sample it holds in each frame, which is quick for thousands of them and slow for a million. A line that goes up and down in every column costs several times as much as a calm one, so show seconds of a fast signal and not minutes. All samples that arrive between two frames share one repaint of the chart, and its neighbors do not repaint. A chart that is `hidden` causes no frames, but one that is scrolled out of view does. Without new samples the chart asks for no frame, apart from one within a second after the last sample that paints nothing and serves assistive technology. On Android every repaint makes a new path, which the system draws in full.

The line has the `color` of the style name `live-line`, which is the accent color unless a stylesheet changes it. A stylesheet can also set `stroke-width`, `stroke-linecap` and `stroke-linejoin`. `line_width` is an inline value for `stroke-width`, so it wins over a normal rule for the same state. Assistive technology hears an image with the name you give it and the newest value. The value changes at most once a second and is not announced.

## Building a view before the app

A tree or a table does not have to be built inside the app's build closure. One built before `App::new` starts following its data when the app mounts it, and behaves as if the closure had built it. The app that mounts the view owns it from then on. Removing the view stops its updates and releases what its callbacks captured. The keyed lists do not make this promise, so build those inside the app.
