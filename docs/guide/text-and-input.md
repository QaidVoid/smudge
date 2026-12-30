# Text and input

<p class="lead">Labels and the text input share one text system: shaped text, font fallback from the bundled fonts, and an editor that understands graphemes, words and input methods.</p>

In a right-to-left subtree, labels, rich text, text fields, and placeholders use a right-to-left paragraph base and start at the right edge. Latin runs still read left to right. In a left-to-right subtree, text stays left-aligned and its first strong character determines the paragraph base.

## Labels

```rust
use smudge::prelude::*;

let heading = label("Account").font_size(22.0);
let hint = label("Changes save automatically").text_color(ColorToken::TEXT_MUTED);
```

| Method | Effect |
|---|---|
| `font_size(18.0)` | Font size in logical pixels, before [the size of text the person chose](/guide/android#the-size-of-text). Use `em(1.5)` for one and a half times the parent's size. |
| `text_color(...)` | Glyph color, either a `Color` or a theme token. |
| `font_family(...)` | A named or generic `FontFamily`, or a `FontFamilies` list in fallback order. |
| `font_weight(700)` | Numeric weight. Regular is 400 and bold is 700. |
| `italic(true)` | Request an italic face. |
| `line_height(1.4)` | Line height as a multiple of the font size. |
| `text_align(TextAlign::Center)` | Where the lines sit in [width to spare](#alignment). |
| `max_lines(Option<u32>)` | The most lines shown, `Some(n)` or `None`. |
| `truncate(Truncate::Middle)` | Which part of a text that does not fit is left out: its `Start`, its `Middle` or its `End`. |

Each method also accepts a closure. Only `max_lines` and `truncate` are specific to labels.
The other seven work on any element and [inherit](./styling#text-style).
For a color closure, return a color or token converted with `.into()`.

A label wraps at the width its parent gives it, and its height follows the number of lines. A label with `max_lines` keeps its first lines and reports their height. When a label is truncated, its last visible line is cut back to fit an ellipsis at the reading end. The ellipsis goes on the left in a right-to-left paragraph, even if its last visible line contains only Latin text. The marker uses the cut run’s font if it has an ellipsis or a full stop. Otherwise the font fallback chain is searched for an ellipsis and then for a full stop; a full-stop marker uses three dots. The accessible value keeps the full text, so a screen reader reads what was cut. A width below the ellipsis's own advance leaves it standing alone and past the width.

`truncate` keeps the text on one line and says which part goes. `Truncate::Start` keeps the end of a path, and `Truncate::Middle` keeps both ends of an identifier or an address. An accent never loses its letter, and a line break shows as a space. `Truncate::End` cuts as `max_lines(Some(1))` does, or after the lines that `max_lines` allows. A label whose text can be selected is always cut at its end.

In every kind of text, a tab is as wide as four spaces of its font. It does not align to columns, so use a table or a row for those. Other control characters, except line breaks, show nothing and take no room.

```rust
use smudge::prelude::*;

let name = label("Long department name").max_lines(Some(2));
let open = label("Open-ended").max_lines(None);
let path = label("/home/ada/projects/orbit/notes.md").truncate(Truncate::Start);
let key = label("7f3c91d2e8a04b5611c0aa7e").truncate(Truncate::Middle);
```

### Alignment

`text_align` places the lines of a label or a rich text in a box wider than they are. Set it on a container, and every text below it follows:

```rust
use smudge::prelude::*;

let card = column()
    .text_align(TextAlign::Center)
    .child(label("12:40").font_size(40.0))
    .child(label("Round 3 of 8, then a rest of two minutes").max_lines(Some(2)));
```

In a stylesheet, write `.card { text-align: center; }` with `start`, `center` or `end`. Start and end follow the element's writing direction and not the script of the text: in a right-to-left element, `Start` is the right edge and `End` the left one. Each line is placed by itself, a cut line together with its ellipsis, and a line wider than its box begins at the start edge.

A label in a row is only as wide as its text and has no width to spare. Give it some with `grow(1.0)`, or move it with `justify_content` on the row. In a column, a label takes the whole width unless `align_items` or `align_self` says otherwise.

A new alignment repaints the text and lays nothing out.

Controls keep their text at the start edge, so a centered page does not center what is in them: buttons, checkboxes, switches, radio buttons, tabs, menus, dropdowns, tables, trees, toasts, the names and messages of fields, text fields, code views and diff views. Give a control an alignment of its own with a builder or a rule, such as `button { text-align: center; }`, which centers the lines of a caption that wraps. A caption on one line is only as wide as its text, so `justify_content(Justify::Center)` on the button centers it. A text field takes its alignment [the same way](#text-input), and a text area always starts its lines at the start edge.

### Default style

The root starts at 14 logical pixels, weight 400, upright, with a line
height of 1.3 and the color of `--text`. The font family depends on the
build's [font sources](#fonts) unless you choose one. Set properties on
the root for a whole window or on a container for just its subtree:

```rust
let size = RwSignal::new(15.0_f32);
let shown = size.clone();
let form = column()
    .font_size(move || shown.get())
    .line_height(1.4)
    .child(label("Name").font_weight(600))
    .child(text_input(RwSignal::new(String::new())).accessible_label("Name"))
    .child(label("Visible to everyone").italic(true))
    .child(button("Larger text").on_press(move || size.set(18.0)));
```

Pressing the button changes the font size of the whole form to 18 pixels.
Changing just the form's text color repaints without measuring again.

The prelude's `FontFamily` has `Serif`, `SansSerif`, `Monospace` and
`SystemUi` variants, plus `FontFamily::named("Brand")` for a specific name.
For a fallback, use `FontFamilies::from([FontFamily::named("Brand"), FontFamily::SansSerif])`.

For custom widgets, `Style::text` holds the `TextProps` declarations, including
`style.text.color`. A `Style` of your own starts from `Style::default()`. Set its
`font_size_in_em` when `text.size` is a multiplier rather than a pixel size.
`Widget::text_changed` receives the computed properties
at mount and when they change. During paint, `cx.text()` reads the same
`ComputedText`. Use `TextStyle::from(cx.text())` for shaping. A `TextStyle`
literal takes `smudge::text::FontFamily`, not the builder's `FontFamily`,
and includes `italic: false` for upright text. Use `..TextStyle::default()`
to fill the fields you do not set.

## Rich text

`rich_text` shows one wrapping paragraph made of spans, each with its own weight, slant, family, color, background, strikethrough or link:

```rust
use std::rc::Rc;

use smudge::prelude::*;

let status = RwSignal::new(String::from("passing"));
let shown = status.clone();
let summary = rich_text(move || {
    Rc::from([
        Span::new("The build is ", SpanStyle::default()),
        Span::new(
            shown.get(),
            SpanStyle {
                weight: Some(FontWeight::BOLD),
                color: Some(ColorToken::ACCENT.into()),
                ..SpanStyle::default()
            },
        ),
        Span::new(". Read the ", SpanStyle::default()),
        Span::link("log", || println!("open the log")),
        Span::new(" or run ", SpanStyle::default()),
        Span::new(
            "cargo test",
            SpanStyle {
                monospace: true,
                background: Some(ColorToken::SURFACE_HOVER.into()),
                ..SpanStyle::default()
            },
        ),
        Span::new(" again, not ", SpanStyle::default()),
        Span::new(
            "cargo check",
            SpanStyle {
                strikethrough: true,
                ..SpanStyle::default()
            },
        ),
        Span::new(".", SpanStyle::default()),
    ])
})
.code_size(em(0.9));
```

| `SpanStyle` field | Effect |
|---|---|
| `weight` | The span's weight, or `None` for the paragraph's. |
| `italic` | Sets the span in the italic face of its family. |
| `monospace` | Uses the [`::code` part](./styling#parts), which defaults to the generic monospace family. |
| `color` | A `Color` or a token. With `None`, links use `::link` and other spans use the paragraph's text color. |
| `background: Option<ColorValue>` | A `Color` or a token. With `None`, code spans use the background from `::code` and other spans have no background. |
| `strikethrough: bool` | Draws a line through the span when `true`. Defaults to `false`. |
| `link` | A handler a click on the span runs, which makes the span a link. `Span::link(text, handler)` builds one, and keeps the handler running the newest code across hot patches. |
| `size: Option<f32>` | An explicit size in logical pixels takes precedence. With `None`, code spans use `code_size` if set, then the `::code` size, which defaults to the paragraph's size. Other spans use the paragraph's size. A line that mixes sizes is as tall as its largest run needs. |
| `hint: Option<Rc<str>>` | Text shown in a tooltip below the link's line while the pointer rests on the span's link, or `None` for no tooltip. A span with no link ignores it. |

The paragraph inherits the same properties as a label. A span's own settings take precedence. Use `.code_size(em(0.9))` on the paragraph to size its monospace spans relative to the paragraph, leaving spans with an explicit size alone. A change that touches only colors, backgrounds or strikethrough repaints the paragraph without laying it out again. Any change to the text, a weight, a slant, a family, a size or which spans are links lays it out again. A change to a hint does neither.

A span background fills the line box behind its text, with hanging whitespace at line ends trimmed. The line box is the line's full extent as laid out, which need not match the configured line height. Its rounded corners use `RadiusToken::SMALL` from the theme. Strikethrough uses the span's resolved text color.

By default, [`::link`](./styling#parts) gives links the theme's link color and an underline. If you remove the underline, keep a cue other than color. The pointer shows the pointing cursor over it, and a press and a release over the same link run its handler once. The paragraph responds to the pointer over its links alone, so a press on its plain words reaches the row or button around it. Tab and Shift+Tab move between links in reading order. A focused link has a ring around its text, and Enter runs the same handler as a click. A link that wraps stays one stop. The accessible value is the paragraph's whole text.

### Sizes and hints

A span can set its own font size, as smaller inline code does, and a link can carry a hint, which shows in a tooltip below the link's line once the pointer rests on it, with the delay of `tooltip`, and hides when it leaves. A hint on a span with no link shows nothing. Here the code is set a little smaller than the paragraph's 15 pixels, and the link shows where it leads:

```rust
use std::rc::Rc;

use smudge::prelude::*;

let note = rich_text(Rc::from([
    Span::new("Run ", SpanStyle::default()),
    Span::new(
        "cargo test",
        SpanStyle {
            monospace: true,
            size: Some(13.5),
            ..SpanStyle::default()
        },
    ),
    Span::new(" and read the ", SpanStyle::default()),
    Span::new(
        "guide",
        SpanStyle {
            hint: Some(Rc::from("https://example.com/guide")),
            ..Span::link("guide", || println!("open the guide")).style
        },
    ),
    Span::new(".", SpanStyle::default()),
]))
.font_size(15.0);
```

## Selecting text

Labels and rich text are read-only, and a `selection_scope` lets the user select across many of them and copy the selection:

```rust
use std::rc::Rc;

use smudge::prelude::*;

let lines: Rc<[String]> = Rc::from([
    String::from("The build started."),
    String::from("All 412 tests passed."),
]);
let texts = Rc::clone(&lines);
let transcript = selection_scope(
    || Rc::from([0usize, 1]),
    move |at: &usize| texts[*at].clone(),
    move || {
        column()
            .child(label(lines[0].clone()).selectable(0usize))
            .child(label(lines[1].clone()).selectable(1usize))
    },
);
```

The scope takes the keys of every block in order, mounted or not, and a way to read any block's text. The keys closure must read the signals its list changes with, and return the same `Rc` until the list changes, since the scope reads the order again only then. A label or a paragraph takes part with `.selectable(key)`, with the key it has in that list, from the `SelectableExt` trait. Outside a scope, `.selectable` does nothing.

A press on a block starts a selection, and a double click selects a word. Hover styling does not get in the way. Clicking a pressable row, button or link activates it without clearing the selection. Dragging from one selects instead once the pointer moves four logical pixels, unless an inner control takes the drag. A drag that starts in a gap anchors at the nearest visible block. A scroll view inside the scope can scroll while the drag is held past its edge, and the selection follows the rows that pass its edge.

Ctrl+C, or Cmd+C on macOS, copies the selected text of every block in order, with a newline between blocks. Copy works when the scope or a descendant has focus. A focused text field copies its own selection first, if it has one. A press on a nonfocusable row or link gives focus to the scope. Shift with the arrow keys extends the selection by a character or a line, and with Ctrl or Alt by a word, crossing into the next block at a block's edge. Shift with Home or End extends it to the start or end of the line, and with Ctrl or Cmd to the start or end of the whole scope. The scroll views around the block that holds the end the keyboard moves follow it. Ctrl+A, or Cmd+A, selects every block, and Escape clears the selection. With nothing selected, the arrow keys pass to the view around the scope. The selection is kept by key and offset, so it survives a virtual list unmounting the rows it covers: copy reads their text through the scope, and a row that mounts again shows its part. When the keys change, the selection keeps the blocks that remain, so trimming the oldest lines of a log keeps the rest of it. `text_of` must return the text a block shows: a label's text, or a paragraph's span texts joined with nothing between them.

A finger does not select by dragging, because that scrolls. It selects with a long press or a double tap, as [Selecting by touch](#in-a-selection-scope) describes.

### Selecting across a virtual list

Markdown views reveal the row and then the exact caret when a keyboard selection moves into text outside the mounted window. A custom virtual list can do the same with `selection_scope_revealing`. The callback scrolls the list to the key so it mounts, and the mounted widget brings the caret itself into view. If the list follows its end, pass its follow signal in place of `None` so keyboard selection pauses following. Ctrl or Cmd with Home or End moves to the scope's start or end. Hold Shift to extend the selection.

```rust
use std::rc::Rc;

use smudge::prelude::*;
use smudge::text::selection_scope_revealing;
use smudge::widgets::virtual_list_keyed_revealing;

let keys: Rc<[usize]> = (0..200).collect::<Vec<_>>().into();
let list_keys = Rc::clone(&keys);
let reveal = RwSignal::new(None);
let request = reveal.clone();
let transcript = selection_scope_revealing(
    move || Rc::clone(&keys),
    |key: &usize| format!("Log line {key}"),
    move |key| {
        request.set(Some(*key));
        true
    },
    None,
    move || {
        let rows = Rc::clone(&list_keys);
        virtual_list_keyed_revealing(
            move || Rc::clone(&rows),
            |key| *key,
            24.0,
            |key| label(format!("Log line {key}")).selectable(*key),
            reveal.clone(),
        )
        .height(px(120.0))
    },
);
```

## Fonts

The default build embeds Noto Sans in regular, bold, italic and bold italic, and Noto Sans Mono, so text looks the same on every machine and nothing is read from the system. Enable the `system-fonts` feature of `smudge` to add the fonts installed on the machine, for scripts and families the bundled fonts do not cover. It is not available on the web, and a [static program](./small-binary#fonts-of-the-machine) on Linux uses it only for what the bundled fonts lack. The generic families resolve to the system's choices first and, with `bundled-fonts` on as it is by default, keep the bundled faces as the fallback, so a machine without usable fonts still lays text out. [Shipping a small binary](./small-binary) covers turning the bundled faces off.

A variable font uses its italic axis, or its slant axis when it has only that. Text that asks for an italic that no face or axis of its family can draw is drawn slanted, and text that asks for a weight more than 200 above the closest face's is drawn widened, unless that face has a weight axis. Noto Sans Mono has a regular face only, so bold or italic monospace text is drawn this way, while a semibold over a regular face draws at the regular weight.

Emoji and other color glyphs draw in color on both renderers, from a font's COLR layers or its color bitmaps. The bundled fonts have no emoji, so they come from a font that has them: the machine's emoji font through `system-fonts`, such as Noto Color Emoji on Linux, or one the app registers. Each glyph draws the first form that works, in the order COLRv1, COLRv0, a CBDT or sbix color bitmap, a monochrome bitmap, then its outline, so a font with damaged color tables still draws its outlines. Parts the font paints in the text color follow the text's color, and the rest keeps the font's own colors. A monochrome strike uses the text color at its native physical size; a glyph with no outline uses the nearest strike at or above that size, or the largest smaller one. The text color's alpha fades the entire glyph, including its palette colors, without changing how its layers cover one another. A slant for a missing italic applies to color glyphs. Widening for a missing bold leaves them at their own weight: a color glyph is a picture, and widening a picture has no defined result.

Turning on `system-fonts` makes the installed fonts available but does not change the default style, which names the bundled sans so text never depends on the host. Name a generic family to use the host's faces, for example its interface font for a subtree:

```rust
use smudge::prelude::*;

fn root() -> Element<Panel> {
    column()
        .font_family(FontFamily::SystemUi)
        .child(label("Drawn in the host's interface font"))
}
```

### Your own fonts

An application ships fonts of its own by embedding the files with `include_bytes!` and registering them with the text system, which works the same on the desktop and on the web. `register_font` takes a font file or a font collection file, and answers the names of the families it carries, or an error when the data holds no font. Text uses a registered face wherever its style names the family, through `FontFamily::named`, here for the whole window:

```rust
use smudge::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    TextSystem::with(|system| system.register_font(include_bytes!("../assets/Brand.ttf")))?;
    run(WindowOptions::default(), || {
        column()
            .font_family(FontFamily::named("Brand"))
            .child(label("Drawn in the brand font"))
    })?;
    Ok(())
}
```

`prefer_family(generic, family)` makes a family the first choice of a generic family such as sans serif, so text whose style names the generic family uses it, and the families behind it cover what it lacks.

A registered face joins the family of the same name registered before it, a bundled one included, behind that family's faces. For each character, text uses the first face of the right weight and style that has a glyph for it, so a font split into one file per script works by registering every file. A registered family takes the place of an installed family of the same name, so text that names it lays out the same on every machine, which means registering every face of it the application uses. Register fonts on the thread that runs the window. Registering before it shows, as above, means the first frame already draws in them. If non-empty text is laid out before the system has any font, Smudge reports the missing registration once, on stderr or in the browser console. An unknown explicitly named family also warns once and uses fallback.

A font registered later, or a family preferred later, applies to the text already on screen too. Every label, paragraph, input and canvas that lays text out is laid out again with the new fonts in the next frame, so an application that fetches its fonts after it starts, as a web application often does, shows the fallback font only until they arrive:

```rust
use smudge::text::{GenericFamily, TextSystem};

fn use_fetched_font(data: Vec<u8>) {
    TextSystem::with(|system| {
        if let Ok(families) = system.register_font(data)
            && let Some(family) = families.first()
        {
            let _ = system.prefer_family(GenericFamily::SansSerif, family);
        }
    });
}
```

Nothing is laid out again while the fonts stay the same.

A variable font is one file that carries a whole range of weights along an axis, and often an italic too. Text set in one draws at the weight it asks for, so a family registered as a single variable file serves every weight from its lightest to its heaviest, a 450 or a 650 included, with no face per weight. A family of static faces has only the weights its files hold, and a weight between them takes the closest.

With the default features, the bundled faces stay compiled in as the fallback for text the registered fonts do not cover. An application whose fonts cover all its text can leave them out with the `app-fonts` feature, as [Shipping a small binary](./small-binary#app-fonts) describes. The first family it registers then serves text in the default style and monospace text too.

### Scripts without spaces

Chinese and Japanese wrap between characters out of the box. Thai, Lao, Khmer and Burmese write words without spaces between them, so finding a place to wrap needs a dictionary. Turn on the `complex-scripts` feature of `smudge` to compile the dictionaries in:

```toml
[dependencies]
smudge = { version = "0.7", features = ["complex-scripts"] }
```

It also makes double-click and word movement select whole words in Chinese and Japanese. It adds about 3 MB to every binary and about 5 percent to the layout time of other text, which is why it is off by default.

## Text input

```rust
let email = RwSignal::new(String::new());
let preview = email.clone();

let form = column()
    .gap(8.0)
    .child(
        text_input(email)
            .width(px(280.0))
            .height(px(32.0))
            .padding_xy(Size::new(8.0, 6.0))
            .placeholder("you@example.com")
            .border(1.0)
            .border_color(ColorToken::BORDER),
    )
    .child(label(move || format!("Sending to {}", preview.get())));
```

`text_input(signal)` edits one line of text bound to a `RwSignal<String>`. Every edit writes the signal, and a write from elsewhere replaces the text and moves the caret to the end. `placeholder` shows a hint while the text is empty.

`text_align` places the line when the field has width to spare:

```rust
use smudge::prelude::*;

let amount = text_input(RwSignal::new(String::new()))
    .width(px(120.0))
    .text_align(TextAlign::End)
    .placeholder("0.00");
```

`Start` and `End` follow the writing direction: `End` is the right edge in a left-to-right field and the left edge in a right-to-left one. The placeholder, the text and the caret share the alignment, and `End` leaves room for the caret past the last character. Text wider than the field scrolls instead.

`purpose` tells an on-screen keyboard what the text is for, so it shows digits for `ImePurpose::Number`, the `@` for `ImePurpose::Email`, the keys of a telephone for `ImePurpose::Phone` and a slash for `ImePurpose::Url`:

```rust
use smudge::core::input::ImePurpose;

let age = text_input(RwSignal::new(String::new())).purpose(ImePurpose::Number);
```

It checks nothing. The field still takes any text, so check the value where you use it. The keyboard decides which keys it shows. [Android](/guide/android#text-input-and-the-keyboard) learns each purpose, and so does an input method on Wayland. Everywhere else these four change no keyboard.

The input also has [`on_key_first`](#area-keys) to handle keys before its editor, but returning `Handled::No` leaves it single-line.

### Editing

| Input | Action |
|---|---|
| Left, Right | Move by grapheme, or by word with Ctrl or Alt held. Shift extends the selection. |
| Home, End | Jump to the start or end of the text. Shift extends the selection. |
| Backspace, Delete | Delete by grapheme, or by word with the word modifier. |
| Click, drag, double click | Place the caret, select, select a word. |
| Ctrl or Cmd with A, C, X, V | Select all, copy, cut, paste. |
| Ctrl or Cmd with Z | Undo, a typed word at a time. Add Shift to redo, or use Ctrl with Y outside macOS. |

The caret is its own node, so a blink repaints the caret's thin rectangle and nothing else. While the window is in the background, the focused field hides its caret and its selection and stops blinking, so it wakes nothing until the window comes back.

### Input methods

While an input method composes, for example typing pinyin for Chinese or romaji for Japanese, the composition is drawn underlined in the field and does not reach the signal. The candidate window is placed at the caret. Committing writes the chosen text. Escape, a click elsewhere, an empty commit from the input method or an input method that stops drops the composition and leaves the value untouched. [Android](/guide/android#text-input-and-the-keyboard) is different: the word being composed is part of the text there and reaches the signal.

### Clipboard

Copy, cut and paste use the system clipboard on the desktop. Wayland uses the compositor's data-control protocol when available. Otherwise, a Wayland window uses its core data device, including on GNOME. Copy on that route needs keyboard focus and a recent input event on the current seat. If neither route is available, Smudge falls back to an in-memory clipboard inside the application. In a browser, copy, cut and paste use the browser’s clipboard events while the canvas has focus. Custom widgets can handle the same actions with `Element::on_clipboard`. Outside a clipboard event, a copy such as one from a button press asks the browser to write the text during the press, and reading the clipboard is unavailable. On Android the app can read the clipboard only while the person pastes, as [On Android](/guide/android#platform-services) describes.

A single-line input flattens line breaks into spaces, so multi-line clipboard content, an input method commit or a write to the signal stays one line, and the input writes that line back to the signal. A paste into a text area keeps the breaks.

A field does not wait for the text of a paste. On Wayland another program sends it, which can take a moment. The field works meanwhile, and the text goes to the caret, or replaces the selection, once it is there. Several pastes keep their order. A field that was switched off or removed in the meantime takes no text, and the paste ends without a text when the other program sends nothing for a second or is not done after ten.

In your own handlers, `smudge::core::clipboard::read` does the same and calls you with the text. `clipboard::with(|clipboard| clipboard.get())` returns it directly, and stops the app for up to a second when the other program does not answer.

On X11, and on Wayland if the compositor keeps it, a middle click pastes what was selected last in any program. A text field, a text area and a `selection_scope` tell the system what the person selected, once the drag ends or the key comes up. A password never does, and an empty selection leaves the last one as it is. The click puts the caret where the pointer is, gives the field the focus and pastes there. An `on_button_down` of your own on the field takes the place of all this. On other systems a middle click on a field does nothing. `Clipboard::selection` and `clipboard::read_selection` reach the same text from your own code.

Two calls of `Clipboard` differ between the systems. `try_set_sensitive` copies a secret and asks the system not to show or keep it, and `has_text` tells whether there is text to paste:

| System | What the mark of a secret does | How `has_text` finds out |
|---|---|---|
| Windows | Keeps the text out of the clipboard history and off the person's other devices. | Reads the whole text. |
| macOS | Asks clipboard managers to leave it out. macOS itself does not look at the mark. | Reads the whole text. |
| Linux | Asks clipboard managers to leave it out. Klipper does so, and others may ignore it. | Reads the whole text, and can wait a second or longer for an app that does not answer. |
| Android | Hides the text in the preview that version 13 and later show after a copy. | Looks at the description only, without a notice to the person. |
| Web | Nothing, because browsers have no such mark. | Answers during a paste, and is `false` at any other time. |

The mark never hides the text from an app that pastes it.

### Images on the clipboard

With the `image` feature an app copies and pastes images on Linux, on Windows, on macOS and on the web. `copy_image` puts an `Image` on the clipboard, and `copy_image_with_text` adds a text for programs that take no images. `paste_image` calls you with the image, or with `None` if there is none that the app can decode.

```rust
use smudge::core::image::Image;
use smudge::core::input::{ClipboardAction, Handled};
use smudge::image::{copy_image_with_text, paste_image};
use smudge::prelude::*;

let picture = RwSignal::new(None::<Image>);
let shown = picture.clone();

let frame = panel()
    .size(Size::new(320.0, 200.0))
    .focusable()
    .on_clipboard(move |action| {
        match action {
            ClipboardAction::Copy => {
                if let Some(image) = picture.get() {
                    copy_image_with_text(&image, "A pasted picture");
                }
            }
            ClipboardAction::Paste => {
                let picture = picture.clone();
                paste_image(move |image| {
                    if image.is_some() {
                        picture.set(image);
                    }
                });
            }
            ClipboardAction::Cut => return Handled::No,
        }
        Handled::Yes
    })
    .child(image(move || shown.get()));
```

- **Formats.** Other programs get a PNG. A paste takes a PNG, and WebP, JPEG, GIF or ICO where the app has the feature with that decoder. On Windows and macOS it takes only a PNG, and a program that copies no PNG pastes nothing.
- **Nothing waits for a paste.** The bytes come and are decoded beside the app, and the callback runs in a later frame. An image that the app itself copied comes back at once. On Windows and macOS it does so only until the system has it, and then it is decoded like any other one. In a browser the decoding runs on the page's only thread.
- **A pasted image comes from a stranger.** It may have 64 MiB of encoded bytes, 16,384 pixels on a side and 256 MiB of decoded pixels. Smudge checks the size that the image claims before it reserves memory. An image that is damaged, too large, or stops halfway for five seconds gives `None`.
- **A copy is encoded when another program asks for it,** on a thread of its own. The other program waits until the whole PNG is there and never gets a part of it as if it were all. An app that ends first stays for up to two seconds for those who already asked. After that they get no image. Windows and macOS keep the image after the app ended, so there the encoding starts with the copy, on a thread of its own too, and other programs see the image once it is done. An app that ends before that waits up to two seconds for it. In a browser the copy encodes the image at once, which holds up the page for a large one.

`copy_image` returns `false` where the system has no way for it, and `paste_image` then gives `None`. See [Known limits](/reference/limits#platforms).

### Passwords

```rust
let password = RwSignal::new(String::new());
let shown = RwSignal::new(false);
let masked = shown.clone();

let fields = column()
    .gap(8.0)
    .child(
        text_input(password)
            .password(move || !masked.get())
            .accessible_label("Password")
            .width(px(280.0))
            .border(1.0)
            .border_color(ColorToken::BORDER),
    )
    .child(smudge::widgets::checkbox("Show password", shown));
```

`password` masks the field while its value reads `true`, drawing one bullet for each character typed, and bullets for an input method's composition too. The signal holds the text, and the field shows nothing else: a screen reader hears a password field and the bullets, and a copy or a cut does nothing while the text is hidden. While it is shown, a copy or a cut marks it as a [secret](#clipboard). On Wayland the input method is also told the text is a password, so it suggests and learns nothing. On Windows and X11, which cannot tell it, the field turns the input method off and takes plain keys, as native password fields do, and accents typed with dead keys still work. macOS combines those accents only through the input method, so there it stays on, and one may show what it composes in a window of its own. Paste and undo work as usual. A word move goes to the start or the end, word deletion takes everything before or after the caret, and a double click selects it all, because a word would tell where the text breaks. A backspace takes a whole character, accent and all. Binding the mask to a toggle, as here, shows the text and hides it again with the caret and the selection where they were.

A password field also keeps its text from an input method that reads the text around the caret, and stays that way while it shows the password. For a text that is secret and no password, such as a card number, `sensitive(true)` on a text input or a text area does only that:

```rust
let card = text_input(RwSignal::new(String::new())).sensitive(true);
```

A text input with `purpose(ImePurpose::Password)` holds a secret as well, also when nothing masks it: an input method cannot read it, and a copy or a cut marks it as a secret. If its text is none, call `sensitive(false)` after `purpose`.

### Invalid fields

```rust
let width = RwSignal::new(String::from("24"));
let current = width.clone();

let width_field = field(
    "Width",
    text_input(width)
        .border(1.0)
        .border_color(ColorToken::BORDER),
)
.hint("Width in pixels")
.error(move || {
    if current.with(|text| text.parse::<u32>().is_ok()) {
        String::new()
    } else {
        String::from("Enter a whole number")
    }
});
```

`field` puts the name above the control and reserves one message line below it. The application computes the reason. A nonempty `.error(...)` shows that reason in the theme's `ERROR` color, marks the control invalid, and supplies the reason as its accessible description. A bordered text input or text area uses `ERROR` for its invalid border. An empty reason clears the error and restores the `.hint(...)`, if set. Keep messages short enough to fit on one line. A longer message may be truncated on screen, but the accessible description keeps its full text.

The control keeps its own accessible name, invalid binding or description if it sets one. For a different layout, such as [names beside their controls](./layout.md#grid-layout), use `invalid` and `accessible_description` on the control and show the same reason in a separate label. `invalid_style` customizes the invalid look without changing what a screen reader hears.

### A longest text

```rust
const LONGEST: usize = 1_000;

let note = RwSignal::new(String::new());
let current = note.clone();

let note_field = field("Note", text_area(note).max_length(LONGEST)).hint(move || {
    match current.with(|text| text.chars().count()) {
        count if count < LONGEST => format!("{count} of {LONGEST}"),
        _ => format!("Full. Text beyond {LONGEST} characters is cut"),
    }
});
```

With `max_length`, a text input or a text area takes no more than that many characters from a person. A letter beyond it does nothing, and a paste brings as much as still fits. The number can be a callback that reads signals. The field counts `char`s, as `chars().count()` does, so an emoji can count more than once, and it never keeps only a part of one.

- **Your own text stays whole.** What your code writes to the signal is not cut, also when it is too long. A person can then only make it shorter, and undo does not go back to a text that is too long.
- **Input methods.** A composition can go beyond the limit, and is cut when it is committed. On Android, where the word being composed is part of the text, it is cut at once, and that ends the composition, as in Android's own fields.
- **Screen readers.** Text that a screen reader sets is cut like a paste. Android also hears the limit of the focused field.

The field shows no count and no message by itself. Work both out from the signal, as here. The callback runs only when the text changes, and `field` hands its hint to a screen reader as the description of the control.

A paste that is cut fills the field, so the message for a full field appears with it. Let it say that text is cut, as here, and a person notices that the end is missing. Only when the next character counts more than once and no longer fits does the count stop just below the limit.

## Text area

```rust
let draft = RwSignal::new(String::from("Dear reader,\n"));

let field = text_area(draft.clone())
    .width(px(360.0))
    .min_lines(4)
    .placeholder("Write your reply")
    .border(1.0)
    .border_color(ColorToken::BORDER);
```

`text_area(signal)` edits multi-line text bound to a `RwSignal<String>`, through the same editing machinery as the single-line input: the same undo, IME composition, clipboard and pointer behavior, now across paragraphs. Enter and Shift+Enter insert a line break and are handled, so they do not reach a parent's key handler; Enter with Ctrl, Cmd or Alt bubbles, so a parent can make it a submit shortcut. Paste keeps line breaks, and Windows line breaks become plain ones.

The area is at least one line tall, and `min_lines(n)` raises that floor to `n` lines of the area's computed text style, so a field of a few lines holds its size while the text is short and grows with it. Without an explicit height the area measures its whole text; with one it clips and scrolls, and the wheel scrolls it without moving the caret. A wheel the area cannot use, because its text fits or is already scrolled to its end in that direction, passes on to the page around it.

### Long documents

Use `text_area_document` with a `RwSignal<TextDocument>` when edits to a long document should not copy the whole text on each change. Cloning a `TextDocument` shares its storage. Values compare by revision, so a clone compares equal while a new edit produces a different value. Request a `String` only when a contiguous copy is needed, for example when saving.

```rust
use smudge::text::{TextDocument, text_area_document};

let draft = RwSignal::new(TextDocument::from("One line\nAnother line"));
let area = text_area_document(draft.clone())
    .width(px(480.0))
    .height(px(320.0));

let contents = draft.get().to_string();
```

Use `text_area` for short fields or when the rest of the app already expects a `String`. That binding copies the complete text on every edit. A highlights callback still receives the full displayed text with either binding, and projecting the document for a screen reader still reads its contents.

### Caret, selection and colored ranges

Bind `.selection(signal)` to a `RwSignal<CaretRange>` to read and set the caret and selection. `CaretRange` keeps the anchor and moving caret as byte offsets, plus the caret's affinity. Affinity chooses the side of a shared boundary, such as the end of one wrapped line or the start of the next. `CaretRange::new(anchor, caret)` and `CaretRange::at(offset)` default to downstream affinity; `CaretRange::with_affinity` selects a side explicitly. `range()` returns the ordered byte range. Edits and caret moves update the signal, and an external write moves the caret or selects text. Both ends are clamped to the text length and down to UTF-8 character boundaries. The start and end of the text use their only visual side.

With selection bound, replacing the value retains the bound range, clamped to the new text, rather than moving the caret to the end. If a handler writes both the value and selection before the next flush, the area applies the value first and then the selection, regardless of write order. No batching call is needed.

Complete only a collapsed selection. This button reads the token immediately before the caret, starting after the last whitespace, and replaces it only if it is `/he`. It writes the new value and then places the caret after `/help` in the same handler, preserving everything after the old caret:

```rust
use smudge::core::semantics::TextAffinity;
use smudge::text::CaretRange;

let draft = RwSignal::new(String::from("Ask /he about this"));
let selection = RwSignal::new(CaretRange::with_affinity(7, 7, TextAffinity::Downstream));
let completing = draft.clone();
let caret = selection.clone();

let composer = column()
    .child(text_area(draft).selection(selection).highlights(|text| {
        let mut spans = Vec::new();
        let mut offset = 0;
        for part in text.split_inclusive(char::is_whitespace) {
            let token = part.trim_end_matches(char::is_whitespace);
            if token.starts_with('/') {
                spans.push((offset..offset + token.len(), ColorToken::ACCENT.into()));
            }
            offset += part.len();
        }
        spans
    }))
    .child(button("Complete /help").on_press(move || {
        let range = caret.get();
        if range.anchor != range.caret {
            return;
        }
        let mut text = completing.get();
        let Some(before) = text.get(..range.caret) else {
            return;
        };
        let start = before
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(0, |(at, ch)| at + ch.len_utf8());
        if &before[start..] != "/he" {
            return;
        }
        text.replace_range(start..range.caret, "/help");
        completing.set(text);
        caret.set(CaretRange::at(start + "/help".len()));
    }));
```

`.highlights(...)` takes a `Fn(&str) -> Vec<(Range<usize>, ColorValue)>` callback and colors the returned byte ranges whenever the displayed text changes. Here it colors slash commands with the theme's accent token. Ranges may arrive in any order, and later ranges win overlaps. Both ends clamp to the text length and down to UTF-8 character boundaries. Empty or reversed ranges color nothing. A glyph cluster, including a ligature, takes the last intersecting range's color as a whole and is painted only once. These colors affect painting only, not text size or layout, and a theme switch repaints token colors without laying text out again.

During input-method composition, selection offsets and highlight ranges include the displayed preedit text, which is not yet in the value signal. An external selection write cancels composition before applying its offsets to the committed text. This includes a write that repeats the range the signal already holds, while the updates the area publishes itself leave the composition running. The completion handler uses `get(..caret)` so an offset not valid in the committed value does not panic.

### Area keys

| Input | Action |
|---|---|
| Up, Down | Move one visual line, keeping the caret's horizontal position across lines. Shift extends the selection. |
| Page Up, Page Down | Move several lines at a time. |
| Enter | Insert a line break. |
| Home, End | Move to the start or end of the visual line. Shift extends the selection. |
| Ctrl or Cmd with Home, End | Move to the start or end of the whole text. |
| Left, Right, Backspace, Delete | As in the single-line input. Left and Right cross line breaks. |
| Ctrl or Cmd with A, C, X, V, Z | Select all, copy, cut, paste, undo. |

`on_key_first` takes a `FnMut(&KeyEvent) -> Handled` callback that runs before the area's editor. Return `Handled::Yes` to stop the key without editing or bubbling, or `Handled::No` to keep the field's normal editing and bubbling behavior. For example, Enter without Shift sends the draft to a captured signal, while Shift+Enter returns `Handled::No` so the area inserts a newline:

```rust
use smudge::core::input::{Handled, Key};

let draft = RwSignal::new(String::new());
let submitted = RwSignal::new(String::new());
let sending = draft.clone();
let sent = submitted.clone();

let composer = text_area(draft).on_key_first(move |event| {
    if event.pressed && event.key == Key::Enter && !event.modifiers.shift {
        sent.set(sending.get());
        sending.set(String::new());
        return Handled::Yes;
    }
    Handled::No
});
```

The callback receives releases and repeats as well as presses, so this recipe checks `pressed` before sending. While an input method is composing text in the field, the field skips the callback and handles keys normally, so Enter that confirms an input method's candidate does not send the draft. Each field keeps one callback, and calling `on_key_first` again replaces it.

`on_editor_key` is the same callback with one more argument, the `Editor` of the field, for a key that reads or changes the text. It has the place of `on_key_first`, so a field has one or the other. `replace_ranges` changes several places at once and sets the selection, and undo takes that back in one step. Its offsets count bytes of the displayed text. This one puts a copy of the line below it on Ctrl+D:

```rust
use smudge::core::input::{Handled, Key};
use smudge::text::CaretRange;

let notes = RwSignal::new(String::from("one\ntwo"));

let area = text_area(notes).on_editor_key(|editor, event| {
    let duplicate = matches!(&event.key, Key::Character(key) if key == "d");
    if !event.pressed || !event.modifiers.control || !duplicate {
        return Handled::No;
    }
    let caret = editor.caret_range().caret;
    let line = editor.paragraph_range(editor.paragraph_at(caret));
    let copy = format!("\n{}", editor.text_in(line.clone()));
    editor.replace_ranges(
        &[(line.end..line.end, &copy)],
        CaretRange::at(caret + copy.len()),
    );
    Handled::Yes
});
```

Text wider than the area wraps at the width its parent gives it, or stays in one line and scrolls sideways after [`wrap_lines(false)`](#lines-gutters-and-drawings). When the text is taller than the area, the view scrolls just enough to keep the caret visible after every edit and caret move.

### Lines, gutters and drawings

A log, a chat field or an editor often needs something beside the text or behind it. A text area has a few places for that, and the app fills them:

| Method | What it does |
|---|---|
| `wrap_lines(false)` | Keeps every line in one piece and scrolls sideways to the caret. |
| `gutter(Gutter::new(width, paint))` | Adds a column at the start edge. The text, the caret and the scrolling keep to the rest. |
| `paint_behind(paint)` | Draws behind the selection and the text. |
| `paint_over(paint)` | Draws over the text and under the caret. |
| `paragraph_highlights(colors)` | Colors one line at a time, for the lines in sight. |
| `on_paragraphs_changed(handler)` | Tells which lines an edit replaced, before the frame that shows it. |

The drawings get a `TextPainter`. Its `paragraphs` hands you the lines in sight alone, each with its index, its bytes, its place and its size, and `range_rects` with the boxes of a range in it. A line of the text is one paragraph here, also when it wraps into several rows. This log has a bar and a background at each line that starts with `error`:

```rust
use smudge::core::geometry::{Corners, Rect};
use smudge::core::paint::PaintOp;
use smudge::text::{Gutter, TextPainter};

fn mark_errors(painter: &TextPainter, color: ColorToken) {
    let (area, top) = (painter.area(), painter.origin().y);
    painter.paragraphs(|line| {
        let text = painter.editor().text_in(line.byte_range());
        if text.starts_with("error") {
            let y0 = top + line.offset().y;
            painter.push(PaintOp::FillRect {
                rect: Rect::new(area.x0, y0, area.x1, y0 + line.size().height),
                radius: Corners::ZERO,
                brush: painter.theme().color(color).into(),
            });
        }
    });
}

let log = RwSignal::new(String::from("started\nerror: no route\nstopped"));

let view = text_area(log)
    .wrap_lines(false)
    .gutter(Gutter::new(
        |_, _| 6.0,
        |painter| mark_errors(painter, ColorToken::ERROR),
    ))
    .paint_behind(|painter| mark_errors(painter, ColorToken::ERROR_SURFACE))
    .height(px(240.0));
```

`width` runs again after every edit and whenever a signal it reads changes. It gets the editor and the text style of the gutter, for a column that is as wide as its numbers. `Gutter::on_press` hears a press with the line beside it. A press that it answers with `Handled::No` goes on to the text. A stylesheet reaches the gutter as [`text-gutter`](/reference/style-names#text-and-painted-parts). Screen readers, the selection and a copy leave it out, so put nothing there that the text does not say as well.

A drawing is made again after a change of the text, the selection, the scrolling, the focus or the theme. When it depends on another signal, let a binding of the area read that signal and return `Dirty::Paint`. `highlights` gets the whole text after every edit, which is the simplest way for a short one. For a long text, keep the colors by line with `on_paragraphs_changed` and hand them out with `paragraph_highlights`. The [code editor](/guide/markdown#editing-code) is made of these parts alone.

## Your own editor

A widget that draws and edits its own text can work with an input method that does more than type, as a phone's keyboard does. Such a keyboard reads the text around the caret, replaces a word it has already written and moves the caret. The library's fields support all of it. A widget of your own does with the `smudge::core::editor` module:

```rust
use std::ops::Range;

use smudge::core::editor::{
    EditorChangeKind, EditorEdit, EditorLink, EditorSpan, EditorState, editor_change,
};
use smudge::core::paint::PaintOp;
use smudge::core::tree::Dirty;
use smudge::core::widget::{PaintCx, Widget};

#[derive(Default)]
struct Line {
    text: String,
    selection: (usize, usize),
    composing: Option<Range<usize>>,
    link: EditorLink,
}

impl EditorState for Line {
    fn editor_link(&self) -> &EditorLink {
        &self.link
    }

    fn editor_span(&self) -> EditorSpan {
        EditorSpan::new(self.text.len(), self.selection, self.composing.clone())
            .unwrap_or_default()
    }

    fn editor_boundary(&self, byte: usize) -> bool {
        self.text.is_char_boundary(byte)
    }

    fn editor_text(&self, range: Range<usize>, visit: &mut dyn FnMut(&str)) {
        visit(self.text.get(range).unwrap_or_default());
    }
}

struct LineEditor(Line);

impl Widget for LineEditor {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    fn editor_state(&self) -> Option<&dyn EditorState> {
        Some(&self.0)
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        let kind = if edit.replace.is_empty() {
            EditorChangeKind::Selection
        } else {
            EditorChangeKind::Text
        };
        editor_change(&mut self.0, kind, |line| {
            for (range, new) in edit.replace.iter().rev() {
                line.text.replace_range(range.clone(), new);
                line.link.replaced(range.clone(), new.len());
            }
            line.selection = edit.selection;
            line.composing = edit.composing.clone();
        });
        Some(Dirty::Paint)
    }
}
```

`paint` is left out here. It draws the text, the selection and an underline under the composing range.

- **`EditorState` shows the text.** Every offset is a byte offset into the whole text. The app takes as much of it as the input method can use, counts in the platform's units for you and never asks for half a character.
- **`editor_change` surrounds every change** of the text, the selection or the composing range, whoever makes it: your key handler, a bound value, a timer. The input method then hears about it. Say `Text` when the text can change and `Selection` when it stays, because after a `Text` change the input method takes its copy of the text for old. Work out what you replace inside the closure, from the editor it gets. `EditorLink` ties the editor to the app while it has the focus, so without the focus this costs next to nothing.
- **`EditorLink::replaced` says what a change replaced**, once for each replacement, in the order you make them. The input method can then update its copy of the text. When you leave it out, it has to read the whole text again.
- **`apply_editor_edit` applies one edit of the input method** as one change and one undo step. The app has checked that its offsets fit the text. Return what needs to be painted or laid out again, or `None` to refuse the edit and change nothing. When you adjust the text you were given, such as by dropping a line break, the app notices and tells the input method. An edit with `continues` set belongs to the one before it, and one undo takes back both. One with `alone` set never joins its neighbors, as typed letters do.
- **`editor_multiline` returns `true`** for an editor that takes several lines. The keyboard then shows a key for a new line. Without it, the text is one line.
- **The composing range is part of the text.** It only marks the word the keyboard is still working on. When the focus leaves, end the mark and keep the word. A composition that arrives through `Element::on_ime_preedit`, as on the desktop, is not in the text yet and goes when it is cancelled.
- **`editor_sensitive` returns `true`** for an editor that keeps a secret. The app then gives the input method the positions and never the text. It asks for every read, so the answer can change while the editor has the focus.

The widget also has to be `focusable`, and to report where its caret is in `Widget::ime_area`.

### Where the text is

An input method also places things beside the text: a list of candidates, a menu over the selection, handles at its ends. Three more methods of `EditorState` tell it where, and the library's fields answer them already. For a line whose characters are all 8 pixels wide, they are:

```rust
fn caret_rect(&self, at: TextOffset) -> Option<Rect> {
    let x = self.text.get(..at.byte)?.chars().count() as f32 * 8.0;
    Some(Rect::new(x, 0.0, x + 1.0, 20.0))
}

fn range_rects(&self, range: Range<usize>, out: &mut Vec<RangeRect>) {
    let before = self.text[..range.start].chars().count() as f32;
    let inside = self.text[range].chars().count() as f32;
    let (x0, x1) = (before * 8.0, (before + inside) * 8.0);
    let rect = Rect::new(x0, 0.0, x1, 20.0);
    let mut piece = RangeRect::new(rect, WritingDirection::LeftToRight);
    piece.contains_start = true;
    piece.contains_end = true;
    out.push(piece);
}

fn offset_at(&self, point: Point) -> Option<TextOffset> {
    let index = (point.x / 8.0).round() as usize;
    let mut starts = self.text.char_indices().map(|(byte, _)| byte);
    Some(TextOffset {
        byte: starts.nth(index).unwrap_or(self.text.len()),
        affinity: TextAffinity::Downstream,
    })
}
```

`RangeRect` is in the `editor` module too, `TextOffset` and `TextAffinity` are in `smudge::core::semantics` and `WritingDirection` is in `smudge::core::style`.

- **Everything is in the content box** of the widget, with its top left corner as the origin. Take your own scrolling, alignment and line wrapping into account. The app adds where the box lies on the window and how far the containers around it have scrolled.
- **`caret_rect` tells two places at one byte apart.** At a line wrap, `TextAffinity::Upstream` is the end of the upper line and `TextAffinity::Downstream` the start of the lower one. A change of the text direction has two places as well. If your caret can take the upper one, return it from `caret_affinity`.
- **`range_rects` gives one rectangle for each line**, and in a line one for each stretch of text in one direction. The two flags say which rectangles hold the ends of the range.
- **`offset_at` is the way back**, from a point to the nearest place in the text.

The app asks only about bytes that lie in the text and between two characters, and drops an answer that does not.

On Android the system has a menu that cuts, copies, pastes and selects everything. A widget with touch gestures of its own asks for it with `Widget::text_touch`: return `TextTouch::Drags` while a finger moves the caret or an end of the selection, and `TextTouch::Menu` once the menu should show. `Widget::close_text_menu` says that the menu was closed, by the person or by the system. Return something else from then on until the person asks again. The menu stands beside the selection that the three methods describe, and its items arrive as `ClipboardAction` in `on_clipboard` and as an edit that selects everything.

## Pointer and keyboard events

Any element can handle input:

| Handler | Called with |
|---|---|
| `on_press(f)` | A completed press: pointer down and up over the node, or Enter or Space when `activate_on_keys` is set. |
| `on_hover(f)` | `true` when the pointer enters, `false` when it leaves. |
| `on_pointer_down(f)`, `on_pointer_move(f)`, `on_pointer_up(f)` | The position relative to the node's top left corner, for the primary button. |
| `on_button_down(f)` | A `ButtonEvent` for any button: which button, the position relative to the node and the modifiers held. Return `Handled::Yes` to take the press, `Handled::No` to let it bubble. |
| `on_button_move(f)`, `on_button_up(f)` | A `ButtonEvent` for each move and for the release of a press the node took, wherever the pointer goes. |
| `on_context_menu(f)` | The point to open a context menu at, relative to the node: from a right press, or from the context menu key or Shift+F10 while the node or a descendant has the focus. |
| `on_long_press(f)` | The position relative to the node, once a finger rested there for half a second, or as long as `app.set_long_press_time` says. |
| `on_gesture(f)` | A `GestureEvent` for each step of a pinch or pan of two fingers. |
| `on_press_outside(f)` | A press anywhere outside the node, for closing popovers. |
| `on_wheel(f)` | The scroll delta. Return `Handled::Yes` to take it, `Handled::No` to let it bubble to an outer handler. |
| `on_key(f)` | A `KeyEvent`. Return `Handled::Yes` to stop it, `Handled::No` to let it bubble. |
| `on_key_capture(f)` | A `KeyEvent` on its way down to the focused node, before any `on_key` hears it, while the node or a descendant has the focus. The outermost one runs first. Return `Handled::Yes` to take it. Adds no Tab stop. |
| `on_key_with_direction(f)` | The same `KeyEvent` plus the resolved writing direction of the node handling it. |
| `on_unhandled_key(f)` | A pressed-key `KeyEvent` that no `on_key` took, while the node or a descendant has the focus. The nearest one runs first. Return `Handled::Yes` to take it, `Handled::No` to pass it to the next one out. Adds no Tab stop. |
| `on_focus(f)` | `true` when the node gains keyboard focus, `false` when it loses it. |
| `on_reveal(f)` | The node's new scroll offset, after the node scrolled to show the focused node inside it. Only a node that sets it scrolls for the focus. |

A node with any of these handlers takes the pointer over its whole rectangle. `responds_at(f)` narrows that to the points `f` answers `true` for, given the position relative to the node's top left corner, and lets presses and hover elsewhere reach the nearest ancestor that responds. That is how a paragraph's links take clicks while its plain words leave them to the row around it.

`focusable()` puts a node in the Tab order. A node that captures the pointer with a press keeps receiving moves and the release even when the pointer leaves it, and positions keep following the node if it scrolls.

```rust
use smudge::core::input::{Handled, Key};

let canvas = panel()
    .size(Size::new(320.0, 200.0))
    .focusable()
    .on_pointer_down(|at| println!("pressed at {}, {}", at.x, at.y))
    .on_key(|event| {
        if event.pressed && event.key == Key::Escape {
            println!("cancel");
            return Handled::Yes;
        }
        Handled::No
    });
```

Every key travels in two phases. In the capture phase it goes from the root down to the focused node, and each `on_key_capture` on the way hears it, the outermost first. In the bubbling phase it goes back up from the focused node through each `on_key`. A handler that returns `Handled::Yes` in either phase ends the key there, and an unhandled Tab moves the focus after both. With nothing focused, only the root captures, then the root bubbles. While a focus trap is active, capture starts at the trap, so the window behind a dialog never takes the dialog's keys.

A shortcut that must win over whatever holds the focus goes in the capture phase. A command palette at the window's root opens on Ctrl+K even while a text field has the focus:

```rust
use smudge::core::input::{Handled, Key};

let palette_open = RwSignal::new(false);
let opening = palette_open.clone();
let root = column()
    .on_key_capture(move |event| {
        let ctrl_k = event.modifiers.control && event.key == Key::Character("k".into());
        if event.pressed && ctrl_k {
            opening.set(true);
            return Handled::Yes;
        }
        Handled::No
    })
    .child(text_input(RwSignal::new(String::new())));
```

Pick the hook by who should win. `on_key_capture` on an ancestor beats everything below it, so keep it for keys no field should keep, because it also hears keys a field would otherwise type. While an input method is composing text in the focused field, no capture handler runs and the field gets every key, so the Escape that cancels a composition and the Enter that confirms a candidate reach the field and not a capture handler above it. `on_key_first` skips its callback during a composition in the same way. `on_key_first` on a text field runs before that field's own editing, after every capture, and is how an app takes Enter or the arrows from one field. `on_key` handles a key on its way up, after the focused node and everything between had their chance, which suits a widget's own keys and shortcuts that should yield to a focused field.

The primary button presses, focuses and drags as `on_press` and `on_drag` describe. The other buttons take no focus and start no selection: they reach `on_button_down` alone, from the deepest node under the pointer up through its ancestors until one takes the press. The node that takes it hears every move and the release, so a middle drag pans a view:

```rust
use smudge::core::input::{Handled, PointerButton};

let offset = RwSignal::new(Point::default());
let (grab, pan) = (RwSignal::new(Point::default()), offset.clone());
let start = grab.clone();
let view = panel()
    .size(Size::new(320.0, 200.0))
    .on_button_down(move |event| {
        if event.button != PointerButton::Middle {
            return Handled::No;
        }
        start.set(event.position);
        Handled::Yes
    })
    .on_button_move(move |event| {
        let from = grab.get();
        pan.update(|offset| {
            offset.x += event.position.x - from.x;
            offset.y += event.position.y - from.y;
        });
        grab.set(event.position);
    });
```

A right press that no button handler takes asks the nearest `on_context_menu` in the chain for its menu, at the pointer. The context menu key and Shift+F10 ask the focused node's chain, at the focused node's top left corner, when no key handler took the key.

### Touch, pens and gestures

A finger presses through the same handlers as the primary mouse button, so `on_press`, `on_pointer_down`, `on_drag` and `on_button_down` work on a touch screen as they are. These rules differ, because a finger has no hover and also scrolls:

- A tap runs no hover handler and shows no hover style.
- Over content that can scroll, a press waits until the finger is lifted. The node under it looks pressed after a tenth of a second.
- A finger that moves more than eight logical pixels is no tap any more, so lifting it runs no `on_press`, even when it comes back. A press that waits also ends when a list moves another row under the finger, when the node is disabled or when a dialog opens.
- A finger that moves more than eight logical pixels along an axis scrolls the innermost view that can move that way, and presses nothing. When it is lifted in motion, the content keeps moving and slows to a stop. A finger that lands on moving content stops it and presses nothing. The content also stops when the app writes the offset itself.
- A finger that drags along an axis nothing scrolls on drags the node under it, such as a slider in a list that scrolls down.
- A finger that rests for half a second is a long press. It [selects a word in a text field and in a selection scope](#selecting-by-touch), opens the menu of `on_context_menu`, or runs your own `on_long_press(f)`. It also picks up a drag source inside a view that scrolls. When that source has a context menu too, as a dock tab does, moving on drags it and lifting the finger where it is opens the menu. On a phone with Android [the finger feels](/guide/android#platform-services) that a long press selected, opened or ran something.
- When the system takes a finger away, for example for a gesture of its own, `on_pointer_cancel` runs and nothing is pressed. Neither `on_pointer_up` nor `on_button_up` runs then, so clear what a press or a held button started in `on_pointer_cancel` as well.
- Each press belongs to the pointer that made it. A press of the mouse ends the one a finger holds, and a pen leaves the press of the mouse alone.

`scroll` and `text_area` scroll under a finger. A view of your own that keeps its offset in a signal does too once it has `on_pan(room, scroll)`, where `room` answers how far it can still scroll and `scroll` moves it by a step and stops at the ends.

`on_gesture(f)` hears two fingers that pinch or pan. Each `GestureEvent` carries the phase, the point between the fingers, the factor their distance changed by and how far that point moved. The `images` example zooms its pictures this way:

```rust
use smudge::core::input::{GestureEvent, GesturePhase};

let zoom = RwSignal::new(1.0_f32);
let size = zoom.clone();
let photo = panel()
    .width(move || px(320.0 * size.get()))
    .height(px(200.0))
    .on_gesture(move |step: GestureEvent| {
        zoom.update(|zoom| *zoom = (*zoom * step.scale).clamp(1.0, 8.0));
        if step.phase == GesturePhase::Ended {
            println!("zoomed");
        }
    });
```

`ButtonEvent::pointer` says which pointer pressed. Its `kind` is a mouse, a finger, a pen or the eraser of a pen, and `pressure` and `tilt` are set when the device reports them. A pen hovers and presses like a mouse, and does not scroll. It moves a view by its scrollbar.

A drawing asks for the pressure with each move, and falls back to one width for a mouse:

```rust
use smudge::core::input::{ButtonEvent, Handled, PointerButton, PointerKind};

let width = |event: &ButtonEvent| match event.pointer.pressure {
    Some(pressure) => 1.0 + 11.0 * pressure,
    None => 3.0,
};
let paper = panel()
    .on_button_down(|event| {
        if event.button != PointerButton::Primary {
            return Handled::No;
        }
        let erases = event.pointer.kind == PointerKind::Eraser;
        println!("begins, erases: {erases}");
        Handled::Yes
    })
    .on_button_move(move |event| {
        println!("{:?} with {}", event.position, width(&event));
    })
    .on_pointer_cancel(|| println!("the pen went away"));
```

- The tip is `PointerButton::Primary`. The buttons on the side of the pen are `PointerButton::Secondary`, which opens a context menu, and `PointerButton::Middle`.
- The two ends of a pen are two pointers, each with an ID of its own. A pen that comes back after it was out of reach has a new ID.
- `pressure` goes from 0 to 1. `tilt` is in degrees, first to the right and then towards the person.
- `on_pointer_cancel` ends a stroke when the pen or its tablet is gone before the tip went up.

The `sketch` example is a small sketch pad that does this, with an eraser and undo:

```sh
cargo run --example sketch -p smudge
```

What reaches the app depends on the system:

| System | Fingers | Pinch on a touchpad | Pan on a touchpad | Pen |
|---|---|---|---|---|
| Linux on Wayland | Touch | `InputEvent::Pinch` | Wheel with two fingers, `InputEvent::Pan` with more | As a pen, with pressure and tilt |
| Linux on X11 | Touch | Not reported | Wheel | As a pen, with pressure and tilt |
| Windows | Touch, with pressure if the device has it | Not reported | Wheel | As a pen, with pressure and tilt. Its eraser presses like the tip |
| macOS | No touch screens | `InputEvent::Pinch` | Wheel | As the mouse |
| Web | Touch, with pressure if the browser has it | Not reported | Wheel | As a pen, with the pressure and tilt that the browser has |
| Android | Touch, with pressure | As two fingers on a touch screen | As two fingers on a touch screen | As a pen, with pressure and tilt |

`InputEvent::Pan` is for systems that report a pan apart from the wheel, as an app on Wayland hears of a swipe with three fingers. Many compositors keep such a swipe for themselves. On macOS and the BSDs `PointerKind::Pen` reaches an app only from events that it or its [host program](./embedding#input-and-focus) builds.

Every pointer variant of `InputEvent` has a `pointer` field. Code that builds events of the mouse calls `InputEvent::pointer_moved`, `pointer_down`, `pointer_up` and `pointer_left`. Code that matches them ends the pattern with `..`:

```rust
use smudge::core::input::{InputEvent, Pointer, PointerButton, PointerId};

let at = Point { x: 40.0, y: 60.0 };
let mouse = InputEvent::pointer_down(at, PointerButton::Primary);
let finger = InputEvent::PointerDown {
    position: at,
    button: PointerButton::Primary,
    pointer: Pointer::touch(PointerId(1)),
};

fn describe(event: &InputEvent) -> Option<Point> {
    match event {
        InputEvent::PointerDown { position, .. } => Some(*position),
        InputEvent::PointerLeft { .. } => None,
        _ => None,
    }
}
```

### Selecting by touch

A finger edits `text_input` and `text_area` with handles, on every system with a touch screen. The app has nothing to turn on:

| Gesture | Result |
|---|---|
| Tap | The caret goes there and any selection ends. If the field has text, a handle hangs under the caret for four seconds. |
| Double tap or long press on text | The word under the finger is selected, with a handle at each end. In a password field, in a `number_field` and in a field whose `purpose` is `ImePurpose::Number`, `ImePurpose::Email`, `ImePurpose::Phone` or `ImePurpose::Url` all of it is selected. |
| Long press beside the text | The caret goes there, with its handle. |
| Drag after a double tap or a long press | The selection grows and shrinks by whole words and always keeps the first one. If the press placed the caret, the drag moves it. |
| Drag a handle of the selection | That end grows by whole words once the finger is past the middle of one, and shrinks by characters. From inside a word it also grows by characters, up to the end of the word. At least one character stays selected. |
| Drag the handle of the caret | The caret moves by characters. |

A double tap is two taps within 300 milliseconds and 100 logical pixels. Before either gesture, a finger that moves scrolls the field or the page. After it, the drag belongs to the text. When the finger rests and then rolls a little as it lifts, the selection stays where it rested. A drag that moves to an edge of the field and is held there scrolls it and goes on selecting. When the field lies in a `scroll`, a drag near the edge of that view or past it scrolls the view in the same way.

The handles have the accent color of the theme. Only a finger shows them and takes hold of them. The mouse and a pen reach the text under them. A press of either, a key, an edit, a text that the app replaces and the loss of the focus hide them. When only the window loses the focus, the handles of a selection come back with it.

The handles are floating panels of the field, so these limits apply:

- An edge of the window cuts off the part of a handle that hangs past it.
- `on_drag`, `on_pan`, `on_long_press` and `on_button_down` of your own on a field replace the ones that select by touch. Put yours on a node around the field.

#### In a selection scope

A [`selection_scope`](#selecting-text) has the same handles for its labels and paragraphs, and its app has nothing to turn on either. Text outside a scope is not selectable.

| Gesture | Result |
|---|---|
| Long press on text | The word under the finger is selected. On a link or a button too, and that is not pressed then. |
| Double tap on text | The word is selected as well. On a link or a button each of the taps presses it instead. |
| Drag after that | The selection grows and shrinks by whole words, across the blocks of the scope, and always keeps the first word. |
| Drag a handle | That end moves as in a field, also into other blocks. At least one character stays selected. |
| Tap | The selection ends. A tap on a link or a button also presses it. |
| Drag without a long press | The view around the text scrolls. Nothing is selected. |

Held near the edge of a scroll view, a drag scrolls it and goes on selecting. Rows that a virtual list drops meanwhile stay selected, and a handle shows only while its row is mounted. When a block with an end of the selection leaves the keys of the scope, the drag ends. A long press on text inside a drag source picks the source up and selects nothing.

A selection made with the mouse has no handles. A finger leaves it alone until it taps or presses long.

On Android the [system's menu](/guide/android#text-input-and-the-keyboard) copies the selection and selects everything. On other systems nothing opens after a finger has selected text, and only the keyboard's shortcut copies it.

### Locking the pointer

A view that flies a camera, or drags a value past the window's edge, locks the pointer with `lock_pointer(signal)`. While the signal reads `true`, the pointer hides and stays where it was, and its raw motion reaches the node's `on_pointer_motion` as a delta in the device's own units, about a pixel each on most platforms, not clamped to the window. Escape and the window losing the focus end the lock and write `false` to the signal, so the app sees it end, and that Escape reaches no key handler. Where the window system cannot hold the pointer still, it keeps it inside the window, hidden, and the motion still arrives. The signal says what the app wants. On Wayland motion arrives only while the compositor holds the pointer, which it can end and resume at any time, and the pointer shows meanwhile. A browser grants the lock only during a user gesture, so turn the signal on from a press handler, as the `pointer` example does with a held right button.

### Keyboard focus

Three builders cover the focus an application drives itself:

- `autofocus()` gives the node the keyboard focus on the first frame it is laid out visible, so a form's first field is ready to type into, and a field inside a hidden panel takes the focus when the panel shows.
- `trap_focus()` keeps Tab and Shift+Tab inside the node's subtree, which is how a modal dialog holds the keyboard while it is up. While a trap is active, a key pressed with the focus outside it, or with no focus, starts at the trap, so the dialog hears it first. The trap mounted last wins, and removing it restores the trap mounted before it. The focus goes back to the node that opened the overlay the trap sits in, when there is one that can take it, and otherwise to the node that held it when the trap mounted.
- A key that no node handles bubbles to the application's top element, so an `on_key` there is the application-wide shortcut handler. It hears a key only when no node took it and the focus is not inside a dialog, as [Keys in overlays](#keys-in-overlays) explains. Inside an open menu or list, the arrow keys, Home, End and letters move the focus before they reach it.

```rust
use smudge::core::input::{Handled, Key};

let dialog = panel()
    .autofocus()
    .trap_focus()
    .on_key(|event| {
        if event.key == Key::Escape {
            return Handled::Yes;
        }
        Handled::No
    });
```

`clear_focus()`, from `smudge::core::element`, gives the focus up from any handler or effect, so no field holds it and the next key starts at the application's top element. The clear lands on the next frame, and the field that loses the focus blurs as it does on a click outside it: its caret hides and an open composition is cancelled. While a focus trap is active, the focus moves to the trap's own node instead, because the trap keeps the keyboard inside it. Code that holds the `App`, such as a test, calls `App::clear_focus` to clear it at once. Here Escape leaves a field:

```rust
use smudge::core::element::clear_focus;
use smudge::core::input::{Handled, Key};

let draft = RwSignal::new(String::new());
let field = text_input(draft).on_key_first(|event| {
    if event.pressed && event.key == Key::Escape {
        clear_focus();
        return Handled::Yes;
    }
    Handled::No
});
```

Whenever Tab, `autofocus()`, a focus restored after a remount, a focus trap handing the focus back, or `App::request_focus` moves the focus to a node outside the visible part of a scroll view, the view scrolls just far enough to show it. If the node is taller or wider than the view, the view aligns its top or horizontal reading start instead.

### Keys in overlays

A pressed key starts at the focused node and walks up through its ancestors. Each `on_key` runs in turn until one takes the key. With no focus the walk starts at the top element, at the parent of a node that lost the focus by becoming disabled or hidden, or at the active focus trap when there is one.

An overlay changes where that walk goes:

- While the focus is inside a dialog, a popup or a tooltip, the walk runs through the overlay's content before it reaches anything else, so an `on_key` there hears what the focus inside the overlay types. A dialog built with `modal` traps the focus, so for as long as it is open the walk starts inside it.
- A dialog's root ends the walk. Nothing behind a dialog hears a key the dialog left alone, so while the focus is in a dialog an `on_key` on the top element is silent, and a dialog's own keys need handlers inside the dialog.
- A popup's or a tooltip's root does not end the walk. The key goes on to the host and to whatever is around it, so outside a dialog an `on_key` on the top element still hears a key a popup or a tooltip left alone.
- An Escape that nothing inside a dialog, a popup or a tooltip took closes it at its root by writing `false` to its `open` signal, with a tooltip or a popup open above it closing first, and nothing outside the overlay hears that Escape. With the focus outside the overlay, the Escape bubbles up from the focus first, and closes the overlay afterwards only when no handler took it.

So an application-wide `on_key` on the top element is the place for the shortcuts of the window behind a dialog, not for the keys of the dialog itself. An app that needs Enter in its dialog puts the handler on the dialog's content, which is the element `modal` builds its trap and autofocus around:

```rust
use smudge::core::input::{Handled, Key};

let dialog = modal(open, move || {
    panel()
        .on_key(|event| {
            if event.pressed && event.key == Key::Enter {
                return Handled::Yes;
            }
            Handled::No
        })
        .child(label("Delete this map?"))
});
```

`on_unhandled_key` is a second kind of key handler, for a shortcut layer under the widgets rather than above them. It runs for a pressed key that no `on_key` took while its node or a descendant has the focus, and the nearest one runs first. It never crosses from an overlay into its host, where a key that no `on_key` took still bubbles out of a popup or a tooltip, and unlike `on_key` it adds no Tab stop. A form puts its `on_unhandled_key` on the panel around its fields, so a field that takes a key keeps the form from acting on it.

## Drag and drop

See [Drag and drop](/guide/drag-and-drop) for desktop file drops, typed drags between elements, reorderable lists, and parented file pickers.
