# Writing themes

Use an app sheet to style a family of controls. Use a default sheet when
you ship a widget and its callers should be able to change its look.
To change several apps at once, install a [desktop theme](./desktop-themes).

## Mark the controls you want

Give a button a class for its job in the app. Add a second class for the
part of its appearance that depends on a signal:

```rust
use smudge::core::{App, stylesheet::Stylesheet};
use smudge::prelude::*;

fn inbox(unread: RwSignal<bool>) -> Element<Panel> {
    button("Inbox").class("inbox").class_if("unread", move || unread.get())
}

fn configure(app: &mut App) {
    let sheet = Stylesheet::parse(
        "mail.css",
        "button.inbox { background: var(--surface); }
         button.inbox.unread { background: #23558e; color: white; }
         button.inbox.unread:hover { background: #2a67ad; }
         button.inbox.unread:active { background: #173b66; }",
    );
    app.add_stylesheet(sheet);
}
```

Mount `inbox` in the view and pass `configure` as the setup callback to
`run_with`. When the signal changes, the same button picks up or loses
the unread style. The caption inherits the button's color. The hover
and press rules keep the white caption readable when the button changes
state. Use an accessible name or visible text to convey the unread count
too.

`Stylesheet::parse` takes a name for diagnostics and the CSS text. A bad
declaration leaves the valid ones usable. Check `sheet.diagnostics()`
when you want to show errors yourself. Pass `include_str!("mail.css")`
instead of the string to keep the sheet in a file beside your source.

Call `add_stylesheet` again to add another set of rules. To **replace**
a sheet, use `app.bind_stylesheet(move || choice.get())` with a signal
holding a `Stylesheet`. It keeps its place in the order as the choice
changes. Parse each choice once and clone the cheap handle when switching.

## Follow the cascade

Consider the ordinary button above, with the pointer away. A declaration
competes only with other declarations of the same property on the same
node. Add each row to the previous ones:

| Source | Background declaration or builder | Result |
| --- | --- | --- |
| Widget default | `button { background: var(--surface); }` | The surface color |
| Desktop | `button { background: ivory; }` | Ivory |
| App | `button.inbox { background: skyblue; }` | Sky blue |
| Inline | `.background(Color::rgb(255, 215, 0))` | Gold |

Move the pointer over the button now. The default `button:hover` sets
`background-color: var(--surface-hover)`, so the gold disappears. If the
desktop adds `button:hover { background: teal; }` the button turns teal.
An app hover rule can beat that desktop hover, and an inline
`.hover(|p| p.background(ColorToken::ACCENT))` can beat both.

Now insist on one color:

| Source | Rule | Result, even on hover |
| --- | --- | --- |
| App important | `button.inbox { background: navy !important; }` | Navy |
| Desktop important | `button { background: white !important; }` | White |

