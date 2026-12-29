# Elements and layout

<p class="lead">An interface is a tree of elements. Each element wraps a widget and carries its style, its children and its event handlers. Layout uses flexbox by default and also supports block and grid.</p>

## Building a tree

Most widget constructors return an `Element<W>`, where `W` is the widget type. A few return a builder that implements `IntoElement`. You can pass either to `child` to build a tree:

```rust
use smudge::prelude::*;

let toolbar = row()
    .padding_xy(8.0)
    .gap(8.0)
    .align_items(Align::Center)
    .child(button("Open"))
    .child(button("Save").primary())
    .child(spacer())
    .child(label("Ready"));
```

`panel()` is the plain box every other widget builds on: it has a style and children and draws nothing but its background and border. `column()` and `row()` are panels with a direction, `stack()` layers its children on top of each other, and `spacer()` grows to fill the space between its neighbors.

`child` adds one element, and `children` adds any iterator of them:

```rust
let list = column().children(["Red", "Green", "Blue"].map(label));
```

`style_children` applies patches to direct children in call order, whether you add them before or after a patch. Each patch sees the child's inline style after the preceding patches. Later patches win on the fields they set, so adding a corner radius to a stack's layers preserves their absolute positioning and insets. A child binding still wins when the child mounts. A patch stops at the direct child, including a slot from `show`. It does not reach the content mounted inside that slot.

## Factoring a view into functions

Return `Element<W>` when the caller needs to style the result or use widget-specific methods. For example, `text_input` returns `Element<TextInput>`, and the prelude brings both `TextInput` and `TextInputExt` into scope. Return `impl IntoElement` when the caller only needs to place the result with `child`. In that case the helper sets the styles itself.

```rust
use smudge::prelude::*;

fn email_field(email: RwSignal<String>) -> Element<TextInput> {
    text_input(email)
        .accessible_label("Email")
        .placeholder("you@example.com")
}

fn form_actions(save: impl FnMut() + 'static) -> impl IntoElement {
    row().child(button("Save").primary().on_press(save))
}

let email = RwSignal::new(String::new());
let form = column()
    .child(email_field(email).width(px(240.0)))
    .child(form_actions(|| {}));
```

## Lengths

