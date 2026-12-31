# Widgets

<p class="lead">Smudge ships a small set of widgets, each built from the same panel and label every application can use. They are styled with theme tokens, so a theme switch repaints them with no extra code.</p>

For a workspace users can rearrange, see [Docking](/guide/docking).

## Containers

| Widget | What it does |
|---|---|
| `column()` | Lays children out top to bottom. |
| `row()` | Lays children out horizontally in writing order. |
| `stack()` | Layers children on top of each other in the same box. A child that sets its own `inset` is placed by it instead. |
| `spacer()` | Takes the leftover space on the main axis, pushing its neighbors apart. |
| `panel()` | The plain box: style, children, no behavior. |

All of them are elements, so every builder from [Elements and layout](./layout) and [Styling](./styling) applies.

## Button

```rust
use smudge::prelude::*;

let saves = RwSignal::new(0_u32);
let save = saves.clone();

let actions = row()
    .gap(8.0)
    .child(button("Cancel"))
    .child(button("Save").primary().on_press(move || save.update(|n| *n += 1)));
```

`button(text)` is a focusable panel with a label, hover and pressed colors, and the button role for screen readers. `.primary()` switches it to the accent colors. It activates on a pointer press, and on Enter or Space while it has keyboard focus.

## Label

```rust
let title = label("Settings").font_size(22.0);
let status = label(move || format!("{} unread", unread.get()));
```

A label shows one string, plain or bound to a closure. It wraps to the width its parent gives it, or stays on one line and leaves out its start, its middle or its end with [`truncate`](./text-and-input). See [Text and input](./text-and-input) for sizes and fonts, and for `rich_text`, which mixes weights, slants, colors and links in one paragraph.

## Text input

```rust
let name = RwSignal::new(String::new());

let field = text_input(name.clone())
    .width(pct(100.0))
    .height(px(32.0))
    .padding_xy(Size::new(8.0, 6.0))
    .placeholder("Your name")
    .border(1.0)
    .border_color(ColorToken::BORDER);
```

The input is bound both ways: typing writes the signal, and writing the signal from elsewhere replaces the text. A multi-line editor exists too: see [Text and input](./text-and-input) for `text_area`.

## Images

Run the desktop gallery to try the loader with the bundled PNG, GIF and SVG
assets, a missing file, and an illustrated Markdown field note:

```sh
cargo run -p smudge --example images --features image-gif,image-svg,markdown
```

Enable the `image` feature to load PNG files through `smudge::image`.
Start a load in a view builder or an event handler. The loader returns an
`ImageSource` immediately, which you can hand directly to the `image`
widget. The background shows during loading. Read the source's state to
make a failure look different from a load still in progress.

```rust
use smudge::image::{LoadState, load_image};
use smudge::prelude::*;

let build = || {
    let avatar = load_image("assets/avatar.png");
    let status = avatar.clone();
    image(avatar)
        .width(px(96.0))
        .height(px(96.0))
        .background(move || match status.state() {
            LoadState::Failed(_) => Color::rgb(126, 42, 48).into(),
            _ => Color::rgb(48, 50, 56).into(),
        })
};
```

`ImageSource::state()` reports `Loading`, `Ready(Image)` or `Failed(ImageError)`.
`ImageSource::image()` returns the ready pixels, or `None` while loading or
failed. Either read updates a reactive binding when the result arrives.
If you already have encoded data, pass a slice or move a `Vec<u8>` into
`load_image_bytes` instead of naming a file:

```rust
use smudge::image::load_image_bytes;
use smudge::prelude::*;

fn picture_from_bytes(bytes: Vec<u8>) -> impl IntoElement {
    image(load_image_bytes(bytes))
}
```

### Large images and previews

Use `load_image` or `load_image_bytes` when you need the original pixel grid. These loaders return `TooLarge` rather than reducing the resolution. Use `load_image_preview` or `load_image_bytes_preview` for display when the original pixels are not needed. A preview reduces the raster only if necessary to fit the retained pixel budget. It still lays out as if it had the original dimensions.

```rust
use smudge::image::load_image_bytes_preview;
use smudge::prelude::*;

fn preview_from_bytes(bytes: Vec<u8>) -> impl IntoElement {
    image(load_image_bytes_preview(bytes))
}
```

Once the load is ready, `Image::natural_size()` reports the dimensions used for layout, in physical pixels. `Image::width()` and `Image::height()` report the stored dimensions, which are the ones to use when indexing pixels. An app with a pixel inspector or a zoomable viewer can show a preview first and then load the original separately.

### Images at the size they are drawn

A grid of thumbnails does not need the pixels of whole photos. `load_image_display` and `load_image_bytes_display` give an image that is decoded for the size it is drawn at, and `display_image` shows it:

```rust
use smudge::display_image;
use smudge::image::load_image_display;
use smudge::prelude::*;

fn thumbnail(path: &str) -> impl IntoElement {
    display_image(load_image_display(path))
        .width(px(120.0))
        .accessible_label("Holiday photo")
}
```

Without a width or a height, the element takes the natural size, which is known from the header before any pixels are. With only one of them, the other follows the proportions of the image. An image is never decoded larger than its natural size.

The decoded sizes come in steps, each about 1.4 times the one below, and the element shows the smallest step that covers it. So a small change of the size often costs nothing. When an element outgrows its step, the image is decoded again on a background thread, and the old pixels stay until the new ones are ready. A zoom that passes through many sizes decodes only the first one and the last one. Every such decode reads the file again, so load a photo that people zoom all the time with `load_image_preview` instead.

Clones of a `DisplayImage` share one source. Each element that shows it has its own size, so a thumbnail and a large view of the same photo can stand side by side. For a widget of your own, call `DisplayImage::view`, tell the view its size with `set_drawn_size` and draw what `image` returns.

### SVG on desktop and the web

SVG bytes go through `load_svg_bytes` on both desktop and wasm, with
`image-svg` enabled. Pass the longest side in logical pixels. Embed the
document with `include_bytes!` or fetch its bytes in the application. Here a
literal stands in for the file:

```rust
use smudge::image::load_svg_bytes;

const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#;

let build = || image(load_svg_bytes(ICON, 24.0))
    .width(px(24.0))
    .height(px(24.0))
    .tint(ColorToken::ACCENT);
```

`tint` draws the icon in a theme color, ignoring its original RGB while
keeping its alpha coverage. The image alpha multiplies the tint alpha.
Theme tokens resolve when the widget paints, so a theme switch recolors
the same decoded image without loading or laying it out again. The color
can also be a reactive closure returning `ColorValue`. Without `tint`,
the source keeps its original colors.

SVG text and image references are not rendered on either target. Convert
text to vector paths when it must appear inside the artwork.

### Formats and scale

PNG is the default decoder of the loader. Enable `image-jpeg` for JPEG,
`image-gif` for GIF, `image-webp` for lossy and lossless WebP,
`image-ico` for ICO icons, or `image-svg` for sized SVG. Animated GIF,
animated PNG and animated WebP play while a mounted widget's image binding
reads the source, and stop after the number of plays the file asks for.
If a binding returns `None` without reading the source, its pending timer
can fire once. Other widgets reading the same source keep playing.
Clones of one source share its playback position. Each app that shows the
source advances it with one timer, however many of its widgets display it,
and follows its own reduced motion setting. Load the image again when a copy
should play on its own. The two sources still share the decoded frames.
Reduced motion shows the still image and pauses playback. For an animated
PNG that is its default image, which may lie outside the animation, and for
the other formats it is the first frame. An ICO file holds several sizes of one icon, and the
loader shows the largest. Each format is recognized by its leading bytes and
decodes under the same size limits as the others.

For SVG, pass the longest side in logical pixels. The loader preserves the
aspect ratio and requests a new raster when that size in physical pixels
changes. This desktop example fixes the layout size of a square icon:

```rust
use smudge::image::load_svg;
use smudge::prelude::*;

let build = || image(load_svg("assets/save.svg", 24.0))
    .width(px(24.0))
    .height(px(24.0));
```

`load_svg_bytes` takes the same size for a document held in memory. Its render is cached by content, length and pixel size: equal bytes at the same size are ready at once, and the same bytes at another size render again.

### Workers, cache and the web

Desktop workers read files and decode images. A file load starts in
`Loading` even when cached. The worker opens the path and checks that the
handle names a regular file. A target that opens but is not a regular file,
such as a named pipe, reports `Unreadable`. A missing target, including that
of a dangling symbolic link, reports `NotFound`. On Unix it opens without waiting for a FIFO
writer. On other systems an open can block, which holds up that worker but
not the UI thread. It uses the same handle to read the bytes and checks the file again
after reading. If it detects a change, it does not cache the result.

On Unix the cache compares the device, inode, size, modification time and
change time, including subsecond timestamps when the filesystem supplies
them. These checks usually catch a replacement by rename or a rewrite with the old
size and modification time. On other systems, such as Windows, the cache
compares only size and modification time, so an edit that preserves both may reuse old pixels.
The loader does not watch files. A byte cache hit is ready immediately.
Every byte load hashes its full input, so keep and clone one source for a
large asset you show repeatedly.

The cache is shared inside one application, including across remounts.
Concurrent requests for the same image share one decode. It retains up to
64 MiB of decoded pixels by default. Set a different budget with
`smudge::image::set_cache_capacity(bytes)` from an application builder or
configure callback. The budget does not count pixels still held outside the
cache by a live source or renderer.