Normal rules stack **by state first**, then by origin. Important rules come
after all normal states, app first and desktop last. Use them sparingly and
check the foreground and focus indicator on every affected background.
See the [complete ordering](/reference/stylesheets#cascade) or inspect the
actual winners in [Styles](./devtools#styles).

## Scope a palette

The root supplies tokens to the whole tree. A closer declaration replaces
a token for that branch, including overlays opened from it.

```css
:root {
    --accent: #23558e;
    --badge: var(--accent);
}
.sidebar {
    --accent: #913527;
    --accent-text: contrast-color(var(--accent));
    --accent-hover: #792918;
    --accent-pressed: #622115;
}
.sidebar .counter { background: var(--badge); color: white; }
```

The counter stays blue. A custom property takes its value where it is
declared, so `--badge` has already read the root accent. Repeat
`--badge: var(--accent)` in `.sidebar` for a red counter instead. The same
principle applies to the built-in derived accent colors and `--selection`.
Set `color: var(--text)` where you change `--text` locally if you want
inherited text to change too. [Styling and themes](./styling) also shows
the typed Rust token builders.

## Match state and parts

A condition tests a value the control already exposes. For example,
`:checked` follows the checked value, while `:hover` follows interaction.
A class such as `.billing` is a name your app chooses.

```css
.billing checkbox:checked > checkbox-box {
    border-color: var(--success);
}
.billing text-input::placeholder { color: var(--text-muted); }
.billing text-input:focus-visible::selection {
    background: var(--surface-selected);
}
```

Other conditions ask where an element stands, what it holds, or what it is
not. This draws a line between the rows of a list, rounds its ends and marks
the row that has the focus:

```css
.contact:not(:last-child) { border-bottom-width: 1px; border-color: var(--border); }
.contact:first-child { border-radius: 8px 8px 0 0; }
.contact:last-child { border-radius: 0 0 8px 8px; }
.contact:focus-within { background: var(--surface-selected); }
```

The ends follow the list as rows come, go and move, also when `for_each`
builds the rows.

In the first example, the box is a child element. The placeholder and selection are parts the
input paints itself. Each part starts with the input's computed text,
then gets its own rules. Look up [names, conditions and painted
parts](/reference/style-names) before choosing a selector.

## Change the lines a control draws

A spinner, a check mark, an arrow and the line of a live chart are strokes.
`stroke-width`, `stroke-linecap` and `stroke-linejoin` change how wide they
are, how they end and how they turn a corner:

```css
spinner { stroke-linecap: butt; }
mark, task-check { stroke-width: 2px; stroke-linejoin: miter; }
live-line { stroke-width: 1px; }
```

What a theme leaves out stays as the shape has it. These properties do not
inherit, so select the element that draws the line.

A widget of your own follows them when it passes its stroke through
`cx.style.paint.styled_stroke` before it paints:

```rust
use std::sync::Arc;
use smudge::core::paint::PaintOp;
use smudge::core::path::{Path, PathPaint, Stroke};
use smudge::core::widget::{PaintCx, Widget};
use smudge::prelude::*;

struct Underscore;

impl Widget for Underscore {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let area = cx.content;
        let y = (area.y0 + area.y1) / 2.0;
        let line = Path::line(Point { x: area.x0, y }, Point { x: area.x1, y });
        let own = Stroke::new(1.0, cx.text().color);
        let stroke = cx.style.paint.styled_stroke(own);
        out.push(PaintOp::Path(Arc::new(PathPaint::stroked(line, stroke))));
    }
}

let underscore = Element::new(Underscore)
    .style_name("mail-underscore")
    .width(px(40.0))
    .height(px(8.0));
```

## Change how a control moves

`animation-duration` sets how long a turn of a spinner, a pass of the stripe
of a progress bar and a whole blink of the caret take. This theme has a calm
spinner and a caret that does not blink:

```css
spinner { animation-duration: 2s; }
progress { animation-duration: 3s; }
text-caret { animation-duration: 0s; }
```

`0s` rests the motion and leaves no timer behind. Reduced motion goes before
these rules, as the [reference](/reference/stylesheets#repeated-motion) tells.

The thumb of a switch goes to its other end at once. A `transition` makes it
slide there, along with its colors:

```css
switch-thumb { transition: spring(snappy); }
```

A press reaches the thumb where it will be. With reduced motion it does not
slide.

Menus, dropdown lists, tooltips and toasts appear and go at once. `fade` fades
them in and out:

```css
menu, listbox, tooltip, toast { fade: spring(snappy); }
```

One that fades out no longer takes input. With reduced motion there is no fade.

[`fade-transform`](/reference/stylesheets#fade) moves them as they fade. This lets
each one slide out of what it belongs to, also where it opens upwards:

```css
menu, listbox, tooltip { fade-transform: translate(0, -6px) scale(0.97); }
```

## Bring your own marks and signs

`mark-path` puts a shape of your own in the place of a check mark, an arrow
or a triangle, and `content` replaces a sign that is text. This theme has a
square check mark, an open triangle for sections and its own close signs:

```css
checkbox mark, menu-item mark, task-check {
    mark-path: path("M2 6.5L5 9.5 10.5 3");
    stroke-width: 2px;
    stroke-linecap: butt;
    stroke-linejoin: miter;
}
disclosure { mark-path: path("M4 2l4 4-4 4") stroke; }
collapsible-header:expanded > disclosure { mark-path: path("M2 4l4 4 4-4") stroke; }
window-button.close mark { mark-path: path("M3 3l6 6m0-6L3 9"); }
dock-close > label { content: "\2715"; }
```

A path is SVG path data in a box of 12 by 12, which stretches over the
element. To convert an icon with a box of 24, halve its numbers. The shape
is stroked or filled as the one it replaces, unless `stroke` or `fill`
follows the path. Name the elements you mean, because a rule for `mark` alone
also changes the arrows of the dropdowns and the buttons of the window.

The classes `.ascending` and `.descending` tell the marks of a sorted table
apart, and `title-bar.maximized .maximize mark` is the button that restores
the window. What a screen reader says stays the same. See
[marks and signs](/reference/stylesheets#marks-and-signs) for the elements
and the limits.

A widget of your own takes a `mark-path` when it passes its shape through
`cx.style.paint.styled_mark`.

## Change the sizes of a control

The parts of a control have ordinary sizes, and the pointer, a finger and the
keyboard follow the ones you set. This gives a slider a thicker track and a
thumb that is easier to hold:

```css
slider, range-slider { height: 32px; }
slider-track { height: 8px; border-radius: 4px; }
slider-thumb { width: 24px; height: 24px; border-radius: 12px; }
```

A [desktop theme](./desktop-themes#what-you-can-change) cannot set `width`
and `height`. It enlarges a part with `min-width` and `min-height`.

- **Sliders.** The track and the thumb sit in the middle of the slider, which
  takes presses over its whole box, also with a small thumb or none. The track
  keeps at least half the slider's width, so a huge thumb still moves.
- **Split dividers.** `width` sets the thickness of `split-divider.row`,
  `height` that of `split-divider.column`, and `flex-basis` both. A divider
  thinner than six pixels keeps a grab area of six pixels around it, or 24
  for a finger, which takes the presses at the edges of the panes. It has the
  class `hover` while the pointer is on that area or drags it, also where
  `:hover` does not match. A divider with no thickness can be dragged too.
  This one is a line that shows up when the pointer comes near:

```css
split-divider { flex-basis: 1px; border-width: 0; }
split-divider.hover { background: var(--accent); }
```

- **Scrollbars.** The token `--scrollbar-width` sets how much of the content
  a scrollbar covers, on the root or on one view. A scrollbar never covers
  more than half of its view. The thumb fills the scrollbar inside its
  `padding`. The `min-height` of the vertical and the `min-width` of the
  horizontal thumb keep it long enough to hold. With `--scrollbar-width: 0px`
  and no `padding`, the wheel, a finger and the keyboard still scroll:

```css
:root { --scrollbar-width: 14px; }
scrollbar.vertical { padding: 0 3px; }
scrollbar.vertical > scrollbar-thumb { min-height: 40px; }
```

- **Tables.** `height` sets the height of `table-header`, which grows with
  the text that a person wants. The header, the rows and the cells take
  borders, and the resize handles stay at the edges of the columns. A line
  between columns belongs to `table-header-cell` and `table-cell`. A border
  at the side of the header or of a row alone would move its cells away from
  the others. The rows get their height
  [from the app](./data-views#tables), and a line below a row is part of it:

```css
table-header { height: 40px; border-bottom-width: 2px; }
table-row { border-width: 0 0 1px; }
table-header-cell, table-cell { border-width: 0 1px 0 0; }
```

- **Docks.** `height` sets the height of `dock-strip`, which grows with the
  text that a person wants. A strip with no height hides the tabs and the
  grip of a floating panel, so leave room for them. The `padding` of
  `dock-floating` is where a drag resizes the panel, and at least five pixels
  at each edge do so, also without padding:

```css
dock-strip { height: 28px; }
dock-floating { padding: 2px; border-width: 2px; }
```

- **The caret of a field.** `width` sets the width of `text-caret` in pixels
  or `em`. The field scrolls and aligns its text so that all of the caret
  shows, which never takes more than half the field. A percentage, `auto` and
  `initial` leave the caret at one pixel. `width: 0` hides it, so do that only
  where something else shows where the text goes:

```css
text-caret { width: 2px; }
```

## Follow the color scheme

```css
.mailbox { background: #fff8ed; color: #271e16; }
@media (prefers-color-scheme: dark) {
    .mailbox { background: #18202a; color: #e8f0fc; }
}
```

The app follows the platform by default, falling back to light. Use
`app.set_color_scheme(Some(ColorScheme::Dark))` to choose dark,
`app.bind_color_scheme` for a reactive choice, or
`app.set_color_scheme(None)` to follow the platform again. The override
also controls the media query. It does not replace an explicit palette
that sets the same tokens in both schemes. For the system accent and
higher contrast, see [Accent and contrast](./styling#accent-and-contrast).

## Ship defaults with a widget

Give the widget a distinct, prefixed name and attach the **same parsed
sheet** to every instance. Here the badge also styles the label it contains:

```rust
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

fn badge() -> Element<Panel> {
    thread_local! {
        static SHEET: Stylesheet = Stylesheet::parse_default(
            "mail/badge.css",
            "mail-badge { padding: 4px; background: #23558e; color: white; }
             mail-badge label { font-weight: bold; }",
        );
    }
    panel()
        .style_name("mail-badge")
        .default_stylesheet(SHEET.with(Clone::clone))
        .child(label("New"))
}
```

For a larger library, put the CSS in one embedded file, use one
thread-local handle and expose a `default_stylesheet()` function that
returns a clone. Mounting any instance registers that handle once for
the lifetime of the app. Unmounting the last badge leaves its rules
available. A builder value set in the constructor would count as inline
style, so keep the appearance in the sheet.

A default sheet owns names it selects in a single compound such as
`mail-badge` or `mail-badge.alert`. It must name the target element.
To target another library's element, require an ancestor you own, as in
`mail-badge label`. A bare `label` rule would claim the name for your
library too. Conflicting owners produce a diagnostic. Only the built-in
core sheet can target `:root` or use a selector without a target name.
Default sheets cannot use `!important`. The parser checks syntax, and
registration checks these restrictions.

With `devtools`, call `sheet.style_names()` to list type names in the
parsed selectors, including ancestor tests and inactive media queries.
Use the [language reference](/reference/stylesheets) for the full syntax.

## Try the example

Run `cargo run -p smudge --example themes` from the workspace. The Theme
picker switches among Slate, Paper and High contrast as app sheets.
Type into a field, change the theme, then check the same field again.
To try a file as a desktop sheet without an app palette overriding it,
[run the gallery instead](./desktop-themes#try-one-file).