Sizes take a `Length`. Spacing also accepts fixed lengths and can use [theme tokens](/guide/styling#spacing-tokens):

| Builder | Meaning |
|---|---|
| `px(24.0)` | Logical pixels, scaled by the display's scale factor. |
| `em(2.0)` | Twice the node's computed font size. In `font_size` itself, the multiplier uses the parent's size. |
| `lh(2.0)` | Twice the node's computed line height, for example to reserve two lines of space. This unit is available in builders only, not stylesheets. |
| `pct(50.0)` | Percent of the parent's content box. |
| `Length::Auto` | Sized by the content or the flex rules. The default. |

```rust
let sidebar = column()
    .width(px(240.0))
    .height(pct(100.0))
    .min_width(px(180.0))
    .padding(px(12.0));
```

`size(Size::new(width, height))` sets both dimensions in logical pixels. Use `padding_xy(8.0)` for the same padding on all sides or `padding_xy(Size::new(16.0, 8.0))` for different horizontal and vertical padding. `margin` adds space outside the border.

## Flex layout

A panel lays its children out along its direction, which is a row unless you call `.column()` or use `column()`.

| Method | What it controls |
|---|---|
| `direction(Direction::Row)`, `.row()`, `.column()` | The main axis. |
| `gap(8.0)` or `gap(SpaceToken::MEDIUM)` | Space between adjacent children. A single value sets both axes. Use `Size::new(width, height)` for different fixed pixel values or `Spacing::xy` for tokens on either axis. |
| `align_items(Align::...)` | Cross-axis placement: `Start`, `Center`, `End` or `Stretch`. |
| `align_self(Align::...)` | A child's own cross-axis placement, over its parent's `align_items`. |
| `justify_content(Justify::...)` | Main-axis placement: `Start`, `Center`, `End` or `SpaceBetween`. |
| `wrap(true)` | Lets children wrap onto further lines. |
| `grow(1.0)`, `shrink(0.0)`, `basis(px(120.0))` | How a child takes or gives up space. |

```rust
let header = row()
    .justify_content(Justify::SpaceBetween)
    .align_items(Align::Center)
    .padding_xy(Size::new(16.0, 8.0))
    .child(label("Inbox"))
    .child(button("Compose").primary());
```

## Block layout

`.display(Display::Block)` stacks a panel's children down the page, each as wide as the panel. With `align_items(Align::Start)`, `Center` or `End`, each child keeps its content's width and sits at that edge or in the middle instead.

## Grid layout

`.display(Display::Grid)` lays a panel's children out on a grid. `grid_columns` and `grid_rows` list the tracks, each one sizing a column or a row, and children flow into the cells in order. `grid(columns)` is the shorthand for a panel with its columns set, which is how a form aligns its labels and fields across rows:

```rust
use smudge::core::style::Track;

let name = RwSignal::new(String::new());

let form = grid([Track::Px(110.0), Track::Fr(1.0)])
    .gap(Size::new(12.0, 8.0))
    .child(label("Name"))
    .child(text_input(name));
```

A track is `Px`, `Fr`, `Auto`, `MinContent`, `MaxContent`, or a `MinMax` pair of two of them. A child spans cells with `column_span` and `row_span`, and rows a template does not name size to their content. The guide's [data views](./data-views) page has the full story.

Grid layout is the `grid` feature of `smudge`, which is on by default. An app that turns the default features off, as [Shipping a small binary](./small-binary#grid) describes, names `grid` among its features. Without it `grid` and `Display::Grid` do not exist, so code that uses them does not compile.

## Right-to-left interfaces

Left to right is the default. An app with texts in several languages names them in its options, the one to fall back to first. Smudge shows the first of the person's languages that is among them, and mirrors the whole app when that language is written from right to left. `commands::language()` tells your texts which one it is:

```rust
use smudge::commands;
use smudge::prelude::*;

fn greeting() -> String {
    match commands::language().as_deref() {
        Some("ar") => "مرحبا",
        Some("fr") => "Bonjour",
        _ => "Hello",
    }
    .into()
}

fn main() -> Result<(), PlatformError> {
    run(
        WindowOptions::new("Hello", Size::new(320.0, 160.0)).languages(["en", "ar", "fr"]),
        || column().padding(px(16.0)).child(label(greeting)),
    )
}
```

When the person changes the language while the app runs, the texts and the direction follow, and fields, lists and dialogs keep their state. A split divider or a scroll bar that the person drags at that moment lets go of the pointer. An app that names no languages stays left to right, also on a system in Arabic, because its texts are not Arabic either. It can still read `commands::locale()`, which has the person's languages, the region whose formats dates and numbers take, and the choice of a 12 or 24 hour clock.

The languages come from the settings of Android, for the whole system or for the one app, and from those of the browser. On Linux they come from the variables `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`, and the formats from `LC_ALL`, `LC_TIME` and `LANG`, as they are when the app starts. To see your app in Arabic there, start it with `LC_ALL=ar_EG.UTF-8`. On Windows they are the languages of the display and on macOS the preferred languages, and an app reads them again whenever its window gets the focus. Both take the formats from the first language.

With the `locale` feature the texts lie in a file for each language, and numbers and dates follow it too. See [Languages and formats](./localization).

To choose the direction yourself, call `app.set_writing_direction` in the last closure of `run_with`, as the next example does. It then stays, whatever the language is. `app.set_languages` in that closure replaces the languages of the options. In a right-to-left interface you do not reverse the order of your children. Rows and grid columns begin on the right, and horizontal `Start` and `End` mean the right and left edges. Vertical order does not change.

A subtree inherits its parent's direction unless you set `.writing_direction(...)` on an element. This form keeps the email field left to right while its label and buttons follow the app:

```rust
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowOptions::default(),
        || {
            column()
                .padding(px(16.0))
                .align_items(Align::Start)
                .child(label("Email"))
                .child(
                    text_input(RwSignal::new(String::new()))
                        .placeholder("you@example.test")
                        .width(px(220.0))
                        .writing_direction(WritingDirection::LeftToRight),
                )
                .child(row().child(button("Save").primary()).child(button("Cancel")))
        },
        |app| app.set_writing_direction(WritingDirection::RightToLeft),
    )
}
```

### Logical sides

Use `Edges` when a side should stay physical. Use `EdgeValues::Logical` with `top`, `bottom`, `start` and `end` to follow the node's own writing direction. Per-side padding, margin, border widths and insets accept either form; each property keeps only the last value set, including reactive values. `CornerRadii` names physical corners; `CornerValues::Logical` names the block side first and inline side second, so `start_start` is the top leading corner.

Existing builder calls with typed physical values still work. If an untyped expression becomes ambiguous, specify the physical type (for example, `corner_radii(|| CornerRadii::default())`) or pass `Edges` directly instead of adding `.into()` at a builder call. When constructing a raw style field, convert the physical value with `.into()`.

```rust
use smudge::prelude::*;

let card = panel()
    .padding_edges(EdgeValues::Logical {
        top: 8.0,
        bottom: 8.0,
        start: 16.0,
        end: 6.0,
    })
    .corner_radii(CornerValues::Logical {
        start_start: 12.0.into(),
        start_end: 4.0.into(),
        end_start: 12.0.into(),
        end_end: 4.0.into(),
    })
    .child(label("Starts on the leading edge"));
```

The default `Below`, `Above` and `BelowRect` placement aligns inline start; `After` opens toward inline end and can flip when it runs out of room. `BelowEnd` and `AboveEnd` align inline end. Window corners, manual coordinates, and the coordinates in a `BelowRect` anchor rectangle remain physical.

In a dock, `Zone::Left` and `Zone::Right` stay physical, including in a restored layout. `Zone::Start` and `Zone::End` create a logical row: its first pane stays at inline start, its split ratio follows that pane, and later direction changes move both panes without swapping their identities. Layout saves retain which rows are logical. Existing physical row saves need no migration; code that constructs a `DockNode::Split` directly supplies `inline_order: false` for their previous behavior.

Text in a right-to-left subtree starts at the right, including Latin labels. Writing direction does not translate strings or provide fonts. Choose a family that covers the script, either from the host with the `system-fonts` feature or by [registering your own fonts](./text-and-input#your-own-fonts).

Horizontal scroll views count from the reading start, and controls such as tabs and sliders mirror their horizontal navigation. See [Widgets](./widgets) for the individual controls. Named edges stay physical: left padding, margin, border widths, and absolute insets stay on the left. Use the logical edge forms below when an asymmetric edge should move with the direction.

## Absolute placement

`absolute()` takes a child out of the flow and places it by `inset` against its parent. Use it for badges, overlays inside a panel, and anything that should not push its siblings.

```rust
use smudge::core::style::Edges;

let badge = panel()
    .absolute()
    .inset(Edges { top: px(-4.0), right: px(-4.0), bottom: Length::Auto, left: Length::Auto })
    .size(Size::new(12.0, 12.0))
    .corner_radius(6.0)
    .background(Color::rgb(255, 64, 64));
```

## Pinning a child

`pin_child` keeps one flowing child at a fixed place in its parent, whatever the heights of the children before it. The closure returns the child's index and how far below the top of the content box its top sits, or `None` to leave the children alone. Every layout pass then moves the children together, outside the layout engine: the ones before the pinned child stack upward from it, the ones after it stack downward, edge to edge, so a child that grows pushes its neighbours away in the same frame. This is what keeps the keyed virtual list's anchored row still while rows above it change height.

```rust
let anchor = RwSignal::new(Some((1, 100.0)));
let pinned = anchor.clone();

let rows = column()
    .pin_child(move || pinned.get())
    .child(label("Grows as it wraps"))
    .child(label("Stays 100 pixels down"));
```

The pin moves the children the way a scroll offset does, so do not give the same node a scroll offset as well. A change of the pin alone moves the children without a layout pass.

## Sticky children

`sticky(edge)` lets a child scroll with its siblings until it would leave the [scroll view](./widgets#scroll-view) around it at that edge, and keeps it there while its parent is in view. `Edge::Top` suits the header of a section and `Edge::Bottom` a sum below one. `Edge::Start` and `Edge::End` follow the writing direction, for the first column of something wide:

```rust
let table = scroll(
    row()
        .child(
            panel()
                .background(ColorToken::SURFACE)
                .sticky(Edge::Start)
                .child(label("Name")),
        )
        .child(panel().width(px(900.0))),
)
.axis(ScrollAxis::Horizontal);
```

The nearest box that scrolls counts, whichever way it scrolls. The child stays inside the content box of its parent, so the far edge of the parent pushes it out of the view. A child right in the scroll view has no such limit.

The child keeps its place in the layout, and nothing is laid out or painted again while it sticks. Where it shows is also where it takes the pointer and where a screen reader finds it. Among the children of one parent, the sticky ones paint above the others, in their own order. The Tab order and the reading order stay those of the children. When the focus moves to a row, the view scrolls it clear of the header of its section.

Outside a scroll view, and on an absolutely positioned child, `sticky` does nothing.

## Clipping and hiding

`clip(true)` clips children to the panel's padding box, following its corner radius when it has one ([Styling](./styling)). `overflow(Overflow::Scroll)` clips the same way and also makes the panel a scroll container: as a flex item it shrinks to the space it is given instead of growing to its content, which is what the scroll view and the virtual lists use, so a list with `grow(1.0)` in a column fills what is left of it. `hidden(true)` removes a node from layout and paint while keeping it mounted, so its state survives; bind it to a signal to toggle visibility cheaply. To mount and unmount instead, use [`show`](./dynamic-content).

## What layout costs

Layout runs only in frames where something that affects size changed: text, a length, a child added or removed. A change of color, border color or radius repaints the node and skips layout entirely. When layout does run, only the parts of the tree whose size inputs changed are measured again.