When the cache is full, a new image replaces the least recently used images
that no source holds, and never one that a source still holds. Lowering the
budget trims the cache at once in the same order, and then releases held
images too if the budget requires it. Their sources keep the pixels, and new
loads of the same image still share them. With a budget of zero, images are
shared only while a source holds them.

In the browser, pass raster or SVG bytes from a bundled asset or data your
app fetches. The loader does not fetch URLs or read local paths, so
`load_svg` reports `Unreadable` there. Use `load_svg_bytes` instead. The
browser processes one queued decode or SVG render per frame on the UI
thread, in the order you requested them. Each animated image is one queued
decode, including all its frames. Requests whose sources are all dropped
before their turn, such as thumbnails scrolled out of view, are discarded
together with their bytes and take no frame from the images still wanted.

### Drawing and sizing

`image(source)` draws into its content box. Background, border and padding
work as they do on a panel. Without an explicit size, the widget measures
the decoded pixel dimensions divided by the window scale. With only one
axis fixed it keeps the aspect ratio, and with both fixed it stretches.
A column with `align_items(Align::Start)` keeps the image's natural size
instead of stretching it across the column. `corner_radius` and
`corner_radii` round the image within its content box. The pixels stretch
over the same rectangle, and rounding changes only the coverage at the corners.

For pixels you supply yourself, use `smudge::core::image::Image`. Pass an
`Option<Image>` or a reactive closure returning one. Use
`Image::from_straight_rgba` for straight RGBA8
and `Image::from_premultiplied_rgba` for RGBA8 that is already multiplied by
alpha. They return an error if a side is zero or the buffer length is wrong.

