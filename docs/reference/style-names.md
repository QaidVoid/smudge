# Style names

Use the names in the first column as type selectors. The other columns
describe **where** they occur and which classes or conditions to add.
A named child may have unnamed layout nodes above it. Use a space for a
descendant and `>` only for a direct child. A popup matches through the
control that opened it. The entries of a `listbox` and a `menu` lie in an
unnamed column, so a `row-gap` on the popup does not reach them. Space them
with a margin, as in `listbox option { margin: 4px 0; }`. Reused
elements keep their names unless a widget replaces one.

```css
button.primary > label.caption { font-weight: bold; }
tree-item:selected { background: var(--surface-selected); }
color-popup slider.hue slider-track { border-radius: 2px; }
```

The [interaction states](/reference/stylesheets#selectors) are available
where a node has the corresponding behavior. For example, a disabled
slider matches `slider:disabled`. Select a child with
`slider:disabled slider-thumb`. The states on the parent and child are
separate. The tables call out **conditions** tied to control values.
A dot always indicates a class.

## Buttons, fields and feedback

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `button` | Action, with a direct `label.caption` for its text | `.primary` |
| `hyperlink` | A label with its own name, activated as a link | `.own-ink` keeps link color at the root |
| `separator` | Divider | |
| `field` | A named control and its supporting text | `.error` while invalid. The labels use `.name` and `.message` |
| `mark` | Painted glyph, for example a check or arrow | Paints with `color` and the [stroke properties](./stylesheets#appearance) |
| `progress` | Track and painted fill. [`animation-duration`](/reference/stylesheets#repeated-motion) sets the time the stripe takes | `.own-ink` and `.indeterminate` when the share is unknown |
| `spinner` | Painted arc, which follows `width` and `height`, or `min-width` and `min-height`, and the stroke properties. [`animation-duration`](/reference/stylesheets#repeated-motion) sets the time of a turn | `.own-ink` keeps accent ink at the root |
| `live-line` | Live chart, whose line paints with `color` and the stroke properties | `.own-ink` keeps accent ink at the root |
| `chart` | Chart of data, around its legend and its plot | |
| `chart-legend`, `chart-legend-entries`, `chart-legend-entry` | The names of the series, the box that wraps them, and one name beside its color | |
| `chart-plot` | Axes and marks. The labels of the axes paint with `color` in its font, and the lines take the stroke properties | |
| `chart-swatch` | The color of a series in the legend and the tooltip, drawn as the chart draws the series | |
| `chart-tooltip`, `chart-tooltip-rows`, `chart-tooltip-row` | The values at the crosshair, their list, and one of them beside its color | The labels use `.title` and `.value` |
| `terminal` | Terminal with its background, border and padding. Its font has to be monospace. `--terminal-background`, `--terminal-foreground`, `--terminal-cursor` and `--terminal-0` to `--terminal-15` set the colors of the text | `terminal::selection` is the selected text |
| `toast-host`, `toast` | Notification stack and individual card, with a label and optional button. [`fade`](/reference/stylesheets#fade) on `toast` fades it in and out | `.success`, `.info`, `.warning` or `.error` on the card when a kind is set |

`.own-ink` gives the default color rule enough specificity to apply at
the app root. Use `.indeterminate` for an unknown progress value.
`:indeterminate` tests a mixed checked value instead.

## Choosing and adjusting values

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `checkbox`, `checkbox-box` | Check control and its box containing a `mark`, beside a label | `:checked` on the control |
| `switch`, `switch-track`, `switch-thumb` | Switch, track and moving thumb, with a label. The thumb slides when a rule gives it a [`transition`](/guide/themes#change-how-a-control-moves) | `:checked` on the switch |
| `radio-group` | Group of choices | `.horizontal` for a row |
| `radio`, `radio-circle`, `radio-dot` | Choice, ring and dot, with a label | `:checked` and `:selected` on the chosen radio |
| `slider`, `range-slider` | Single value or pair of values | `.hue` and `.alpha` on the color picker's sliders |
| `slider-track`, `slider-fill`, `slider-thumb` | Shared rail, fill and thumb names. The [size](/guide/themes#change-the-sizes-of-a-control) of the thumb and the `height` of the track are yours to set | `.low` and `.high` on the two range thumbs |
| `number-field`, `number-editor` | Numeric field and editor region containing a `text-input` | |
| `number-divider`, `number-steppers`, `number-stepper` | Separator, stepper pair and each button with a mark | `.up` and `.down` on the buttons |
| `dropdown` | Current option label and a mark | `:expanded` when open |
| `listbox`, `option` | Popup of a dropdown or a combobox, a scroll view, and the option rows in its content. [`fade`](/reference/stylesheets#fade) on `listbox` fades it in and out | `:selected` on the chosen option. In a list that filters, `.filtered` on the `listbox` and `.active` on the highlighted option. `.sheet` on the `listbox` of a dropdown while it is a [sheet](/guide/styling#sheets-in-a-narrow-window) |
| `combobox`, `combobox-toggle` | Text field that filters a list or opens a calendar or a list of times, which matches `text-input` too, and the button at its end with a mark | `:expanded` when open, `.date` and `.time` on the fields for them, `.mirrored` when the button lies on the left |
| `calendar-popup`, `calendar` | Popup of a date field, and the calendar in it or on its own | `.sheet` on the popup while it is a [sheet](/guide/styling#sheets-in-a-narrow-window) |
| `calendar-header`, `calendar-title`, `calendar-step` | Row over the days, its button with the month, and the buttons with a mark to the months beside it | `.previous` or `.next` on the steps |
| `calendar-grid`, `calendar-months`, `calendar-week` | Days with the focus of the keyboard, the months of a year in their place, and a row of either | `:focus-visible` on the grid |
| `calendar-weekday`, `calendar-day`, `calendar-month`, `calendar-text` | Name of a day over its column, a day, a month, and the text in the last two | `:selected`, `:disabled`, `.today` and `.active` on a day or a month, `.outside` on a day of the month before or after |
| `option-title`, `option-match` | Text of an option, and the box around each stretch of matched letters | |
| `option-icon`, `option-detail`, `option-shortcut` | Picture, muted text and keys of a command | |
| `option-group`, `option-empty` | Heading over a section, and the text for a list without a match | |
| `command-palette`, `command-search` | Palette, and its top with a `mark`, a `text-input` and a `spinner` | |
| `color-picker`, `color-swatch` | Color control and swatch | `:expanded` on the open control |
| `color-popup`, `color-panel` | Editor with a color square, sliders and a text input, in the popup of the picker or in place | `slider.hue`, `slider.alpha` and `text-input.hex` |
| `color-square`, `color-gradient`, `color-marker` | Picking area, gradient and marker | |

The checkerboard and the marker's black and white rings use fixed colors
so the picked value stays legible. The sliders use the same track name
as other sliders. Scope their rules under `color-popup` or `color-panel`.

## Panels, menus and tabs

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `collapsible`, `collapsible-header`, `disclosure`, `collapsible-content` | Foldable group, header, triangle and body. [`mark-path`](/reference/stylesheets#marks-and-signs) replaces the triangle | `:expanded` on the header |
| `backdrop`, `dialog` | Modal cover and dialog content | `dialog` is a slot on the supplied content itself. Its own name still matches. `.sheet` on the `backdrop` while the dialog is a [sheet](/guide/styling#sheets-in-a-narrow-window) |
| `menu-bar`, `menu-title` | Menu bar and top-level trigger | `:expanded` on the open trigger |
| `menu`, `menu-item`, `menu-separator` | Popup, a scroll view, and the rows and dividers in its content. [`fade`](/reference/stylesheets#fade) on `menu` fades it in and out | `:checked` on a checked item and `:expanded` on an open submenu item. `.back` on the first row of a submenu that is a sheet, whose `mark` is an arrow. `.sheet` on the `menu` while it is a [sheet](/guide/styling#sheets-in-a-narrow-window) |
| `menu-check-space`, `menu-shortcut`, `menu-arrow` | Reserved check space, shortcut and submenu arrow. [`content`](/reference/stylesheets#marks-and-signs) replaces the arrow | A check uses `mark` |
| `tabs`, `tab-scroll`, `tab-list`, `tab`, `tab-panel` | Container, the scroll view around the tab strip, tab strip, choice and content. The line beside vertical tabs is a border of `tab-scroll`. With `.scrolls(false)` there is no `tab-scroll`, and the line is a border of `tab-list` | `:selected` on the chosen tab. `.vertical` on `tabs` while the tabs stand in a column |

## Window frames

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `window-frame` | The whole window | `.active` while the window is the active one, `.floating` with round corners and a shadow, `.maximized`, `.fullscreen`, `.fixed-size` when it cannot be resized, and `.tiled-top`, `.tiled-right`, `.tiled-bottom` or `.tiled-left` |
| `window-body` | The border with everything inside | |
| `window-bar`, `window-content` | The areas of the title bar and of the content, which hold the padding of the frame | |
| `title-bar` | Title bar, with a direct `label` for the title | `.active` and `.maximized` |
| `window-button` | Button in the title bar, with a `mark` | `.minimize`, `.maximize` or `.close` |
| `window-edge`, `window-corner` | Strips over the border that resize the window, and the ends of each | `.top`, `.right`, `.bottom` or `.left` |

`--frame-border-width`, `--frame-border-color`, `--frame-padding` and
`--frame-background` on `window-frame` set the look, as
[Window frames](/guide/styling#the-look-of-the-frame) shows. With `.floating`,
`--frame-radius` and `--frame-shadow` set
[the corners and the shadow](/guide/styling#round-corners-and-the-shadow).

## Scrolling, data and docking

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `scroll-view`, `scrollbar`, `scrollbar-thumb` | Scroller, bar and draggable thumb | `.horizontal` or `.vertical` on the bar, and `.idle` while it is away because a finger points and scrolls nothing |
| `drop-indicator` | Insertion line in a reorderable list | Row contents keep the names their builder gives them |
| `split`, `split-divider` | Split panes and their divider. [`width` in a row and `height` in a column](/guide/themes#change-the-sizes-of-a-control) set its thickness | `.row` or `.column` on the divider, and `.hover` while the pointer can grab it |
| `table`, `table-header`, `table-header-cell` | Data view, header and header cell | |
| `table-heading`, `table-sort-arrow`, `table-resize-handle` | Heading text, sort indication and resize grip. The arrow uses `color` and takes a [`mark-path`](/reference/stylesheets#marks-and-signs) | `.ascending` or `.descending` on the arrow |
| `table-row`, `table-cell` | Body row and cell | `:selected` on a selected row |
| `tree`, `tree-item` | Tree and visible entries | `:selected` and `:expanded` on the item |
| `dock`, `dock-strip`, `dock-panel` | Dock layout, tab strip and panel. [`height`](/guide/themes#change-the-sizes-of-a-control) sizes the strip | |
| `dock-tab`, `dock-close` | Panel selector and its close button with a `label`, whose cross [`content`](/reference/stylesheets#marks-and-signs) replaces | `:selected` on the chosen tab |
| `dock-drag-preview`, `dock-drop-zone` | Dragged title preview and destination | |
| `dock-floating`, `dock-grip` | Floating panel and drag handle with a `label`, whose sign [`content`](/reference/stylesheets#marks-and-signs) replaces. The [`padding`](/guide/themes#change-the-sizes-of-a-control) of the panel resizes it | |

The token `--sheet-breakpoint` sets the width of the window below which
menus, the lists of dropdowns and dialogs are sheets. It is not set by
default. The token `--scrollbar-width` sets the thickness of the scrollbars, 8
logical pixels by default, and the `padding` of a `scrollbar` the inset of
its thumb, 2 logical pixels per side. See
[the sizes of a control](/guide/themes#change-the-sizes-of-a-control).
The `height` of `table-header` and the borders of the header, the rows and
the cells are rules like any other. The height of the rows is not. It comes
from `TableView::row_height`.

## Text and painted parts

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `label` | Plain text and captions | `.caption` on button text, `.name` and `.message` in a field |
| `rich-text` | Paragraph of styled spans | See Markdown below for heading and code classes |
| `text-input`, `text-area` | Single-line and multiline editors | `:invalid` changes the border color. These controls have no border width by default. The picker uses `text-input.hex` |
| `text-caret` | Editor insertion bar | Follows text ink until given a background. [`width`](/guide/themes#change-the-sizes-of-a-control) is one pixel by default. [`animation-duration`](/reference/stylesheets#repeated-motion) sets the time of a blink |
| `text-gutter` | Column beside the text of a `text-area`, when the app adds one. Its `padding` comes on top of the width the app gives it | |
| `tooltip` | Hint containing a label. [`fade`](/reference/stylesheets#fade) on `tooltip` fades it in and out | |

Use these pseudo-elements at the **end** of a selector. They have no
separate child box.

- `::selection` reads `background-color` in both editors and on selectable
  labels and rich text in a selection scope.
- `::placeholder` reads `color` in empty editors.
- `::link` on rich text reads `color` and `text-decoration`. The keyboard
  outline uses `border-color`, `border-width` and `border-radius`.
- `::code` on rich text styles monospace spans with `font-family`,
  `font-size`, `background-color` and `border-radius`. An explicit span
  value can override a part value.

## Markdown, code and diffs

| Name | Role | Classes and conditions |
| --- | --- | --- |
| `markdown`, `markdown-block` | Document and block | `.top-level` on top-level blocks |
| `markdown-list`, `markdown-list-item` | List and ordinary item, with its bullet or number in a direct `label`. [`content`](/reference/stylesheets#marks-and-signs) replaces the bullet | |
| `task-item`, `task-box`, `task-check` | Task row, painted box and check. The check follows `width` and `height`, the stroke properties and [`mark-path`](/reference/stylesheets#marks-and-signs) | `:checked` on the task row. An unnamed wrapper surrounds the box |
| `code-block`, `code-header` | Fenced code and header with its label and copy button | |
| `thematic-break` | Horizontal rule | |
| `blockquote`, `blockquote-bar` | Quote and vertical rule | |
| `markdown-table`, `markdown-cell` | Table grid and cell | `.header` on the first row's cells |
| `footnotes`, `footnote-list`, `footnote` | Notes section, list and entry. [`content`](/reference/stylesheets#marks-and-signs) replaces the link back to the reference | |
| `code-view` | Code viewer | |
| `code-editor` | Code editor, which is a `text-area` too. The token `--caret-line` is the background of the line with the caret, and the numbers are in its `text-gutter` | |
| `diff-view`, `diff-line`, `diff-line-number` | Diff, line and number | `.added`, `.removed`, `.context`, `.hunk` or `.file` on the line |

Headings use `rich-text.heading` with one of `.h1`, `.h2`, `.h3`, `.h4`,
`.h5` and `.h6`. The `.code-chips` class marks rich text that draws inline
code chips. A fenced code line does not get this class.

```css
markdown rich-text.h2::code { background: var(--surface-selected); }
task-item:checked task-box { border-color: var(--success); }
diff-line.added { background: var(--diff-added); }
```
