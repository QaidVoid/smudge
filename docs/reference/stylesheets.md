# Stylesheet language

Smudge accepts a strict subset of CSS. The most important difference is
the **state-major cascade**. In normal rules, a hover color from a widget
default can beat a base color set inline by the app.

## Cascade

Resolve each property separately on the element or painted part.

1. Apply normal declarations in active layer order: base, `:hover`,
   `:drop-target`, `:invalid`, `:focus-visible`, `:active`, `:disabled`.
   Within each layer use default, desktop, app, then explicit inline
   values, including bindings and variant patches.
2. Apply app `!important` declarations across those layers.
3. Apply desktop `!important` declarations across those layers. Defaults
   cannot use `!important`.

The layer is the **last in that fixed order** of the interaction tests on
the rightmost compound. All tests must match. Thus `button:active:hover`
needs both states and uses the active layer. In `button:hover label` the
hover is an ancestor test and the label rule is in the base layer.
Condition tests such as `:checked` never lift a declaration into a higher
layer.

Within a sheet origin and layer, greater specificity wins. Compare the
count of classes and pseudo-classes first, then the count of type names
and pseudo-elements. Repeated tests count. The universal selector and
combinators add nothing. Later declarations win ties. App sheets use
registration order, desktop files use [load order](/guide/desktop-themes).
At equal specificity in the default origin, the target's owner's rule
runs before another sheet's scoped override. Default sheets use source
names for stable ordering, then source contents for ties. See
[default sheet ownership](/guide/themes#ship-defaults-with-a-widget).

Inline values count only for properties the builder sets, even if the
value equals the initial one. A later inline patch for the same state
replaces the earlier patch. Other fields still come from the cascade.

## Selectors

| Syntax | Matches |
| --- | --- |
| `button`, `*` | Element with this style name or slot name, or any element including unnamed ones |
| `.primary`, `button.primary.compact` | A class, or a named element with both classes |
| `:root` | App root, or the [frame that the app draws](/guide/windows#a-frame-that-the-app-draws) around it |
| `:hover` | Pointer hover, including over a descendant in the hover chain |
| `:drop-target` | Active drop target for the current drag |
| `:invalid` | Value flagged invalid |
| `:focus-visible` | Keyboard-visible focus |
| `:active` | Pressed state |
| `:disabled` | Disabled state |
| `:checked`, `:indeterminate` | Checked or mixed value respectively |
| `:selected`, `:expanded` | Selected or expanded value respectively |
| `:focus-within` | The focus is on the element or on something inside it, however it got there. A popup counts as inside its opener |
| `:first-child`, `:last-child` | First or last child of its parent. Hidden children count |
| `:not(.a, panel, :hover)` | None of the tests in the list |
| `.pane button`, `.pane > button` | Descendant or direct child. Overlay ancestry passes through the host |
| `a, b` | Either selector |
| `::selection`, `::placeholder`, `::link`, `::code` | One painted part at the end of the rightmost compound |

Each test in `:not()` is about the element itself, so it holds no
combinator, `&`, part or other `:not()`. `:not(.a.b)` leaves out only
elements with both classes. A state such as `:hover` stands alone in the
list. A rule for an element without a state stays in the base layer, so
`button:not(:hover)` does not win over `button:disabled`. `:not()` counts as
much as the most specific test in it.

`show` and `for_each` put their content in a slot of its own. For
`:first-child` and `:last-child`, such content stands directly in the parent
of the slot, and an empty slot is nothing. A slot with a name or a class is an
element with children of its own.

See [Style names](./style-names) for the elements and the properties
each part reads. The part starts with the element's computed text and an
otherwise empty style. It does not change the element's layout box.

A type selector matches a name set by `style_name` or a slot assigned by
`style_slot` to the same box. Classes and names are case sensitive. Names
can include non-ASCII characters and CSS escapes. A valid name or class
need not exist in the current tree. Pseudo-class and pseudo-element
keywords are ASCII case insensitive.

## Rules and nesting

Use `selector { property: value; }`. Separate declarations with semicolons.
The last semicolon before a closing brace is optional. Use `/* ... */` for
comments. Append `!important` to one declaration to change its priority.
Nested rules may follow or precede declarations:

```css
.toolbar, .side .tools {
    gap: 6px;
    button { padding: 4px 8px; }
    > .group { margin: 0; }
    &:hover { background: var(--surface-hover); }
    .dense & { gap: 2px; }
}
```

A bare nested selector means a descendant. Leading `>` requires a direct
child. An explicit `&` refers to the parent selector list and can appear
more than once. Each reference, including an implicit one, contributes
the largest specificity of any parent selector in that list.

## Values

- **Global keywords:** `initial` uses the initial style value, `inherit`
  takes the parent's computed value and `unset` inherits for inheriting
  properties and resets the others. An invalid value after variable
  substitution also behaves as `unset`. It does not uncover a weaker rule.
- **Lengths:** `px` is a logical pixel, `0` needs no unit, and `em` uses
  the element's computed font size. In `font-size` itself, `em` uses the
  inherited size. Percentages are allowed only where listed below.
- **Numbers:** finite decimal values, including signed, fractional and
  exponent forms. Respect the sign and range of the property.
- **Arithmetic:** `calc()` accepts numbers and `px`, parentheses, nested
  calculations and `+`, `-`, `*`, `/`. Put spaces around `+` and `-`.
  Add or subtract like units. Multiply by a number. Divide by a nonzero
  number or divide two lengths to get a number. No percentages or `em`
  inside `calc()`. The result must have the expected type.
- **Strings:** single or double quotes with CSS escapes for family names
  and import paths. Property and keyword matching is ASCII case insensitive.
- **Custom properties:** declare `--name: value`, read `var(--name)` or
  `var(--name, fallback)`. The name is case sensitive. These declarations
  are inheriting appearance values, including in desktop sheets. They
  keep component values until substitution at the declaring node. An
  ordinary missing or cyclic variable uses the fallback if supplied.
  A present variable of the wrong type does not trigger a fallback.
  Built-in color tokens require colors. Spacing and radius tokens require
  nonnegative pixel lengths or zero. An invalid built-in token reports a
  diagnostic and keeps its parent's value or the root palette default.
  See [scopes](/guide/themes#scope-a-palette).

```css
.panel {
    --inset: 8px;
    padding: calc(2 * var(--inset));
    margin: 0 auto;
    min-width: 12em;
    font-family: "Studio Sans", sans-serif;
}
```

### Colors

- CSS named colors, `transparent`, `#rgb`, `#rgba`, `#rrggbb` and
  `#rrggbbaa`. Alpha comes last.
- `rgb()` and `rgba()` take three 0 to 255 channels or percentages.
  Use spaces and an optional slash alpha, or commas and an optional
  fourth alpha. The comma form requires all channels to use the same unit.
  Alpha is a 0 to 1 number or percentage.
- `hsl()` and `hsla()` take hue, saturation and lightness, with the same
  separator and alpha options. Use percentages for saturation and
  lightness. The space form also accepts numbers on a 0 to 100 scale.
  Hue uses degrees by default or `deg`, `rad`, `grad` or `turn`.
- `oklab(L a b / alpha)` and `oklch(L C h / alpha)` use spaces. The slash
  and alpha are optional. Lightness is 0 to 1 or a percentage. For the
  other axes and chroma, 100% means 0.4. Hue uses the angle units above.
- `currentColor` follows the computed text color. In `color` it uses the
  inherited color. `AccentColor` uses the reported system accent or the
  scheme fallback. `AccentColorText` picks black or white against that
  system color. To follow an app accent use `var(--accent-text)`.
- `contrast-color(color)` picks whichever of white and black contrasts
  more with the color. `color-mix(in space, first, second)` mixes two
  colors in `srgb`, `srgb-linear` or `oklab` with premultiplied alpha.
  Each stop can end with a percentage from 0% to 100%. Omit both for
  equal weights or one for the complement. Two explicit weights are
  normalized. If their sum is below 100% it also scales the alpha. They
  cannot both be zero.

```css
.notice {
    color: oklch(35% 0.08 230);
    background: color-mix(in srgb, #76beff 18%, white);
    border: 1px solid currentColor;
    box-shadow: 0 2px 6px rgb(0 0 0 / 20%);
}
```

## Properties

In the tables, **length** means a nonnegative length unless explicitly
marked signed. **Size** means a length, percentage or `auto`. For four
edges write top, right, bottom, left. Two values set vertical then
horizontal. Three set top, both sides, bottom. One applies everywhere.
For radii start at the top left and move clockwise. Omitted corners repeat
as for edges. Shorthands set their longhands together.

### Gradients

`background`, `border-color`, `border` and `color` take a gradient in the
place of a color. It stretches with the box, for `color` with the content box
of a label or a rich text.

- `linear-gradient(120deg, red, blue)`. In the place of the angle, in `deg`,
  `grad`, `rad` or `turn`, a side or a corner such as `to right` or
  `to bottom left`. Without either it runs down.
- `radial-gradient(circle at top, red, blue)`. The word `circle`, a radius or
  both have to stand there. Without a radius it reaches the farthest corner.
- `conic-gradient(from 45deg at center, red, blue)`. Both parts before the
  colors can be left out.
- `repeating-linear-gradient()` and `repeating-radial-gradient()` start again
  after the last color.

Colors may have one or two places after them, in percent or as a length, and
around a conic gradient in percent or as an angle. `at` takes one or two of
`left`, `right`, `top`, `bottom`, `center`, percentages and lengths.

```css
.hero { background: linear-gradient(160deg, var(--accent), #7846dc 70%, #e65a8c); }
.ring { border: 3px solid conic-gradient(from 90deg, #40b0ff, #8040ff, #40b0ff); }
.title { color: linear-gradient(to right, var(--accent), #e65a8c); }
.stripes { background: repeating-linear-gradient(45deg, #222 0 6px, #333 6px 12px); }
```

### Appearance

Default, desktop and app sheets can set these properties.

| Property | Values | Inherits |
| --- | --- | --- |
| `background-color`, `background` | One color or [gradient](#gradients) | No |
| `border-color` | One color or [gradient](#gradients) for the whole border, or two to four colors for its sides | No |
| `border-top-color`, `border-right-color`, `border-bottom-color`, `border-left-color` | Color of one side. A later `border-color` takes it back | No |
| `border-inline-start-color`, `border-inline-end-color` | Color for the side where a line of text starts or ends | No |
| `border-top`, `border-right`, `border-bottom`, `border-left` | Width, `solid` and a color for one side, or `none` | No |
| `border-width` | One to four lengths | No |
| `border-top-width`, `border-right-width`, `border-bottom-width`, `border-left-width` | Length | No |
| `border-inline-start-width`, `border-inline-end-width` | Length for the side where a line of text starts or ends, which follows the writing direction. A later rule for the same side wins, whichever way it names the side | No |
| `border-style` | `solid` clears the dash pattern. `none` sets widths to zero | No |
| `border-dash` | `none` or lengths separated by spaces or commas, at least one positive. A dashed border has one color | No |
| `stroke-linecap` | `butt`, `round`, `square` | No |
| `stroke-linejoin` | `miter`, `round`, `bevel` | No |
| `stroke-width` | Length. Zero draws no line | No |
| `mark-path` | `path("...")` with SVG path data, then optionally `fill` or `stroke`. [Only for marks](#marks-and-signs) | No |
| `content` | One quoted string of at most 64 characters. An empty one shows nothing. [Only for signs](#marks-and-signs) | No |
| `border` | Width, `solid` or `none`, and color or [gradient](#gradients) in any order. Also `none` alone | No |
| `border-radius` | One to four lengths | No |
| `border-top-left-radius`, `border-top-right-radius`, `border-bottom-right-radius`, `border-bottom-left-radius` | Length | No |
| `border-start-start-radius`, `border-start-end-radius`, `border-end-end-radius`, `border-end-start-radius` | Length for a corner in reading order. The first word names the top or the bottom, the second one where a line of text starts or ends | No |
| `box-shadow` | `none` or comma-separated shadows. Each has signed x and y offsets, optional blur length, then optional signed spread. A color may precede or follow all lengths and defaults to `currentColor`. `inset` before or after them puts the shadow inside the border, over the background and under the content | No |
| `opacity` | Number clamped to 0 through 1 for the subtree | No |
| `transform` | `none`, or `translate(x, y)`, `rotate(angle)`, `skew(x, y)` and `scale(x, y)`, each at most once and in this order. [Turns an element](#transform) | No |
| `transform-origin` | `left`, `center`, `right`, `top`, `bottom` or percentages from the top left corner, one or two of them. Without it, the center | No |
| `filter` | `none`, or `blur(length)`, `brightness()`, `contrast()`, `saturate()` and `grayscale()` with a number or a percentage. [Changes the finished picture](#filters) of an element | No |
| `backdrop-filter` | The same for what lies behind an element | No |
| `color` | Color, or a [gradient](#gradients), of which children inherit one color | Yes |
| `text-decoration`, `text-decoration-line` | `underline`, `line-through`, both, or `none`. Labels draw both, links in rich text only `underline` | No |
| `padding` | One to four lengths or percentages | No |
| `padding-top`, `padding-right`, `padding-bottom`, `padding-left` | Length or percentage | No |
| `padding-inline-start`, `padding-inline-end` | Length or percentage for the side where a line of text starts or ends | No |
| `margin` | One to four signed lengths, signed percentages or `auto` | No |
| `margin-top`, `margin-right`, `margin-bottom`, `margin-left` | Signed length, signed percentage or `auto` | No |
| `margin-inline-start`, `margin-inline-end` | Signed length, signed percentage or `auto` for the side where a line of text starts or ends | No |
| `gap` | One length or percentage for both axes, or row then column | No |
| `row-gap`, `column-gap` | Length or percentage | No |
| `min-width`, `min-height` | Size | No |
| `font-family` | Comma-separated names, quoted or words. Generic families: `serif`, `sans-serif`, `monospace`, `system-ui` | Yes |
| `font-size` | Length | Yes |
| `font-weight` | Whole number 100 through 900, `normal` (400), `bold` (700) | Yes |
| `font-style` | `normal`, `italic` | Yes |
| `line-height` | Nonnegative number multiplying the font size | Yes |
| `letter-spacing` | `normal` or a length after each letter, which can be negative. `em` counts in the font size of the element, and descendants inherit the space in pixels | Yes |
| `text-align` | `start`, `center`, `end`, which follow the writing direction. The default stylesheets set `start` on controls: text fields, buttons, tabs, menus, dropdowns, tables, trees, toasts, code views and diff views among them. A text area ignores other values | Yes |
| `cursor` | `auto`, `default`, `pointer`, `text`, `none`, `col-resize`, `row-resize`, or the edge or corner that a drag resizes, from `n-resize` to `nw-resize`. `auto` leaves it to what is around the element. An element whose code sets a cursor, such as a link, keeps that one | No |
| `transition` | `none`, `spring(snappy)`, `spring(smooth)`, `spring(bouncy)` or `spring(stiffness damping mass)` with three positive numbers, for everything that moves or for one property that it names. [Several of them stand between commas](#transitions) | No |
| `fade` | The values of `transition`. [Fades an element in and out](#fade) | No |
| `fade-transform` | The values of `transform`. [Moves an element while it fades](#fade) | No |
| `animation-duration` | A time in `s` or `ms`, such as `0.8s` or `800ms`. `0s` stops the motion. [Only for repeated motion](#repeated-motion) | No |
| `--name` | Custom component values as above | Yes |

The three stroke properties change the lines that a `spinner`, a `mark`, a
`task-check` and a `live-line` draw. Without a declaration, and with
`initial`, each shape keeps the width, the ends and the corners it has of
its own, so no single default applies to all of them. Set them on the
element that draws, because its children do not inherit them.

```css
spinner { stroke-linecap: butt; }
```

#### Marks and signs

`mark-path` replaces the shape that a `mark`, a `disclosure`, a
`table-sort-arrow` and a `task-check` draw. The path lies in a box of 12 by
12 units with the origin at the top left, which stretches over the content
box of the element. One unit is one logical pixel at the default size of a
`mark`, a `disclosure` and a `task-check`. A shape can reach past its box.

- The data takes the commands `M`, `L`, `H`, `V`, `C`, `S`, `Q`, `T`, `A`
  and `Z`, absolute in upper case and relative in lower case. It starts with
  `M` or `m`. Numbers need only the space that tells them apart, so
  `M.5-1 2 3` works. Empty data draws nothing.
- The new shape is stroked where the built-in one is, in a `mark` and a
  `task-check`, and filled in a `disclosure` and a `table-sort-arrow`. Add
  `fill` or `stroke` after the path to choose. A stroke follows the stroke
  properties, and in place of a filled shape it is 1.5 logical pixels wide
  with round ends and corners. A fill uses the nonzero rule.
- A right-to-left layout mirrors the shapes that point along the line, so draw
  them for left to right. These are a closed `disclosure`, which points right,
  the `mark` of a `calendar-step`, which points left in `.previous` and right
  in `.next`, and the `mark` of `menu-item.back`, which points left.
- Data of more than 4,096 bytes, or with a point more than 1,000,000 units
  from the origin, is an error like any other wrong value.

`content` replaces the text of these signs and has no effect on any other
element:

| Selector | Sign |
| --- | --- |
| `menu-arrow` | The arrow of an item with a submenu |
| `dock-close > label` | The cross that closes a dock panel |
| `dock-grip > label` | The grip of a floating panel |
| `markdown-list-item > label` | The bullet of a list. The numbers of a numbered list stay |
| `footnote rich-text` | The link from a footnote back to its reference |

Assistive technology goes on to read the built-in sign and the name of its
control. A new sign changes the layout. Pick a character that the fonts of
the app have. In a right-to-left layout `menu-arrow` points left with a
character that Unicode mirrors, such as `\203a` or `>`, and not with an
arrow such as `\2192`.

```css
collapsible-header:expanded > disclosure { mark-path: path("M2 4l4 4 4-4") stroke; }
menu-arrow { content: "\bb"; }
```

Both properties return to the built-in look with `initial`.

The spring animates background, border and text colors, radii, opacity, transforms and filters,
and the way of a `switch-thumb` along its track.
Strokes, marks, signs, layout, text metrics and alignment change immediately. Reduced motion skips the
transition.

#### Transform

`transform` draws an element and its content rotated, scaled, skewed or moved,
and leaves the layout around it as it is:

```css
badge { transform: translate(2px, -2px) rotate(-8deg) scale(1.2); transform-origin: left bottom; }
disclosure { transition: spring(snappy); }
collapsible-header:expanded > disclosure { transform: rotate(90deg); }
```

The distances of `translate` are lengths in `px`, and the second one is zero
when it is left out. Angles are in `deg`, and the second one of `skew` is zero
when it is left out. One number in `scale` counts for both axes, and a negative
one mirrors. A `:hover` rule that moves an element away from the pointer ends
with the next move of the pointer. The element is not mirrored for a language
that reads from right to left.

#### Filters

`filter` blurs an element with its content or changes its colors, and
`backdrop-filter` does the same to what was drawn behind its box:

```css
.photo { filter: grayscale(100%) brightness(1.1); }
.glass { background: #ffffff99; backdrop-filter: blur(12px) saturate(140%); }
```

The length of `blur` is its standard deviation, from `0` to `64px`. The other
functions take a number or a percentage from zero up, where `1` and `100%`
leave the colors as they are, except in `grayscale`, where they take all color
out. The color functions apply in their order, after the blur. [Blur and
filters](/guide/styling#blur-and-filters) names the limits and the cost.

#### Repeated motion

`animation-duration` sets the time of one round of what a widget repeats:

| Selector | One round | Built-in time | With `0s` |
| --- | --- | --- | --- |
| `spinner` | A turn of the arc | `1s` | The arc rests |
| `progress` | A pass of the stripe, while the share is unknown | `2s` | The stripe rests at the start of the track |
| `text-caret` | A blink, visible and hidden | `1060ms` | The caret is always visible |

A new time takes effect while the widget moves, and the motion goes on from
where it is. `0s` leaves no timer and asks for no frames. `initial` returns
to the built-in time. Zero needs its unit too, and a negative time is an
error.

Reduced motion goes first. The arc and the stripe stand still and pulse at a
fixed pace, or do not pulse with `0s`. The caret blinks no faster than it does
on its own, while a slower blink and `0s` still apply.

#### Transitions

A spring alone moves every property that can move. A spring with the name of a
property moves that one, and a list gives several of them springs of their own.
A later part of the list wins, and a property that no part names changes at
once:

```css
.card { transition: spring(snappy), opacity spring(smooth), color none; }
.tab { transition: background-color spring(snappy); }
```

The properties that can move are `background-color`, `border-color`, `color`,
`border-radius`, `opacity`, `transform`, `filter` and `backdrop-filter`. `all`
names all of them. The thumb of a switch slides under the spring of `transform`.

#### Fade

`fade` fades an element and its content in when it mounts and out when it is
removed. Menus, dropdown lists, tooltips and toasts take it, and so do the
`backdrop` of a dialog and what `show` and `for_each` mount. A virtual list, a
table and a tree mount their rows as a person scrolls, so a `fade` on a row
starts again each time. Nothing fades without a rule or a fade in code.

From the moment it closes, an element that fades out takes no input, gives
the focus back and is gone for assistive technology. When it opens again
during the fade, it is built anew and goes on from the opacity it had. An
`enter` or `exit` in code goes before the rule. Reduced motion skips the fade.

`fade-transform` names where the element comes from as it fades in and where it
goes as it fades out. It takes what [`transform`](#transform) takes, and moves
on the spring of the fade:

```css
menu, listbox, tooltip { fade: spring(snappy); fade-transform: translate(0, -6px) scale(0.97); }
backdrop { fade: spring(snappy); }
dialog { fade-transform: scale(0.96); }
```

- Write the distances for a popup that opens downwards, or for a submenu that
  opens to the right. Where a popup opens upwards or to the left because there is
  more room, its distance on that axis turns around.
- A scale and a rotation start from the edge at what the popup hangs on, and from
  the center of any other element. A `transform-origin` goes before both.
- It needs a fade, which can be one of an element around it or one in code. The
  `dialog` above moves with the fade of its `backdrop`. An element with a fade of
  its own follows that one, until something around it fades out.
- It comes on top of the `transform` of the element, and the layout does not
  change. The pointer finds the element where it is drawn.

### Structural

Default and app sheets only. A desktop declaration of any of these is
diagnosed and removed before matching, including in inactive media rules.
None inherit by default.

| Property | Values |
| --- | --- |
| `display` | `flex`, `grid`, `block` |
| `flex-direction` | `row`, `column` |
| `flex-wrap` | `nowrap`, `wrap` |
| `flex-grow`, `flex-shrink` | Nonnegative number |
| `flex-basis` | Size |
| `align-items` | `start`, `flex-start`, `end`, `flex-end`, `center`, `stretch`, `normal` |
| `align-self` | The `align-items` values or `auto` |
| `justify-content` | `start`, `flex-start`, `end`, `flex-end`, `center`, `space-between`, `normal` |
| `position` | `relative`, `absolute` |
| `inset` | One to four signed lengths, signed percentages or `auto` |
| `top`, `right`, `bottom`, `left` | Signed length, signed percentage or `auto` |
| `inset-inline-start`, `inset-inline-end` | Signed length, signed percentage or `auto` for the side where a line of text starts or ends |
| `width`, `height` | Size |
| `max-width`, `max-height` | Size or `none` |
| `overflow` | `visible`, `clip`, `scroll` |
| `grid-template-columns`, `grid-template-rows` | Space-separated track sizes or `minmax(min, max)` tracks |
| `grid-column`, `grid-row` | `span n` with a whole count from 1 to 65535 |

A track size is a nonnegative pixel length, zero, a nonnegative fraction
such as `1fr`, `auto`, `min-content` or `max-content`. The minimum of a
`minmax()` track cannot be a fraction.

```css
.cards {
    display: grid;
    grid-template-columns: minmax(120px, 1fr) 2fr;
    gap: 8px 12px;
}
.cards > .wide { grid-column: span 2; }
```

## Media and imports

`@media` accepts these parenthesized tests:

| Feature | Values |
| --- | --- |
| `prefers-color-scheme` | `light`, `dark` |
| `prefers-reduced-motion` | `reduce`, `no-preference` |
| `prefers-contrast` | `more`, `no-preference` |
| `prefers-reduced-transparency` | `reduce`, `no-preference` |
| `min-width`, `max-width` | a length in `px`, or `0` |
| `min-height`, `max-height` | a length in `px`, or `0` |

Use `and` for tests that must all match and commas for alternatives.
Nested media rules require every enclosing query to match. Changes to
the effective preferences re-evaluate the rules.

```css
@media (prefers-color-scheme: dark) and (prefers-contrast: more) {
    .panel { border: 2px solid white; }
}
@media (prefers-reduced-motion: reduce), (prefers-contrast: more) {
    button { transition: none; }
}
```

The size features ask for the size of the window in logical pixels, and a
bound includes its own value. On a phone the keyboard does not change this
size.

`@container` asks for the size of the nearest ancestor that
`Element::container` gave the name. It takes only the size features, and
the name is required:

```css
@container side (min-width: 240px) and (min-height: 100px) {
    .detail { padding: 12px; }
}
```

The size is the content box of the container, without its padding and
border. A side that the container does not contain matches nothing. Debug
builds report this once for a rule. See
[Responsive layouts](/guide/styling#responsive-layouts).

`@import "path.css";` requires a quoted path, a terminating semicolon
and a loader. Put imports first at the top level. The desktop
[resolves files](/guide/desktop-themes#import-and-reload). In code use
`Stylesheet::parse_with_imports` and supply a loader returning a stable
source name and text. `Stylesheet::parse` and `parse_default` reject
imports. Neither opens a file.

## Diagnostics and limits

An error carries the source, one-based line and column and a message,
sometimes with a nearby spelling. A malformed selector drops the rule.
A bad declaration drops just that declaration. For example this misspelling
is intentional. The padding still applies:

```css mistake
button { backgroun-color: red; padding: 4px; }
```

- One sheet including imports: 1 MiB of text. Import nesting: 8 levels.
  A cycle is diagnosed. Rule blocks and value groups each nest up to 32.
- Selector expansion: at most 4,096 selectors and 65,536 components per
  expanded list, with a 262,144-component budget for the sheet. Expansion
  also has work budgets of 131,072 units per relative selector and 1,048,576 per sheet.
  Rejected expansions can consume work. The parser keeps already accepted
  rules when a limit stops parsing.
- Variable substitution: up to 1 MiB per expanded value and 8 MiB of
  expansion work per scope. Use short aliases rather than repeatedly
  doubling the same value.
- Desktop warning and reload limits are in [Desktop themes](/guide/desktop-themes)
  and [Known limits](./limits).

## Differences from CSS

- Interaction state takes priority over normal origin. The desktop has
  final priority only for important declarations. Inline styling is
  per property. Desktop sheets are limited to appearance.
- Selectors see the widget tree and overlay hosts. No IDs, attributes,
  siblings, `:nth-child()` and the like, `:is()`, `:where()` or `:focus`.
  Painted parts are not generated content.
- Only the listed values, properties and at-rules are supported. For
  visibility use `Element::hidden` in app code. For writing direction use
  `Element::writing_direction`. Neither `display: none` nor `direction`
  belongs in a sheet.
- Gradients blend in sRGB. A color interpolation method such as
  `in oklab` is an error. So are ellipses, `closest-side` and the like,
  a place without a color and `repeating-conic-gradient()`.
- No `rem`, viewport units, percentage arithmetic,
  `@font-face`, `@supports` or `@layer`. Use `border-dash` rather than
  `border-style: dashed`. Transitions use springs rather than durations.
- The first layer of a `box-shadow` is the lowest one.