See [Markdown](./markdown#images) for an application-supplied image resolver
and [Known limits](/reference/limits) for the loader's size and format caps.

## Scroll view

```rust
let log = scroll(
    column().children((0..200).map(|line| label(format!("line {line}")))),
)
.height(px(300.0));
```

`scroll(content)` clips its content to its own box and scrolls it vertically with the wheel, a touchpad or a finger, and shows a thumb along its reading-end edge while the content does not fit. Dragging the thumb scrolls the view, and a press on the track beside it scrolls one page toward the press. The scrollbar sits on the right in left-to-right views and on the left in right-to-left views. It takes presses along that edge, eight logical pixels wide unless [a stylesheet changes that](./themes#change-the-sizes-of-a-control), and leaves the keyboard focus where it was, so dragging it does not take the focus out of a field. Scrolling does not repaint the content: the rows keep their paint and only move, so a scroll stays cheap however many rows it moves.

**With a finger** there is no bar to hold. The scrollbar shows while a finger scrolls the view and fades out 0.8 seconds after the last movement, and every finger goes through it to the content. Views inside each other show only the bars of the one that moves. A view that your code or a screen reader scrolls shows no bar after a finger. The last pointer decides, so a laptop with a touch screen has both: once a mouse or a touchpad moves or scrolls, the bars are back and stay, and when a finger takes over again, they wait the same 0.8 seconds before they fade. An app on Android starts without them, and so does one in a browser on a device whose main pointer is a finger. When the system asks for reduced motion, the bar goes without a fade.

| With a mouse | While a finger scrolls | With a finger at rest |
|---|---|---|
| ![A list with a scrollbar at its right edge](/scrollbar-mouse.png) | ![The same list further down, with its scrollbar](/scrollbar-finger.png) | ![The list at the same place without a scrollbar](/scrollbar-rest.png) |

While the bar is away it has the class `idle`, and the view itself makes it transparent, so an `opacity` that your stylesheet gives to every scrollbar counts only while the bar shows. This rule keeps the bars in view for a finger too:

```rust
use smudge::core::stylesheet::Stylesheet;

let sheet = Stylesheet::parse("bars.css", "scrollbar.idle { opacity: 1 !important; }");
```

When Tab, `autofocus()`, a focus restored after a remount, a focus trap handing the focus back, or `App::request_focus` moves the keyboard focus to a node the view hides, the view scrolls just far enough to show that node at its nearest edge, and every scroll view around it does the same. A node taller or wider than the view is shown from its top or its horizontal reading start. A click that focuses a node scrolls nothing, because the node is already under the pointer. When Tab enters a scrolled virtual list, the list goes to its first row and the focus starts there, as in a list that has all of its rows. Shift+Tab enters at the last row. If no row near that end takes the focus, the list stays where it is and the focus goes to a row that it shows.

To control the position from your own state, bind it to a signal with `ScrollExt::offset`:

```rust
use smudge::widgets::ScrollExt;

let offset = RwSignal::new(0.0_f32);
let to_top = offset.clone();

let view = scroll(long_content)
    .offset(offset.clone())
    .height(px(300.0));
let top = button("Back to top").on_press(move || to_top.set(0.0));
```

The view writes the clamped position back to the signal after it paints, so the signal always reads what is on screen.

For a view that keeps up with content growing underneath it, `ScrollExt::follow_end` pins the view to the end:

```rust
use smudge::widgets::ScrollExt;

let follow = RwSignal::new(true);

let log = scroll(output_lines).follow_end(follow).height(px(300.0));
```

While the signal is true, the view shows the end of the content and stays there as lines arrive, which is what an output log wants. Scrolling up writes false, so the reader can look back in peace. Scrolling back to the end or setting the signal to true pins it again. A focus move that scrolls the view up to show the focused node writes false too.

A minimap or a set of markers beside the scrollbar needs to know where each part of the content lands. `on_layout` runs with a node's rectangle after a layout pass that moved or resized it:

```rust
let tops = RwSignal::new(Vec::<f32>::new());

let section = column()
    .child(label("Chapter two"))
    .on_layout(move |rect| tops.update(|tops| tops.push(rect.y0)));
```

The rectangle leaves out the scroll offsets of the views around the node, so scrolling runs nothing, and the distance between two nodes inside a view is their distance in its content. A signal the handler writes lands in the same frame. If it moves another node, layout and the handlers run again. Smudge caps these rounds to stop a layout feedback loop.

A custom widget can implement `Widget::laid_out` for work that depends on the actual content box, such as updating an editor's wrap width before it paints. This hook also runs when padding changes but the outer rectangle does not. An element's `on_layout` handler does not replace the widget hook:

```rust
use smudge::core::geometry::Rect;
use smudge::core::paint::PaintOp;
use smudge::core::widget::{PaintCx, Widget};

#[derive(Default)]
struct InsetMarker {
    content: Rect,
}

impl Widget for InsetMarker {
    fn laid_out(&mut self, _rect: Rect, content: Rect) {
        self.content = content;
    }

    fn paint(&self, _cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: self.content,
            radius: Corners::ZERO,
            brush: Color::rgb(48, 99, 190).into(),
        });
    }
}

let marker = Element::new(InsetMarker::default()).padding(px(6.0));
```

### Headers that stay in view

`sticky(Edge::Top)` keeps an element at the top of the scroll view while the rest of its parent scrolls past. Give each section a parent of its own, so the end of a section pushes its header out and the next header takes its place:

```rust
let section = |name: &str, people: &[&str]| {
    let header = panel()
        .padding(px(6.0))
        .background(ColorToken::SURFACE)
        .sticky(Edge::Top)
        .child(label(name.to_owned()).font_weight(600));
    let rows = people.iter().map(|person| label(person.to_string()).padding(px(6.0)));
    column().child(header).children(rows)
};

let contacts = scroll(
    column()
        .child(section("A", &["Ada", "Alan", "Anita"]))
        .child(section("B", &["Barbara", "Blaise"])),
)
.height(px(120.0));
```

A sticky element paints above its siblings and takes the presses there, so give it a background. A label paints none, so put it into a panel. [Layout](./layout#sticky-children) describes the other edges and what the focus and a screen reader do. The virtual lists mount only the rows in view, so a header in one of their rows leaves with its row.

### Scrolling sideways

`ScrollExt::axis` makes a view scroll sideways, for timelines, wide tables or code that does not wrap, or both ways, for a canvas or a grid:

```rust
use smudge::widgets::{ScrollAxis, ScrollExt};

let across = RwSignal::new(0.0_f32);

let timeline = scroll(row().children((0..48).map(|slot| label(format!("Slot {slot}")).width(px(80.0)))))
    .axis(ScrollAxis::Horizontal)
    .horizontal_offset(across.clone())
    .height(px(40.0));
```

A view that scrolls sideways lays its content out at the content's own width, and at least the view's, so narrow content still fills it, and shows a second thumb along its bottom edge that drags and pages like the first. `ScrollAxis::Both` scrolls both ways, and its two scrollbars stop short of the corner where they would meet. `offset` binds the vertical position, as before, and `horizontal_offset` binds the horizontal one. A horizontal offset of zero shows the reading start, which is the right edge of the content in a right-to-left view. Positive sideways wheel or Shift-wheel input moves towards the reading end. Following the end stays vertical.

A touchpad's sideways swipe scrolls the view, and so does the mouse wheel while Shift is held: while Shift is down, a wheel event with no sideways part reaches every `on_wheel` handler turned sideways. A handler of your own that gives Shift and the wheel another meaning, such as a zoom, reads the sideways part then.

A view decides by the direction a wheel event mostly goes, so the slight sideways drift of a touchpad's vertical swipe counts as vertical. It takes the event only when it can move that way. One that already reached its end, or that does not scroll that way, passes the event to the view around it, so a page keeps scrolling over a sideways strip inside it and past a list scrolled to its end. A focus move reveals the focused node on both axes, and a drag held past any edge a view scrolls toward scrolls it.

## Split panes

`split(direction, first, second)` shows two panes along a row or a column, with a divider between them that a drag moves:

```rust
use smudge::prelude::*;

let ratio = RwSignal::new(0.3);
let editor = split(
    Direction::Row,
    label("Files"),
    split(Direction::Column, label("Editor"), label("Terminal")).min_second(80.0),
)
.ratio(ratio)
.min_first(160.0)
.min_second(240.0);
```

The ratio is the first pane's share of the split's length, a number from 0 to 1. In a horizontal split the first pane is on the right in a right-to-left subtree. The divider writes it as it moves, so keeping the signal keeps the layout, and writing the signal moves the divider. `min_first` and `min_second` keep each pane at least that long in logical pixels, while dragging and when the window shrinks. With the keyboard focus on the divider, the arrow keys of its axis move it 16 pixels, and Home and End move it to the minimums. A double click on it goes back to the ratio the split was built with, and a screen reader announces it as a splitter named "Resize". A stylesheet sets [how thick it is](./themes#change-the-sizes-of-a-control), and a thin line stays easy to grab. Each pane stretches its content to fill it, over the height and growth the content sets itself, so a split nested in a pane fills it. Wrap content that keeps its own size, such as a toolbar, in a `column()`. Content taller than its pane ends at the pane's edge, so a scroll view below a toolbar in a column scrolls instead of running past the pane. The split clips its panes.

## Virtual list

```rust
let rows = RwSignal::new(100_000_usize);
let count = rows.clone();

let list = virtual_list(
    move || count.get(),
    28.0,
    |index| label(format!("Row {index}")).height(px(28.0)).padding(px(4.0)),
)
.height(px(420.0));
```

`virtual_list(count, row_height, row)` mounts only the rows near the viewport, so a hundred thousand rows cost the tree and the layout about as much as the twenty on screen. `row` receives the row's index and builds that row the first time it scrolls into view; the row stays mounted, with its state, until the view moves past it. Content that changes while a row is visible must come from signals the row reads. Every row must be exactly `row_height` tall. The count is a binding: when the signals it reads change, the list updates its window of rows.

The list owns its scroll position, so do not call `.offset(...)` on it. A virtual list scrolls up and down only, whatever `axis` it is given.

A list that fills what is left of a column needs `.grow(1.0).min_height(px(0.0))`. Inside a `show`, put both on the `show` as well. A `show` is a box of its own around the list, and without the minimum it grows as tall as all the rows, so nothing is left to scroll.

### Rows of their own height

Rows that grow with their content, as a log line does, want `virtual_list_keyed`:

```rust
use std::rc::Rc;

use smudge::widgets::virtual_list_keyed;

let items: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([12, 40, 8, 24]));
let source = items.clone();

let list = virtual_list_keyed(
    move || source.get(),
    |item| *item,
    24.0,
    |item| label(format!("Item {item}")),
)
.height(px(420.0));
```

`virtual_list_keyed(items, key, estimate, row)` takes the items themselves and a key per item. Keep the items in a signal of `Rc<[T]>` as above: the list compares the `Rc` it gets back, so a clone of the same `Rc` costs nothing. Every update calls the key closure once per item, so prefer a cheap key such as an integer id; a key that builds a `String` allocates on every call. An update that only adds items after the end skips rebuilding the list's height index, and any other change rebuilds it. The list starts from the estimate and replaces it with each row's measured height, so rows of different heights all work, and a row's measured height is remembered across list updates. Reordering, filtering or inserting does not confuse it: rows are tracked by key, not by position.

Pick the fixed `virtual_list` when every row is the same height and the items are indexed positions; pick `virtual_list_keyed` when heights differ or the items have identities that survive reordering.

Both tell a screen reader that they hold a list, with how many items it has. Content that is not a list, such as the blocks of a long document, wants `virtual_column_keyed`, which takes the same arguments and behaves the same way but reports no list, so a reader reads the content as it is.

#### Jumping to an item

Use `virtual_list_keyed_revealing` when a button, search result or other action should bring an item into view by its key, even if its row is not mounted:

```rust
use std::rc::Rc;

use smudge::prelude::*;

let items: RwSignal<Rc<[u32]>> = RwSignal::new((0..100_u32).collect());
let reveal = RwSignal::new(None);
let following = RwSignal::new(true);

let list = virtual_list_keyed_revealing(
    move || items.get(),
    |item| *item,
    24.0,
    |item| label(format!("Item {item}")),
    reveal.clone(),
)
.follow_end(following)
.height(px(240.0));

let page = column()
    .child(button("Jump to item 70").on_press(move || reveal.set(Some(70))))
    .child(list);
```

Writing `Some(key)` requests the row. The list scrolls the least distance needed: a row above the viewport aligns to its top, and a row below it aligns to its bottom. A row already fully visible does not move. A row taller than the viewport shows the corresponding edge, and one that already covers the whole viewport aligns to its top.

The list resets the signal to `None` after consuming the request. A key missing from a nonempty, measured list clears the request without scrolling. While the list is empty or the viewport height is not yet measured, the request stays pending until both items and a height are available. A reveal whose resulting offset is before the end writes `false` to the `follow_end` signal, so the requested row stays in view as more items arrive. Setting that follow signal back to `true` resumes following.

#### Reading and seeking the scroll

Use `virtual_list_keyed_with_scroll` with a `ListScroll` handle to read a keyed list's position or move it without a row key. Import both from `smudge::widgets`, not the prelude. Clones of the handle share state. Give each list its own handle.

The handle's `offset()`, `extent()` and `viewport()` return tracked `f32` values in vertical logical pixels. The total extent includes estimates for unmeasured rows and adjusts as measurements arrive one frame after paint. Read these values reactively when drawing a rail, so it follows scrolling and changing row heights. This fixed-height rail shows the current position and seeks on a primary pointer press:

```rust
use std::rc::Rc;

use smudge::prelude::*;
use smudge::widgets::{ListScroll, virtual_list_keyed_with_scroll};

let build = || {
    let items: RwSignal<Rc<[u32]>> = RwSignal::new((0..10_000_u32).collect());
    let scroll = ListScroll::new();
    let shown = scroll.clone();
    let pressed = scroll.clone();

    let list = virtual_list_keyed_with_scroll(
        move || items.get(),
        |item| *item,
        24.0,
        |item| label(format!("Item {item}")),
        None,
        &scroll,
    )
    .width(px(280.0))
    .height(px(240.0));

    let rail = canvas(move |painter| {
        let extent = shown.extent();
        let viewport = shown.viewport();
        let maximum = (extent - viewport).max(0.0);
        let fraction = if maximum > 0.0 { shown.offset() / maximum } else { 0.0 };
        let marker = if extent > 0.0 { (240.0 * viewport / extent).clamp(8.0, 240.0) } else { 240.0 };
        let top = fraction * (240.0 - marker);
        painter.fill_rect(Rect::new(0.0, 0.0, 16.0, 240.0), Corners::ZERO, Color::rgb(60, 64, 72));
        painter.fill_rect(Rect::new(0.0, top, 16.0, top + marker), Corners::ZERO, Color::rgb(80, 150, 255));
    })
    .width(px(16.0))
    .height(px(240.0))
    .on_pointer_down(move |at| pressed.seek_fraction(at.y / 240.0));

    row().child(list).child(rail)
};
```

Pass `build` to the app so the list is constructed inside its owner. The canvas redraws when the measurements it reads change. Its marker represents the viewport's share of the estimated extent, with a minimum height to keep it visible.

`seek(offset)` requests a logical-pixel offset in `0..=max(extent - viewport, 0)`. `seek_fraction(fraction)` requests a fraction of that scrollable range, clamped to `0..=1`, using the measurements available when the request applies. Both treat NaN as zero and clamp negative and positive infinity to the corresponding endpoints. The last seek request before a flush wins. It waits while the list is empty or not yet measured, then mounts and anchors the destination rows. Reads report the applied position until the request runs.

Seeking before the end releases `follow_end`. Seeking to the end does not enable following. The constructor's optional reveal signal is processed after a seek, so a simultaneous reveal can adjust the destination. Pass `Some(reveal)` when both controls are needed, or keep using `virtual_list_keyed_revealing` unchanged for key-only navigation.

## Canvas

`canvas(draw)` draws whatever its closure paints: lines, curves and shapes, rectangles and text, in its own coordinates, with the origin at the top left of its content box. The closure runs again when a signal it read changes, or when the canvas moves or resizes, so a selection box, a grid or a gizmo follows its state. `painter.theme()` gives the canvas's token scope, so a canvas can draw in its local colors and draw again when that scope changes:

```rust
use smudge::core::path::{Dash, LineCap};

let selection = RwSignal::new(Rect::new(20.0, 16.0, 120.0, 72.0));
let shown = selection.clone();
let view = canvas(move |painter| {
    let size = painter.size();
    for x in (0..size.width as u32).step_by(16) {
        let x = x as f32;
        painter.stroke(
            &Path::line(Point { x, y: 0.0 }, Point { x, y: size.height }),
            Stroke::new(1.0, Color::rgb(60, 64, 72)),
        );
    }
    let area = shown.get();
    painter.fill_rect(area, Corners::ZERO, Color::rgba(80, 150, 255, 40));
    painter.stroke(
        &Path::polygon([
            Point { x: area.x0, y: area.y0 },
            Point { x: area.x1, y: area.y0 },
            Point { x: area.x1, y: area.y1 },
            Point { x: area.x0, y: area.y1 },
        ]),
        Stroke::new(1.5, Color::rgb(80, 150, 255))
            .with_cap(LineCap::Square)
            .with_dash(Dash::new([6.0, 4.0])),
    );
    painter.text("selection", Point { x: area.x0, y: area.y1 + 4.0 }, 12.0, Color::WHITE);
})
.height(px(240.0));
```

A `Path` is built from moves, lines, quadratic and cubic curves, arcs and closes, and `Path::line`, `Path::polyline`, `Path::polygon`, `Path::circle` and `Path::ellipse` build the common ones. `fill` covers it by the nonzero rule, and `draw` with a `PathPaint` picks the even-odd rule, which cuts a hole wherever one subpath lies inside another, or fills and strokes in one call. A `Stroke` has a width, a color or a gradient, miter, round or bevel joins, butt, round or square caps, a miter limit, an optional dash and an optional blur. A path with a point that is not finite, or more than a million logical pixels from the origin, draws nothing. A dash pattern that would cut its path into more than a hundred thousand pieces draws the stroke solid. Both renderers draw paths, so a canvas looks the same on the CPU and the GPU to within their antialiasing.

`with_blur` blurs a stroke, with the same radius as the blur of a shadow. Drawn under the sharp line, it is a glow:

```rust
use smudge::core::path::LineJoin;

let line = Path::polyline([
    Point { x: 20.0, y: 60.0 },
    Point { x: 60.0, y: 20.0 },
    Point { x: 100.0, y: 60.0 },
]);
let chart = canvas(move |painter| {
    let stroke = Stroke::new(3.0, Color::rgb(80, 150, 255)).with_join(LineJoin::Round);
    painter.stroke(&line, stroke.clone().with_blur(12.0));
    painter.stroke(&line, stroke);
})
.height(px(80.0));
```

A blur hides small details, so a renderer draws the line into a small mask, blurs that and stretches it. The wider the blur, the coarser the mask and the lower its cost: a glow 300 logical pixels wide with a blur of 12 has a mask 200 pixels wide. The renderers keep the mask while the path, the width of the line and the blur stay the same, also when the line moves or changes its color, so a glow that stands still costs as little as an image.

A path that changes needs a new mask in that frame. This is made on the CPU by every renderer and takes time that grows with the area of the mask, so a narrow blur along a large path costs most. For a line that grows in every frame, use a wide blur, or give the glow only to the last piece of the line, as a short path of its own.

`fill`, `fill_rect`, `stroke_rect`, `Stroke::new` and `PathPaint` take a `Gradient` wherever they take a color. For the box of an element, a style has [gradients of its own](./styling#gradients). `Gradient::linear` runs along a line, `Gradient::radial` from a center outwards, and `Gradient::conic` around a center, all in the canvas's coordinates. Each `with_stop` adds a color at an offset between zero and one along that way, and two stops at one offset make a hard edge. `with_extend` takes an `Extend` from `smudge::core::brush`, which says what lies beyond the ends: the last color, or the colors again, forwards or in turns. A gradient without stops draws nothing. The alpha is part of what blends, so a gradient into `Color::TRANSPARENT` only fades. A blurred stroke takes the gradient too, so this line and its glow fade towards their old end. The CPU renderer and the GPU renderer draw a gradient in 512 steps, so a stripe narrower than one of them can vanish, and a blurred stroke takes its colors at the coarse resolution of its blur:

```rust
let line = Path::polyline([
    Point { x: 20.0, y: 40.0 },
    Point { x: 90.0, y: 20.0 },
    Point { x: 180.0, y: 60.0 },
]);
let trail = Gradient::linear(Point { x: 20.0, y: 0.0 }, Point { x: 180.0, y: 0.0 })
    .with_stop(0.0, Color::TRANSPARENT)
    .with_stop(1.0, Color::rgb(80, 150, 255));
let chart = canvas(move |painter| {
    let stroke = Stroke::new(3.0, trail.clone());
    painter.stroke(&line, stroke.clone().with_blur(12.0));
    painter.stroke(&line, stroke);
})
.height(px(80.0));
```

`painter.color()` gives the canvas's computed text color, including an inherited color or one in transition. Pass it to `painter.text` or use it to fill a shape that should match nearby text.

`painter.now()` is the frame's time in seconds, and `.animate(true)` makes the canvas draw again every display refresh while it is mounted and shows, so a drawing made from the time moves. A canvas that is hidden, scrolled out of sight or unmounted asks for no frames. Under reduced motion an animating canvas draws one frame and asks for no more until motion runs at full again. `painter.image(&image, rect, tint)` stretches an image over a rectangle, in its own colors or in one tint over its alpha, and `painter.text_styled(text, at, &style)` draws text in any family, weight, size and color, where a theme token redraws the canvas when the theme changes:

```rust
use smudge::image::load_svg_bytes;
use smudge::text::FontFamily as ShapingFamily;

const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="4"/></svg>"#;

let icon = load_svg_bytes(ICON, 16.0);
let mark = canvas(move |painter| {
    let turn = painter.now() as f32 * std::f32::consts::TAU;
    let center = Point { x: 40.0, y: 40.0 };
    let dot = Point { x: center.x + 24.0 * turn.cos(), y: center.y + 24.0 * turn.sin() };
    let accent = painter.theme().color(ColorToken::ACCENT);
    if let Some(icon) = icon.image() {
        painter.image(&icon, Rect::new(dot.x - 8.0, dot.y - 8.0, dot.x + 8.0, dot.y + 8.0), Some(accent));
    }
    let label = TextStyle {
        family: ShapingFamily::named("Noto Sans Mono"),
        weight: FontWeight::BOLD,
        size: 13.0,
        color: ColorToken::TEXT.into(),
        ..TextStyle::default()
    };
    painter.text_styled("working", Point { x: 88.0, y: 32.0 }, &label);
})
.animate(true)
.width(px(180.0))
.height(px(80.0));
```

## Popups and overlays

`overlay(open, placement, build)` opens the element `build` returns over the whole window while `open` reads `true`. It escapes every clip around the node it belongs to, so a popup inside a scroll view is not cut at the view's edge, and it draws over the window in the popups' layer, the last opened on top. `overlay_in` opens one in another layer: tooltips draw above popups, each dialog above everything opened before it, with its own popups and tooltips above it, then toasts. A popup or tooltip hosted by a toast is placed from its current host rectangle and draws above the toast:

```rust
use smudge::core::element::Placement;

let open = RwSignal::new(false);
let toggle = open.clone();
let picker = button("Colors")
    .on_press(move || toggle.update(|open| *open = !*open))
    .overlay(open, Placement::Below, || {
        column()
            .padding(px(8.0))
            .background(ColorToken::SURFACE)
            .border(1.0)
            .border_color(ColorToken::BORDER)
            .child(label("Red"))
            .child(label("Green"))
    });
```

`Placement::Below` and `Placement::Above` open against the node's rectangle with their left edges on the node's left edge. `Placement::BelowEnd` and `Placement::AboveEnd` put their end edges on the node's end edge instead, as a menu at the end of a toolbar opens: the right edge when the node writes left to right and the left edge when it writes right to left. `Placement::After` opens to its right, as a submenu does, and `Placement::At(point)` at a point inside it, as a context menu opens at the pointer. An overlay flips to the other side where the window has no room, shifts to stay inside the window, and follows its node as a scroll moves it.

On Wayland, X11, Windows and macOS, and in a [host program](/guide/embedding#menus-and-other-popups) that shows popups, an overlay in the popups' or the tooltips' layer that does not fit into its window shows beside it instead, in a surface of its own. Then the monitor takes the place of the window in everything that this page says about the room of an overlay. An overlay decides this when it opens, and again only when its window becomes smaller. One that is open beside its window stays there when the window grows, so an open menu never jumps, and it is measured at the scale of its window. Its shadow is part of that surface and takes no clicks. On Windows and macOS this needs the CPU renderer, so with `RendererChoice::Gpu` every overlay stays inside there, as it does on the web and on Android. `commands::supports(Capability::Popup)` tells which one it is.

Its size comes from its content, so a long one can be taller than the window. Make the top element a scroll view, and the overlay is never taller than the room it has:

```rust
let open = RwSignal::new(true);
let picker = button("Font").overlay(open, Placement::Below, || {
    scroll(column().children((0..200).map(|size| label(format!("Size {size}")))))
        .background(ColorToken::SURFACE)
});
```

A `max_height` in percent on the top element is a share of that room, and one in pixels counts when it is smaller. The room is the window without the system's bars and the on-screen keyboard. For an overlay above or below its node it is the larger of the two sides. The other placements have the whole height, and so does an overlay that does not fit when neither side has 120 logical pixels. It then covers its node.

Escape and a press outside the overlay write `false` to `open`, so it closes. A press on the node an overlay opens against is not outside it, so the button above closes its popup with its own press. A press over an overlay reaches the overlay and never the window under it, and keys inside it that it leaves alone bubble on to the node that opened it and that node's ancestors, so the shortcuts around it keep working. An overlay in the dialog layer is the exception: its root ends the walk, so nothing behind it hears a key, as [Keys in overlays](/guide/text-and-input#keys-in-overlays) explains. An overlay that takes the keyboard calls `trap_focus()`, and `autofocus()` on the node that should take the focus first: Tab then stays inside it, and the focus goes back to the node that opened it when it closes, or where it was when that node cannot take the focus.

## Menus

`menu_bar()` builds a bar of menus, `menu(title, items)` a button that opens one, and `context_menu(items)` opens one at the pointer on a right press. Each takes a closure that returns the items, which runs every time the menu opens, so the items follow the app's state:

```rust
use smudge::widgets::{
    ContextMenuExt, menu_bar, menu_check_item, menu_item, menu_separator, submenu,
};

let grid = RwSignal::new(true);
let shown = grid.clone();
let bar = menu_bar()
    .menu("File", || {
        vec![
            menu_item("Open", || println!("open")).shortcut("Ctrl+O"),
            submenu("Recent", || vec![menu_item("map.map", || {})]),
            menu_separator(),
            menu_item("Quit", || {}).disabled(true),
        ]
    })
    .menu("View", move || vec![menu_check_item("Grid", shown.clone())]);

let canvas_area = panel()
    .grow(1.0)
    .focusable()
    .context_menu(|| vec![menu_item("Paste here", || {})]);
```

`menu_item(label, on_choose)` runs its closure after the menus close, under the owner the menu's opener was built in, so the signals and timers it creates outlive the menu, `menu_check_item(label, signal)` toggles a signal and shows a check mark while it is on, `submenu(label, items)` opens another menu beside it, and `menu_separator()` draws a line between groups. `.shortcut(text)` shows a shortcut at the trailing edge of an item. It only tells the user, and the app handles the keys itself. `.disabled(value)` greys an item out.

The keyboard walks every menu: Up and Down step through the items, a letter goes to the next item that starts with it, Enter and Space choose, and Escape closes the menu that is open. The forward arrow opens a submenu and the backward arrow closes it. These are Right and Left in left-to-right menus and Left and Right in right-to-left menus. In a menu bar the horizontal arrows move between titles in their visual order. Popup placement itself stays physical. A context menu also opens with the menu key, or Shift+F10, at the top left of the focused node. Screen readers hear the menu bar, menu, menu item and checked item roles, a lone `menu` as a button, and whether each title or submenu is open.

A menu that is taller than the window scrolls, and Page Up and Page Down move by what it shows. A submenu opens beside its item wherever that scrolled to, and closes when the item scrolls out of sight.

Under them is `navigate_with_arrows(direction)`, which any container can use, so the arrow keys move the focus among the focusable nodes inside it, as a list or a toolbar does. In a column that scrolls it answers Page Up and Page Down, too.

## Tooltips and dropdowns

`tooltip_text(text)` shows a short text below any element once the pointer has rested on it for a moment, and hides it when the pointer leaves, on a press, and on Escape. The pointer passes through a tooltip to whatever lies under it, and a screen reader hears the text as the element's description. `tooltip(build)`, on any element, shows an element of your own the same way.

`tooltip_on_focus()` shows the tooltip also while the element has the keyboard focus. It shows at once then, and a focus that a press brought shows none.

The pointer rests for 600 milliseconds. `App::set_tooltip_delay` sets another time for the whole app, and `tooltip_delay` one for a single element, which goes before that of the app:

```rust
use std::time::Duration;
use smudge::widgets::TooltipExt;

let undo = button("Undo")
    .tooltip_text("Take back the last stroke")
    .tooltip_delay(Duration::from_millis(200));
```

`dropdown(choices, selected)` shows the choice `selected` picks and opens the list of choices below it:

```rust
use smudge::widgets::{TooltipExt, dropdown};

let brush = RwSignal::new(1_usize);
let picker = row()
    .child(
        dropdown(
            || vec![String::from("Small"), String::from("Medium"), String::from("Large")],
            brush,
        )
        .accessible_label("Brush size"),
    )
    .child(button("Clear").tooltip_text("Clear the canvas"));
```

A press, Enter, Space or Down opens the list on the picked choice, or on the first one when `selected` names none. The picked choice is in the middle of a list that scrolls. Up, Down, Page Up, Page Down, Home and End walk it, a letter goes to the next choice that starts with it, and Enter or a press picks one and closes the list, while Escape or a press outside closes it unchanged. An empty list does not open, and a list whose choices change while it is open closes. A screen reader hears a combo box whose value is the picked choice, and whether its list is open.

A list with more choices than fit scrolls on the side of the field that has more room. To keep it shorter, give it a limit in your stylesheet. The smaller of the two counts:

```css
listbox { max-height: 320px; }
```

## Comboboxes and the command palette

`combobox(options, selected)` is a dropdown for a long list. It is a text field, and typing filters the list below it. `autocomplete(suggestions, text)` is a field for any text that suggests some:

```rust
use smudge::widgets::{autocomplete, combobox};

let city = RwSignal::new(None);
let tag = RwSignal::new(String::new());
let form = column()
    .child(
        combobox(
            || vec![String::from("Kathmandu"), String::from("Lisbon"), String::from("Oslo")],
            city,
        )
        .placeholder("City")
        .accessible_label("City"),
    )
    .child(
        autocomplete(|| vec![String::from("draft"), String::from("done")], tag)
            .accessible_label("Tag"),
    );
```

A press, Down or Up opens the whole list. While someone types, the list shows the options that match, the best first, with the matched letters underlined. The letters need not be next to each other, so `sf` finds "San Francisco". Up, Down, Page Up and Page Down move the highlight, Enter or a press picks, and Escape closes the list and brings back the picked option. The focus stays in the field. When it leaves, a text that spells an option picks that one, an empty field sets `selected` to `None`, and any other text goes back to the picked option.

An autocomplete field keeps the text as it was typed. It highlights nothing by itself, so Enter submits the text until the person moves to a suggestion.

Both are text fields, so `placeholder`, `accessible_label`, a width and `field` work on them. The options can change while the list is open, for example when a [resource](./signals#loading-data) loads. A screen reader hears an editable combo box, whether its list is open, and the highlighted option.

A combobox whose list has no match shows "No matches", which a screen reader hears too. `ComboboxExt::empty_text` sets both, as `CommandPaletteExt::empty_text` does for the palette below. The text can come from a signal or a closure, so it follows the language of the app:

```rust
use smudge::widgets::{ComboboxExt, combobox};

let country = combobox(|| vec![String::from("Nepal"), String::from("Peru")], RwSignal::new(None))
    .empty_text(|| String::from("No such country"))
    .accessible_label("Country");
```

### The command palette

`command_palette(query, commands)` is a search field over a list of commands. Put it into a `modal` to open it over the page:

```rust
use std::rc::Rc;
use smudge::widgets::{Command, CommandPaletteExt, command, command_palette, modal};

let open = RwSignal::new(false);
let recent = RwSignal::new(Vec::new());
let commands: Rc<[Command]> = Rc::from([
    command("file.new", "New file", || println!("new")).section("File").shortcut("Ctrl+N"),
    command("file.save", "Save", || println!("save"))
        .section("File")
        .detail("Write the file to disk")
        .keywords("store"),
    command("view.zoom", "Zoom in", || println!("zoom")).section("View"),
]);

let (show, close) = (open.clone(), open.clone());
let page = column()
    .child(button("Commands").on_press(move || show.set(true)))
    .child(modal(open, move || {
        let (commands, close) = (Rc::clone(&commands), close.clone());
        command_palette(RwSignal::new(String::new()), move || Rc::clone(&commands))
            .placeholder("Run a command")
            .recent("Recent", recent.clone())
            .on_run(move |_| close.set(false))
    }));
```

While the query is empty, the commands stand under the headings of their sections, with the recent ones first. A query finds a command by its title, and by its section, detail and keywords at a lower rank. Enter runs the highlighted command. The palette closes nothing by itself, so `on_run` closes the dialog here. The id tells a command from the others. Keep it the same when you build the list again, and save the `recent` signal to keep the recent commands across restarts.

The palette also fills the window of a launcher. It mounts only the rows that show, so thousands of entries are fine, and they can change while it is open. The highlight stays on the entry the person moved it to. `query` is a signal of yours, so a resource that reads it can add results that come later:

```rust
use std::rc::Rc;
use smudge::core::task::{ResourceState, resource};
use smudge::widgets::{Command, CommandPaletteExt, command, command_palette};

async fn search(query: String) -> Result<Vec<String>, String> {
    Ok(vec![format!("Search the web for {query}")])
}

let build = || {
    let apps: RwSignal<Rc<[Command]>> = RwSignal::new(Rc::from([
        command("editor", "Text editor", || println!("start the editor")),
    ]));
    let query = RwSignal::new(String::new());
    let typed = query.clone();
    let hits = resource(move || typed.get(), search);
    let found = hits.clone();
    command_palette(query, move || {
        let hits = found.latest().unwrap_or_default();
        let hits = hits.iter().map(|hit| command(hit.as_str(), hit.as_str(), || {}).always_shown());
        apps.with(|apps| apps.iter().cloned().chain(hits).collect::<Rc<[Command]>>())
    })
    .loading(move || matches!(hits.state(), ResourceState::Loading | ResourceState::Refreshing))
    .autofocus_first()
};
```

`always_shown` keeps a result that the text of the query does not match. `loading` shows a spinner, and the palette does not claim that nothing matches before the results are there.

### Changing their look

The highlighted row is `option.active`, and `option-match` sets off the matched letters with its background, border and corners. The default is a line below the letters. This one puts them on a box instead:

```css
option-match {
    background: var(--surface-hover);
    border-radius: 3px;
    border-width: 0;
}
command-palette { width: 640px; height: 480px; }
combobox > combobox-toggle > mark { mark-path: path("M2 5l4 4 4-4"); }
```

The [style names](/reference/style-names) list all parts. For a filtered list of your own, `smudge::widgets::fuzzy` has the functions `score`, which ranks, and `matches`, which returns the matched letters.

## Dates and times

`date_field(date)` is a text field for a day with a calendar, and `time_field(time)` one for a time of the day with a list. `calendar(date)` is the calendar alone, for a page that always shows it. Each writes the signal it is given, which holds `None` while nothing is chosen:

```rust
use smudge::widgets::{CalendarExt, Date, Time, Weekday, calendar, date_field, field, time_field};

let due = RwSignal::new(Date::new(2026, 3, 9));
let at = RwSignal::new(Time::new(14, 30));
let form = column()
    .child(field(
        "Due",
        date_field(due.clone())
            .today(|| Date::new(2026, 3, 12))
            .allowed(|date| date.weekday() != Weekday::Sunday),
    ))
    .child(field("At", time_field(at)))
    .child(calendar(due));
```

A person types a date or opens the calendar with the button at the end of the field or with Down. Enter, or leaving the field, takes the text. A text that is no date goes back to the last one, and an empty field sets the signal to `None`. A date is read in the form the field shows and also as `2026-03-09`.

In the calendar the arrows go by days and weeks, Home and End to the ends of the week, Page Up and Page Down by months, and with Shift by years. Enter or a press picks. Enter on the day that is picked already goes on to the handlers around the calendar, so it can accept a dialog. The name of the month opens the twelve months of the year. In a dialog that is about a day, `calendar(date).autofocus_days()` gives the days the first focus, so the arrows work at once and the buttons for the month come later. A screen reader hears the full date, whether it is chosen and whether it is today. `allowed` says which days can be picked, in the calendar and by typing. A typed time may leave out the colon, so `915p` is 9:15 PM. The list has every half hour.

In a narrow window the calendar and the list open as a [sheet](./styling#sheets-in-a-narrow-window) with larger days.

### Today

The app says which day is today, because the system clock counts in UTC and does not tell the time zone. Without `today` no day is marked. Take the offset from the time zone library that your app uses:

```rust
use std::time::{SystemTime, UNIX_EPOCH};
use smudge::widgets::Date;

fn today(seconds_east_of_utc: i64) -> Option<Date> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let local = i64::try_from(seconds).ok()? + seconds_east_of_utc;
    Date::from_unix_days(local.div_euclid(86_400))
}
```

`today` is a closure. It runs again when a signal it reads changes, so an app that runs past midnight keeps a signal and sets it.

### Names, order and format

`CalendarLocale` holds every word a calendar shows or tells a screen reader, the first day of the week, the clock with 12 or 24 hours, and the form of a date. The default is English with weeks from Monday. Change what differs and give it to a field or a calendar:

```rust
use smudge::widgets::{CalendarExt, CalendarLocale, HourCycle, Weekday, date_field};

let german = || {
    let mut locale = CalendarLocale::default();
    locale.first_weekday = Weekday::Monday;
    locale.hour_cycle = HourCycle::Hours24;
    locale.months[2] = "März".into();
    locale.short_date = "{dd}.{mm}.{yyyy}".into();
    locale.today = "Heute".into();
    locale
};
let day = date_field(RwSignal::new(None)).locale(german);
```

`locale` takes a closure as well, so the names follow the language when it is a signal. With the `locale` feature, `texts::formats().calendar()` returns all of this for [the language of the app](./localization#calendars-and-fields). The [style names](/reference/style-names) list the parts of the calendar for a stylesheet.

## Dialogs and toasts

`modal(open, content)` shows the element `content` builds as a dialog, centered over the window on a dimmed backdrop, while `open` reads `true`:

```rust
use smudge::widgets::modal;

let open = RwSignal::new(false);
let (ask, close) = (open.clone(), open.clone());

let page = column()
    .child(button("Delete").on_press(move || ask.set(true)))
    .child(modal(open, move || {
        let close = close.clone();
        column()
            .padding(px(16.0))
            .background(ColorToken::SURFACE)
            .accessible_label("Delete the map?")
            .child(label("Delete the map?"))
            .child(button("Cancel").on_press(move || close.set(false)))
    }));
```

The dialog covers the whole window wherever it sits in the tree, so one opened from inside a scroll view is never cut at the view's edge. While it shows, the backdrop takes every press and the dialog holds the keyboard: Tab stays inside it, and its first focusable node takes the focus as it opens, unless a node inside asks for it with `autofocus()`. Escape closes it by writing `false` to `open`, as does [the back action of a phone](/guide/android#insets-and-the-back-action), and the focus goes back to the node that held it before. A press on the backdrop does not close it, since a dialog often holds work in progress. The content's own element is the dialog: give it a look, a surface and padding, and a name with `accessible_label`. A screen reader hears a modal dialog and reaches nothing behind it. `.fade(spring)` fades the dialog and its backdrop in and out.

`Toasts` shows short notices in the window's bottom right corner, which `toast_host` draws. Mount the host once and keep a clone of the handle wherever a notice starts:

```rust
use smudge::widgets::{Toasts, toast_host};

let toasts = Toasts::new();
let saved = toasts.clone();

let page = column()
    .child(button("Save").on_press(move || saved.show("Saved")))
    .child(toast_host(&toasts));
```

A toast shows for four seconds, `show_for` sets another time, and a press closes it sooner. Its timer pauses while the pointer is over it. At most four show at once, the newest at the bottom, and a fifth closes the oldest. `Toasts::with_limit(limit)` makes a handle that shows another number at once, and at least one. `show_for` with `Duration::MAX` keeps a toast until it is closed. Such a toast is a focusable button labeled with its message: Tab reaches it, and Enter, Space or Escape closes it. A toast that leaves on its own and has no action never takes the focus. A screen reader hears each toast through the host's announcer, politely, or at once with `show_urgent`. Call `show` on the window's thread, from a handler or from the handler of a message a worker sent.

A `Toast` built and shown with `show_toast` can carry one action, such as an Undo. The action is a button after the message. Pressing it runs the action and closes the toast, while a press elsewhere on the toast only closes it. A toast with an action shows for ten seconds unless `.duration` sets another time, and `.kind` and `.urgent` work as `show_kind` and `show_urgent` do:

```rust
use smudge::widgets::{Toast, Toasts, toast_host};

let toasts = Toasts::with_limit(6);
let deleted = RwSignal::new(false);
let notify = toasts.clone();

let page = column()
    .child(button("Delete").on_press(move || {
        deleted.set(true);
        let undo = deleted.clone();
        notify.show_toast(
            Toast::new("Message deleted").action("Undo", move || undo.set(false)),
        );
    }))
    .child(toast_host(&toasts));
```

The keyboard reaches the action: Tab moves to the toasts' action buttons after the window's last focusable node, in the order the toasts show on screen, and Escape with the focus inside a toast closes it. The toast's timer pauses while the focus is inside it. `Toast::on_press(handler)` makes the whole card the target, as for a toast that says a download finished and opens it: a press on the card, or Enter or Space while it holds the focus, runs the handler and closes the toast. Such a card is a focusable button labeled with the message, and a press on its action never runs the handler. `toast_host_at(&toasts, Placement::TopRight)` draws the stack in another corner of the window, and a top corner shows the newest toast at the top. When a toast that holds the focus closes, by its action, Escape, a press, or the limit making room for a new one, the focus goes back to the node that held it before it moved into the toasts. A screen reader announces the message alone and finds the action as an ordinary button, so word the message so it makes sense without the action.

A toast of a kind shows what it reports in its colors: `show_kind(ToastKind::Error, "The export failed")` draws a border in the error color on a tint of it, and `show_kind_for` sets its time too. `Success`, `Info`, `Warning` and `Error` each take their own colors from the theme, in light and in dark. An error is spoken at once, as `show_urgent` does, and the other kinds politely. The reader hears the message alone, so word each message for what it reports, since its colors say nothing to a reader.

Every popup, menu, tooltip, dialog and toast draws in a layer of its own kind: the app's popups and then its tooltips, then each dialog in the order it opened, with what opens from inside it above it, then the toasts. A popup, floating panel or tooltip opened from inside a toast is placed from that toast's current position and drawn above it. Losing the window's input focus closes popups and tooltips, and leaves dialogs and toasts open. A menu beside the window has the focus in its place, so it stays open.

## Separators and hyperlinks

`separator()` draws the line that divides sections of a form. In a column it runs horizontally, in a row it runs vertically, one logical pixel thick in the border color, and it takes no space from the keyboard or a screen reader:

```rust
use smudge::widgets::separator;

let form = column()
    .gap(8.0)
    .child(label("Account"))
    .child(separator())
    .child(label("Appearance"));
```

`hyperlink(text, on_press)` is a label in the link color that runs the closure when a press releases over it, or when Enter or Space is pressed while it holds the focus. It underlines while the pointer hovers it or the keyboard focuses it, shows the pointing cursor, and is a Tab stop a screen reader hears as a link named by its text:

```rust
use smudge::widgets::{HyperlinkExt, hyperlink};

const GUIDE: &str = "https://smudge.example/guide";

let link = hyperlink("Read the guide", || {
    // Opening a URL is a service of the platform, which phones get
    // through the platform layer. On the desktop, the app asks the
    // system's opener itself:
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(GUIDE).spawn();
})
.destination(GUIDE);
```

`spawn` hands back the opener process, which the app keeps or reaps when it exits; the sample drops it for brevity.

`destination(address)` shows where the link leads in a tooltip, while the pointer rests on it and as soon as the keyboard focuses it. An address too long for the tooltip loses its middle, and a screen reader hears all of it as the description of the link.

The link opens nothing on its own, so the same builder works wherever the app can follow a link, and the handler decides what following it means.

## Color picker

`color_picker(color)` binds a swatch to a `RwSignal<Color>`. A press opens a picker below the swatch and closes it again, and so do Enter and Space while the swatch holds the focus. The picker holds a saturation and value square, a hue slider and an alpha slider, each of which writes the color as it moves, and a hex field that writes the color once its text is `#rrggbb` or `#rrggbbaa`, with or without the `#`. Text that is no color, an empty field included, leaves the color alone and turns the field's border the error color. A write to the color from outside moves every part of the picker, also when it comes between building the picker and showing it, and the picker writes the color only when the user changes it:

```rust
use smudge::widgets::{color_picker, slider};

let brush = RwSignal::new(Color::rgb(230, 150, 60));
let opacity = RwSignal::new(0.8_f64);
let side = column()
    .gap(10.0)
    .child(color_picker(brush).accessible_label("Brush color"))
    .child(slider(opacity, 0.0..=1.0, 0.05).accessible_label("Opacity"));
```

The square takes the focus when the picker opens. Left and Right move its marker's saturation and Up and Down its value, by a hundredth, and Page Up and Page Down the value by a tenth. Tab walks the square, the two sliders and the hex field. Escape closes the picker and the focus returns to the swatch, as it does after a press outside. A screen reader hears a color well whose value is the color in hex, so give the swatch a name, and the square as a slider whose value names its saturation and brightness in percent.

The swatch and the alpha slider lay the color over a checkerboard, so a color that lets something through reads as such on any background.

`color_panel(color)` shows the same controls in place, without the swatch, for a page or a dialog that is about the color. It has no surface and no border of its own, and keys that it does not use, such as Enter, go on to the handlers around it:

```rust
use smudge::widgets::color_panel;

let accent = RwSignal::new(Color::rgb(230, 150, 60));
let chooser = column()
    .gap(12.0)
    .child(label("Choose the accent color"))
    .child(color_panel(accent).accessible_label("Accent color"));
```

## Form controls

`checkbox`, `switch`, `slider` and `number_field` bind to signals, draw in the theme's colors, and work from the keyboard:

```rust
use smudge::widgets::{checkbox, number_field, slider, switch};

let grid = RwSignal::new(true);
let snap = RwSignal::new(false);
let opacity = RwSignal::new(0.8);
let width = RwSignal::new(12.0);
let form = column()
    .child(checkbox("Show the grid", grid))
    .child(switch("Snap to grid", snap))
    .child(slider(opacity, 0.0..=1.0, 0.05).accessible_label("Opacity"))
    .child(number_field("Width", width, 1.0..=512.0, 1.0));
```

A checkbox and a switch toggle on a press, Enter or Space. A slider sets the number under the pointer as it is pressed and dragged, and the arrow keys, Page Up, Page Down, Home and End move it. A number field reads what was typed when Enter is pressed and when the focus leaves it after an edit, moving it onto a step of the range. Enter then goes on to the handlers around the field, so it also presses the default button of a form. Text that is no number goes back to the signal's number, and neither Enter nor leaving the field writes the signal without a valid edit, so a number your code sets off the steps stays as it is until the user edits or steps it. The text has the decimals it takes to write the range's start and every step in full, so `0.25..=3.25` in steps of `1.0` shows 1.25 after 0.25, and a number off the steps is rounded to them for display only. Up, Down, the wheel while it holds the focus, and the arrows at its right step the number. Its first argument is the name a screen reader hears. It writes and reads `1234.5` unless `.locale` gives it [the language of the app](./localization#number-fields-and-charts). Every number a slider or a number field sets lies on a step and inside the range, counted from the range's start, except that Home and End take a slider to the exact ends whatever the step divides. At a maximum the steps do not reach, as in `0.0..=11.0` in steps of `3.0`, the keys that step up keep 11, an arrow that steps down goes to 6, one step below the last step, and Page Down goes to 0, while a press or a drag to the end lands on that last step, 9. A step can be as small as the numbers of the range can tell apart, so `0.0..=1e-8` in steps of `1e-10` works as `0.0..=1.0` in steps of `0.01` does. A screen reader hears each control's role, state and number, and can step a slider or a number field up and down.

A number field with `.drag_speed` also drags its number across its text, as a property panel's field does. A press that moves more than four logical pixels before it releases becomes a drag: the number follows the pointer from where the press began, clamped and stepped, and the field does not take the text caret. A press that stays still edits the text as before. While the button is held the press owns the number, so typing, the step keys, Enter and the wheel change nothing until it is released or cancelled, and an edit not yet committed is dropped if the focus leaves the field. Shift slows the drag tenfold for fine changes, and the field shows the column resize cursor over its text while it can be dragged:

```rust
use smudge::widgets::number_field;

let radius = RwSignal::new(12.0);
let size = number_field("Corner radius", radius, 0.0..=64.0, 1.0).drag_speed(0.5);
```

A control of your own that checks its input when the user moves on uses `on_focus_within`, which hears the focus enter the node or anything inside it, and leave them all.

## Radio groups

`radio_group(selected)` binds a group of choices to the signal that holds the chosen one. `.option(value, label)` adds a choice, and `.accessible_label` names the group:

```rust
use smudge::widgets::radio_group;

#[derive(Clone, PartialEq)]
enum Plan {
    Free,
    Pro,
}

let plan = RwSignal::new(Plan::Free);
let plans = radio_group(plan)
    .option(Plan::Free, "Free")
    .option(Plan::Pro, "Pro")
    .accessible_label("Plan");
```

The group is one Tab stop: Tab enters it at the chosen choice, or at the first when none matches the signal, and the next Tab leaves it. The arrow keys move the choice and the focus together, Down and Right to the next choice and Up and Left to the one before it, wrapping at the ends. Left and Right swap in a right-to-left group. A press on a choice, or Enter or Space on the focused one, chooses it. `.option_disabled(value, label, disabled)` adds a choice that can be neither chosen nor focused, which the arrows pass over, and `.horizontal()` lays the choices out in a row instead of a column. A screen reader hears the group, then each choice as a radio button with its place in the set, the chosen one checked.

## Range sliders

`range_slider(low, high, range)` puts two thumbs on one track with the stretch between them filled, for a filter that picks a from and a to:

```rust
use smudge::widgets::range_slider;

let low = RwSignal::new(20.0);
let high = RwSignal::new(80.0);
let price = range_slider(low, high, 0.0..=100.0)
    .step(5.0)
    .accessible_label("Price");
```

A press on the track moves the thumb it lies nearer to, and a drag moves the thumb it grabbed. Both `slider` and `range_slider` put their minimum on the right in a right-to-left subtree, so Right lowers the value and moves the thumb right. The color picker's gradient axes stay physical. A stylesheet sets [the sizes of the track and the thumbs](./themes#change-the-sizes-of-a-control). The thumbs never cross: a drag or a step that would cross stops at the thumb it meets, and a write from outside that crosses the pair swaps the two back. Each thumb is its own Tab stop, and the arrows step the thumb the keyboard is on, Page Up and Page Down by ten steps, and Home and End go to the ends, while a press on the track leaves the keyboard focus where it was. `.step` sets the size of one step, counted from the range's start. Without it, a step is a hundredth of the range. A screen reader hears a group named by `accessible_label` holding two sliders, named "minimum" and "maximum", or the names `.accessible_labels` gives them, each with its value and the stretch it can still move in. The range's ends should be finite numbers.

## Progress bars and spinners

`progress(fraction)` shows how far a task has come, and `spinner()` that a task is running whose length the app does not know:

```rust
use smudge::widgets::{progress, spinner};

let done = RwSignal::new(Some(0.25_f32));
let share = done.clone();

let status = column()
    .gap(Size::new(8.0, 0.0))
    .child(progress(move || share.get()).width(px(160.0)))
    .child(spinner());
```

The bound value is a share in hand or a closure that reads signals, so the bar follows its task. A share is clamped into 0.0 to 1.0 and fills the track from the left, and `None` shows a task of unknown length as a stripe that rides the track until the app learns the share. The bar takes no press and no keys, because it shows and changes nothing. A screen reader hears a progress bar with its share, and one with none as busy.

`spinner()` is an arc that turns once a second, measured to a line of the text around it, so it sits in a row beside a button or a label without extra sizing. Under reduced motion the stripe and the arc stand still and pulse slowly instead. A screen reader hears the spinner as busy too, and either control can take a name with `accessible_label` where the task it shows needs one.

An `animation-duration` in a stylesheet sets [how fast](/guide/themes#change-how-a-control-moves) the arc and the stripe move, and `0s` rests them.

The arc has round ends, and its line is an eighth of its size. A stylesheet changes both, and a `width` and a `height` together resize the arc:

```css
spinner { stroke-linecap: butt; }
spinner.large { width: 48px; height: 48px; stroke-width: 4px; }
```

In code, the same values are `stroke_cap` and `stroke_width`:

```rust
use smudge::core::path::LineCap;
use smudge::widgets::spinner;

let loading = spinner()
    .size(Size::new(48.0, 48.0))
    .stroke_width(4.0)
    .stroke_cap(LineCap::Butt);
```

## Tabs

`tabs(selected)` builds a row of tabs over their panels, and shows the panel of the tab `selected` names by index:

```rust
use smudge::widgets::tabs;

let shown = RwSignal::new(0_usize);
let side = tabs(shown)
    .tab("Entities", || label("Every entity of the map"))
    .tab("Textures", || label("The texture browser"));
```

A press on a tab shows its panel, and Left and Right move along the tabs and show each panel as they reach it. Every panel is built once and stays mounted, hidden while another shows, so what it holds, such as the text of a field or where a list was scrolled to, is there again when its tab comes back. Screen readers hear a tab list, its tabs with the shown one selected, and the panels.

Tabs that do not fit scroll. The shown tab comes into view when the arrows or your code select it, and when the room for the tabs changes.

`.scrolls(false)` leaves that out. The list then takes all the room its tabs need, which suits tabs in a page that scrolls as a whole:

```rust
let page = scroll(
    tabs(RwSignal::new(0_usize))
        .scrolls(false)
        .tab("Overview", || label("A long page")),
);
```

A stylesheet can then also put tabs that do not fit on several lines:

```css
tab-list { flex-wrap: wrap; }
```

`.vertical()` puts the tabs in a column beside their panels, as the pages of a settings window often are:

```rust
let settings = tabs(RwSignal::new(0_usize))
    .vertical()
    .tab("General", || label("The general settings"))
    .tab("Network", || label("The network settings"));
```

Up and Down then move along the tabs, and screen readers hear that the list is vertical. The column is as wide as its widest tab. It stands on the left, and on the right in a right-to-left layout. A stylesheet reaches these tabs through the class on their container, for example to give the column a fixed width:

```css
tabs.vertical tab-list { width: 160px; }
```

## Terminals

`terminal(io)` shows the screen of a terminal, as a program that runs in one expects it. It is behind the `terminal` [feature](/reference/features), which is off by default:

```toml
[dependencies]
smudge = { version = "0.8", features = ["terminal"] }
```

The app keeps one clone of the `TerminalIo` and gives the other to the view. What the program prints goes in with `feed`, and what the user types comes out with `take_input`:

```rust
use smudge::widgets::terminal::{TerminalExt, TerminalIo, terminal};

let io = TerminalIo::new();
let title = RwSignal::new(String::new());
let shown = title.clone();

let view = column()
    .child(label(move || shown.get()))
    .child(
        terminal(io.clone())
            .scrollback(5_000)
            .on_title(move |new| title.set(new.into()))
            .on_open_link(|address| println!("asked to open {address}"))
            .width(px(640.0))
            .height(px(400.0)),
    );

io.feed(b"\x1b[32mready\x1b[0m\r\n");
```

The terminal has as many columns and rows as fit into the view, and lines that were wrapped are wrapped anew when that changes. The text belongs to the `TerminalIo`, so a view that goes away and comes back, such as the one of a tab, shows the same screen. Output waits while no view shows it, so a program behind a closed view pauses once the queue is full.

`cargo run -p smudge --example terminal --features terminal` plays a recorded session.

### Connecting a program

Smudge starts no processes. A crate for pseudo-terminals, or the calls of the system, gives the app a side to read, a side to write and a way to set the size. This connects them, with a thread for each direction, because both can block:

```rust
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

use smudge::core::channel::channel;
use smudge::widgets::terminal::TerminalIo;

fn connect(
    io: &TerminalIo,
    mut output: impl Read + Send + 'static,
    mut input: impl Write + Send + 'static,
    resize: impl Fn(u16, u16) + 'static,
) {
    let size = io.clone();
    RenderEffect::new(move || {
        let (columns, rows) = size.grid();
        resize(columns, rows);
    });

    // The reader goes on once the terminal has all of its last piece.
    let (go_on, taken) = mpsc::channel();
    let waiting = Rc::new(RefCell::new(Vec::new()));
    let feed = {
        let (io, waiting) = (io.clone(), Rc::clone(&waiting));
        move || {
            let mut waiting = waiting.borrow_mut();
            if !waiting.is_empty() {
                let count = io.feed(&waiting);
                waiting.drain(..count);
                if waiting.is_empty() {
                    let _ = go_on.send(());
                }
            }
        }
    };
    let (room, again) = (io.clone(), feed.clone());
    RenderEffect::new(move || {
        if room.has_room() {
            again();
        }
    });
    let arrived = channel(move |piece: Vec<u8>| {
        *waiting.borrow_mut() = piece;
        feed();
    });
    thread::spawn(move || {
        let mut buffer = [0; 64 * 1024];
        while let Ok(count @ 1..) = output.read(&mut buffer) {
            if arrived.send(buffer[..count].to_vec()).is_err() || taken.recv().is_err() {
                break;
            }
        }
    });

    // The next input goes out once the program has taken the last one.
    let (keys, pressed) = mpsc::channel::<Vec<u8>>();
    let writing = RwSignal::new(false);
    let program = io.clone();
    let busy = writing.clone();
    RenderEffect::new(move || {
        if !busy.get() && program.has_input() {
            let mut bytes = Vec::new();
            program.take_input(&mut bytes);
            busy.set(keys.send(bytes).is_ok());
        }
    });
    let written = channel(move |()| writing.set(false));
    thread::spawn(move || {
        for bytes in pressed {
            if input.write_all(&bytes).is_err() || written.send(()).is_err() {
                break;
            }
        }
    });
}
```

Call `connect` where the view is built, so that its effects live as long as the view. Set `TERM` to `xterm-256color` and `COLORTERM` to `truecolor` in the environment of the program.

Neither direction grows without a limit. `feed` takes what fits into 1 MiB and returns how many bytes that were, and `has_room` tells when to come again. One frame reads at most 128 KiB, so a flood of output does not hold the window up. For the program, 64 KiB of keys and answers wait, and one paste of any size beside them. A key or a paste that does not fit is dropped as a whole, and `on_refused_input` hears of it. While an answer has no room, the terminal stops reading, so no answer is lost.

### Memory

The history keeps 10,000 rows, or as many as `scrollback` says, and drops the oldest first. A cell takes 16 bytes and a row up to 1 KiB more, for accents and links. With 3 MiB for the queues and the addresses of the links, 10,000 rows of 80 columns stay below 27 MB, and usual output takes about 17 MB. A program that gives every cell its own accents and its own link can make a cell take 80 bytes. All links together take at most 1 MiB, and later ones are plain text then.

### Keys and the mouse

All keys go to the program, Tab and Control+C included. On macOS, Command takes the place of Control and Shift in the first two rows.

| Keys | What they do |
|---|---|
| Control+Shift+C, Control+Shift+V | Copy the selected text, and paste |
| Control+Shift+A | Select everything |
| Shift with Page Up, Page Down, Home or End | Scroll through the history |
| Control+Tab, Control+Shift+Tab | Move the focus out of the terminal |
| Control+Shift+Space | Select with the keyboard: the arrow keys move, Shift extends, Enter copies and Escape ends |

A drag selects characters, a double click a word and a triple click a line. While a program asks for the mouse, it gets the clicks and the wheel, and Shift gives them back to the terminal. A middle click pastes the last selection on systems that have one. A finger scrolls, and selects from a long press on. For a menu of your own, `io.selected_text()` returns the selected text and `io.paste(text)` pastes one.

Links come from the program or from an address in the text that starts with `https://`, `http://`, `ftp://`, `file://` or `mailto:`. Control or Command and a click passes the address to `on_open_link`. The program chooses it, and the text on the screen can say something else, so check an address before you open it.

### What a program cannot do

The output of a program is not trusted. It can hold a file that someone else wrote, so the terminal leaves out on purpose what lets a text act on its own:

- It never writes to the clipboard and never tells what is in it.
- It opens nothing. Only a click of the user reaches `on_open_link`.
- It answers questions about the cursor, its size, its modes and its colors. It never sends back a text that the program chose, such as the title.
- A paste loses its control characters, so a copied text cannot press keys.
- Colors come from the theme. The sequences that change the palette do nothing.

Images, blinking text, control characters of eight bits, synchronized output and the extended keyboard protocols are not supported, and their sequences leave no trace on the screen. The keys of a number pad send what is printed on them in every mode.

### Colors

The colors follow the light and the dark theme. A stylesheet replaces them one by one, with 0 to 7 for the eight colors and 8 to 15 for the bright ones:

```css
terminal {
    --terminal-background: #101418;
    --terminal-foreground: #d5dbe1;
    --terminal-cursor: #ffb454;
    --terminal-1: #ff6b6b;
    font-size: 13px;
}
```

The font has to be monospace. The bundled one has no Chinese, Japanese and Korean characters and no emoji, so turn on `system-fonts` or [register a font](/guide/text-and-input) for them.

Assistive technology reads the rows that show as text that cannot be changed, with the cursor, the selection and the links.

## Writing your own

The button, the containers, the scroll view and the virtual list are composed from `panel`, `label` and the public element builders. A component of your own is the same thing, a function that returns an element:

```rust
fn stat(title: &'static str, value: RwSignal<u32>) -> Element<Panel> {
    column()
        .padding(px(12.0))
        .corner_radius(RadiusToken::MEDIUM)
        .background(ColorToken::SURFACE)
        .child(label(title).text_color(ColorToken::TEXT_MUTED))
        .child(label(move || value.get().to_string()).font_size(24.0))
}
```

A widget that paints something new, as the label and the text input do, implements the `Widget` trait from `smudge::core::widget`: it measures itself, paints into a list of operations, and describes itself to screen readers, while the element around it carries its style and event handlers. The [API docs](https://docs.rs/smudge-core/latest/smudge_core/widget/trait.Widget.html) describe the trait.
