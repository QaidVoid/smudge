# Styling and themes

<p class="lead">Style is set with builder methods on the element. Colors, radii, and spacing can be fixed values, theme tokens, or closures over signals, and interaction states are written as small patches.</p>

## Paint properties

```rust
use smudge::prelude::*;

let card = panel()
    .padding(px(16.0))
    .background(Color::rgb(28, 31, 37))
    .border(1.0)
    .border_color(Color::rgb(42, 46, 55))
    .corner_radius(10.0)
    .child(label("Synced 2 minutes ago").text_color(Color::rgb(236, 238, 243)));
```

| Method | Takes |
|---|---|
| `background` | A `Color`, a `ColorToken`, or a closure returning either (with `.into()`). |
| `border` | The border width in logical pixels, the same on all four sides. |
| `border_edges` | An `Edges<f32>` with the width of each side, such as a bottom border alone under a header. |
| `border_color` | Same as `background`. |
| `background_gradient`, `border_gradient`, `text_gradient` | A `BoxGradient`, or a closure returning one, [in the place of the color](#gradients). |
| `border_dash` | A `Dash` pattern, `None` for a solid border, or a closure returning an `Option<Dash>`. |
| `stroke_cap`, `stroke_join`, `stroke_width` | A `LineCap`, a `LineJoin` and an `f32` in logical pixels, or a closure returning one, for the lines that a [spinner, a mark or a live chart](/guide/themes#change-the-lines-a-control-draws) draws. |
| `corner_radius` | An `f32`, a `RadiusToken`, or a closure, the same on all four corners. |
| `corner_radii` | A `Corners` of `f32` radii, a `CornerRadii` with an `f32` or a `RadiusToken` per corner, or a closure returning a `CornerRadii`, such as a card whose top corners are square under a header. |
| `shadows` | An `Rc<[Shadow]>`, or a closure returning one, with outer shadow layers in paint order. |
| `inner_shadows` | The same, with shadows that the edge casts [into the element](#shadows). |
| `text_color` | A color or token, as for `background`. Text inherits it from the nearest ancestor that sets it, including a container. |
| `underline` | Whether a label's text draws an underline, in its text color. Rich text uses [`::link`](#parts) for link underlines. Containers ignore this setting. |
| `strikethrough` | Whether a line runs through a label's text, in its text color. The spans of a rich text have a `strikethrough` of their own. In code as in a stylesheet, the two lines are one setting, so either of them replaces the `text-decoration` of a sheet. |

`Color::rgb(r, g, b)` and `Color::rgba(r, g, b, a)` take 8-bit sRGB channels. `Color::hsl(h, s, l)` and `Color::hsla(h, s, l, a)` build a color the way a palette is written down: `h` in degrees, `s` and `l` from 0 to 1, both clamped, and `Color::hsl(214.0, 0.77, 0.53)` is a sky blue. `Color::WHITE`, `Color::BLACK` and `Color::TRANSPARENT` are predefined.

Where two sides of different widths meet at a rounded corner, the border's inner edge curves as a quarter ellipse whose radii are the corner radius less each side's width, so the band narrows smoothly along the curve from the wider side to the narrower one.

A node with rounded corners that clips its children, with `clip(true)` or a scroll overflow, clips them to its rounded padding box, so a full-bleed or scrolled child never covers its corners. Each corner of the clip has the corner radius less the wider of the two border sides that meet there, and a press in a cut-off corner does not reach the children.

The border widths take space from the content, so changing them lays the node out again. None of the other properties affect size, so changing them repaints the node without laying anything out again.

### Gradients

`background_gradient`, `border_gradient` and `text_gradient` paint with a `BoxGradient` in the place of a color:

```rust
use smudge::prelude::*;

let sky = BoxGradient::linear(160.0)
    .with_color(ColorToken::ACCENT)
    .with_color_at(Color::rgb(120, 70, 220), pct(70.0))
    .with_color(Color::rgb(230, 90, 140));
let hero = panel()
    .padding(px(24.0))
    .corner_radius(12.0)
    .background_gradient(sky.clone())
    .child(label("Good morning").text_color(Color::WHITE));
let title = label("Pulse").font_size(32.0).text_gradient(sky);
```

A `BoxGradient` stretches with the box of its element, so it needs no coordinates:

| Constructor | Runs |
|---|---|
| `BoxGradient::linear(angle)` | Across the box. The angle is in degrees clockwise from up, so 90 runs to the right and 180 down. |
| `BoxGradient::radial()` | In circles from the center to the farthest corner, or as far as `with_radius` says. |
| `BoxGradient::conic(angle)` | Once around the center, clockwise from the angle. |

`with_center` moves the center of the last two. `with_color` adds a color between its neighbors, and `with_color_at` adds one at a place in percent or in pixels along the way. Two colors at one place make a hard edge. `repeating` starts a linear or radial gradient again after its last color, which makes stripes and rings. The colors can be theme tokens, and a closure can return the gradient, so it can follow a signal.

Gradients always blend in sRGB, and the alpha is part of what blends, so one into `Color::TRANSPARENT` only fades. All renderers draw them in 512 steps.

The gradient of a border runs across the whole box and shows through the band of the border. The gradient of a text runs across the content box of a label or of a rich text. Spans with a color of their own keep it, and so do emoji. Text in children does not continue the gradient. It inherits one color, the first of the gradient that is not transparent. Painted [parts](#parts), the text of fields and the caret take that color too.

A later color replaces a gradient, and a later gradient a color, also in the states and variants below. A [transition](#transitions) moves between two colors only, and a gradient switches at once.

A stylesheet writes them as `linear-gradient()`, `radial-gradient(circle)` and `conic-gradient()`. [The reference](/reference/stylesheets#gradients) lists what it takes.

### Dashed borders

`border_dash` dashes the border, as a drop zone's outline is:

```rust
use smudge::prelude::*;

let drop_zone = panel()
    .padding(px(24.0))
    .border(2.0)
    .border_color(ColorToken::BORDER)
    .border_dash(Dash::new([6.0, 4.0]))
    .corner_radius(8.0)
    .child(label("Drop files here"));
```

`Dash::new` takes the lengths of the dashes and gaps, alternating and dash first, in logical pixels. The dashed line runs along the middle of the border, around the rounded border box. When the sides have different widths, the dashes take the widest side's width all the way round. A pattern with a negative length, or whose lengths add up to nothing, draws the border solid. Changing the pattern repaints the node without laying it out again.

### Shadows

A card can cast a wide, soft shadow and a tighter shadow near its edge. Set both with `Element::shadows(impl Into<Value<Rc<[Shadow]>>>)`:

```rust
use std::rc::Rc;
use smudge::prelude::*;

let card = panel()
    .padding(px(16.0))
    .background(ColorToken::SURFACE)
    .corner_radius(10.0)
    .shadows(Rc::<[Shadow]>::from([
        Shadow::new(Point { x: 0.0, y: 10.0 }, 24.0, ColorToken::BACKDROP)
            .with_spread(2.0),
        Shadow::new(Point { x: 0.0, y: 2.0 }, 4.0, Color::rgba(0, 0, 0, 48))
            .with_spread(-1.0),
    ]))
    .child(label("Saved"));
```

`Shadow` lives in `smudge_core::style` and is re-exported by `smudge::prelude`. `Shadow::new(offset: Point, blur: f32, color: impl Into<ColorValue>)` creates a layer with zero spread. The offset translates the shadow from the node's border box in logical pixels. Blur is also in logical pixels and equals twice the Gaussian standard deviation: `blur = 2 * sigma`. Double a standard deviation before passing it as the blur value.

`with_spread(f32)` grows the shadow rectangle on every side and adds the same amount to its corner radius before blur. A negative spread shrinks both, with the radius clamped to zero so it never becomes negative. An empty shadow rectangle draws nothing. If the node has asymmetric corner radii, every shadow uses the largest corner radius before applying spread.

Layers paint in array order. The first layer is lowest, so the wide shadow above sits below the tight one, and every layer stays beneath the node's fill. Blur expands paint damage bounds, not layout bounds. Shadows never change layout or hit testing. Shadow colors accept theme tokens, as the wide layer does here, and a theme color change repaints them without layout.

`Element::inner_shadows` takes the same layers and draws them inside the node, as for a field that looks sunk in or a button that is pressed:

```rust
let well = panel()
    .padding(px(12.0))
    .background(ColorToken::SURFACE)
    .corner_radius(8.0)
    .inner_shadows(Rc::<[Shadow]>::from([Shadow::new(
        Point { x: 0.0, y: 2.0 },
        6.0,
        ColorToken::BACKDROP,
    )]));
```

They lie over the fill and under the border and the content. The offset moves the part that stays free, so a positive `y` lets the upper edge cast the shadow, and a spread makes that part smaller. In a stylesheet, `inset` turns a layer of `box-shadow` into one of these:

```css
button:active { box-shadow: inset 0 2px 5px rgb(0 0 0 / 35%); }
```

## Theme tokens

A token names a stylesheet custom property. `ColorToken::SURFACE` names
`--surface`, `RadiusToken::MEDIUM` names `--radius-medium`, and
`SpaceToken::LARGE` names `--space-large`. Rust token strings omit the
leading `--`. The core stylesheet supplies the light and dark palettes,
including `--window`, the default [window clear color](./windows#the-settings-of-a-window).
If a clear-color token resolves to a translucent color, the app draws it
opaque and reports a diagnostic once per distinct value.

```rust
let surface = panel()
    .background(ColorToken::SURFACE)
    .border(1.0)
    .border_color(ColorToken::BORDER)
    .corner_radius(RadiusToken::MEDIUM)
    .child(label("Theme-aware").text_color(ColorToken::TEXT));
```

Each node inherits its parent's computed tokens. A widget reads its own
scope through `PaintCx::theme`. The app can inspect the root scope with
`app.root_theme()` and iterate its `colors()`, `radii()` and `spaces()`.
To change the values, add a stylesheet rather than editing the theme.

A property that uses `var()` takes its value where it is declared:

```css
:root { --accent: blue; --badge: var(--accent); }
.sidebar { --accent: red; }
```

Inside the sidebar, `var(--accent)` is red but `var(--badge)` is still blue.
To make the badge red too, repeat `--badge: var(--accent)` on `.sidebar`.
The default `--accent-hover`, `--accent-pressed`, `--accent-text` and
`--selection` all use the accent at `:root`. A sidebar that changes
`--accent` locally inherits those already computed colors. To change just
its selection highlight, redeclare `--selection` on `.sidebar` or style
[`::selection`](#parts) directly.

Use `var(--badge, blue)` to supply a fallback for a missing or cyclic custom
property. Without a fallback, the declaration using that property is invalid.
Built-in tokens have a type. An invalid color, radius or spacing token reports
a diagnostic and keeps the parent's value, or the current scheme's default at
the root. This applies both to `var()` and to Rust token lookups.

### Spacing tokens

Padding, margin and gaps accept `SpaceToken::SMALL`, `MEDIUM` and `LARGE`,
which default to 4, 8 and 12 logical pixels. Changing a spacing token
triggers layout for the nodes that use it. Override values with custom
properties or use a typed root stylesheet:

```rust
use smudge::core::stylesheet::Stylesheet;

let form = column()
    .padding(SpaceToken::LARGE)
    .gap(SpaceToken::MEDIUM)
    .margin(SpaceToken::SMALL)
    .child(button("Save").padding_xy(Spacing::xy(SpaceToken::LARGE, px(6.0))));

let compact = Stylesheet::new().tokens(|t| {
    t.space(SpaceToken::LARGE, 8.0).space(SpaceToken::MEDIUM, 4.0);
});
```

Install `compact` with `app.add_stylesheet(compact)`. The form's padding
and gap get smaller, as does the button's horizontal padding. Its fixed
vertical padding stays at 6 logical pixels.

### Switching the color scheme

`app.set_color_scheme(Some(ColorScheme::Dark))` sets an override.
`app.set_color_scheme(None)` resumes following the platform. Bind a user
toggle with `app.bind_color_scheme`. Views can read the effective scheme
reactively with `smudge::core::window::color_scheme()`.

```rust
let dark = RwSignal::new(true);
let toggle = dark.clone();
run_with(
    WindowOptions::default(),
    move || {
        column()
            .background(ColorToken::SURFACE)
            .child(button("Toggle theme").on_press(move || toggle.update(|d| *d = !*d)))
    },
    move |app| {
        app.bind_color_scheme(move || Some(if dark.get() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }));
    },
)?;
```

### Following the desktop's preference

By default the app follows the platform. If it has no preference, the app
uses light. On Linux the window waits up to one second for the desktop's
initial report before drawing its first frame.

Use `tokens` for both schemes and `tokens_for` for just one. Like
`@media (prefers-color-scheme: dark)` in CSS, `tokens_for` follows the
effective scheme, including any app override:

```rust
use smudge::core::stylesheet::Stylesheet;

let palette = Stylesheet::new()
    .tokens(|t| {
        t.color(ColorToken::ACCENT, Color::hsl(155.0, 0.63, 0.38));
    })
    .tokens_for(ColorScheme::Dark, |t| {
        t.color(ColorToken::ACCENT, Color::hsl(155.0, 0.63, 0.52))
            .color(ColorToken::WINDOW, Color::rgb(20, 22, 26));
    });
app.add_stylesheet(palette);
```

### Accent and contrast

By default, `--accent` follows the system color `AccentColor`. Without a
system accent, it uses the built-in accent of the effective light or dark
scheme. `AccentColorText` is whichever of black and white contrasts more
with that system color.

To keep your brand color even when the system accent changes, set
`--accent` at the root of an app stylesheet:

```rust
use smudge::core::stylesheet::Stylesheet;

app.add_stylesheet(Stylesheet::parse("brand.css", ":root { --accent: #228800; }"));
```

The default `--accent-text` uses `contrast-color(var(--accent))`, so this
green gets black text. The hover and pressed colors lighten for black
text and darken for white text. Use `var(--accent-text)` on your brand
color, not `AccentColorText`, which still follows the system.

When the system asks for more contrast, the default palette strengthens
text, borders and focus rings in both schemes. Use
`@media (prefers-contrast: more)` to adapt your own colors too. Your
styles still override the defaults. See [platform limits](/reference/limits)
for which systems report these preferences.

Readable text on an accent does not mean the accent stands out against
its surroundings. Check your brand color against both light and dark
surfaces. To keep the system accent elsewhere, try `var(--focus-ring)`
for the spinner's `color` and the `border-color` of `slider-thumb`. Give
`slider-fill` a background that contrasts with `slider-track`. On
`progress`, choose a `color` that contrasts with its background. For a
selection highlight independent of the accent, set `--selection` to
`var(--surface-selected)` on `:root` and check it against both the text
and its background.

## Interaction states

`hover`, `pressed`, `focused`, `invalid_style` and `disabled_style` take a patch: a few properties that apply only while the node is in that state. `invalid_style` pairs with `invalid`, which marks a value the application rejects.

```rust
let row_item = panel()
    .padding(px(8.0))
    .corner_radius(6.0)
    .background(Color::TRANSPARENT)
    .hover(|p| p.background(ColorToken::SURFACE_HOVER))
    .pressed(|p| p.background(ColorToken::SURFACE_PRESSED))
    .on_press(|| println!("opened"));
```

Patches apply in a fixed order: base, hovered, drop target, invalid, focused, pressed, then disabled. A pressed button that is also hovered therefore shows its pressed color, and a focus ring shows on an invalid field. A patch overrides only the properties it sets. A state change can also restyle descendants, for example when they inherit a hover color. The `focused` patch applies only while focus last moved by keyboard, so a focus ring follows Tab and not a mouse click.

Disabling a hovered container removes its hover while its enabled child can stay hovered. Re-enabling it can restore hover without moving the pointer. While a press holds hover, a disabled-state change takes effect on hover at release.

Patches hold fixed values. For a value that changes with your own state, bind the base property to a closure and let the patches override it while their state is active.

`disabled(true)`, or a closure, prevents the node from taking new pointer input and applies its `disabled_style` patch. An already hovered node still gets `on_hover(false)` when it leaves the hovered chain.

## Opacity

`opacity` draws a node and everything under it as one group, blended at a value from 0.0 to 1.0:

```rust
let ghost = panel()
    .padding(px(8.0))
    .background(ColorToken::SURFACE)
    .opacity(0.5)
    .child(label("Archived"));
```

The children cover each other as usual, and only the result shows through, so overlapping children never show through each other. A node at 0.0 draws nothing, while it still takes part in layout and hit testing. Changing the opacity repaints no child: the group is blended again over the pixels it covers.

## Transforms

`transform` rotates, scales, skews and moves a node together with everything in it:

```rust
let stamp = panel()
    .padding(px(8.0))
    .border(2.0)
    .transform(Transform::new().rotate(-8.0).scale(1.2))
    .transform_origin((0.0, 100.0))
    .child(label("Paid"));
```

A rotation counts in degrees and goes clockwise, and `translate` counts in logical pixels. The parts always apply in one order, whichever order you call them in: the node is scaled first, then skewed, then rotated, then moved. Nest two nodes to get another order. `transform_origin` names the point that stays in place, in percent of the node's width and height from its top left corner. Without it, that is the center.

Layout does not know about transforms. The node keeps the room it has without one, its neighbors stay where they are, and it can draw over them. The pointer finds the node where it shows, a popup hangs on the rectangle around it there, and that rectangle is also what a screen reader gets and what scrolls into view with the focus. Text stays sharp, because the letters are drawn at their final size and angle. Only bitmap emoji are stretched like pictures. A scale of zero draws nothing and takes no input.

A changed transform repaints the pixels the node covered and those it covers now, without a layout pass. Turned text costs more to draw than upright text, because its letters are not kept from one frame to the next. When a node moves under a pointer that rests, the hover follows with the next move of the pointer. A scroll by the wheel inside a turned node goes along the axes of the node.

## Blur and filters

`filter` changes the finished picture of a node with everything in it. It blurs the picture or changes its colors:

```rust
let locked = panel()
    .padding(px(12.0))
    .filter(Filter::new().blur(4.0).grayscale(1.0))
    .child(label("Members only"));
```

The number of a blur is its standard deviation in logical pixels, as in `blur(4px)` on the web, and goes up to 64. `brightness`, `contrast` and `saturate` leave a picture as it is at `1.0`, and `grayscale` takes all color out at `1.0`. The color changes apply in the order that you call them in, after the blur. Between two of them nothing is cut off, so a bright picture that is darkened again keeps its light parts.

Layout and the pointer do not know about filters. A blur reaches past the node, and a parent that clips cuts it off there. The opacity of the node applies to the filtered picture, and a transform turns the node with its filter.

`backdrop_filter` changes what lies behind a node instead, like frosted glass. Give the node a translucent background, or it hides its own effect:

```rust
let glass = panel()
    .padding(px(16.0))
    .corner_radius(12.0)
    .background(Color::rgba(255, 255, 255, 150))
    .backdrop_filter(Filter::new().blur(12.0).saturate(1.4))
    .child(label("Now playing"));
```

Behind a node is everything drawn before it in the same window, also outside of its parent. The filter fills the box of the node up to its rounded corners. It has these limits:

- It is left out in a node that has a `filter`, or lies in one. The background of the node still shows.
- It does not see the desktop behind a translucent window, or the window behind a popup that has a surface of its own. In a translucent window, the sharp picture still shines through the blurred one where both are translucent.
- On Android, native views behind the node are missing in the blurred picture.
- A blur under a transform that stretches one side more than the other is equally wide on both.

In a stylesheet, both take the functions of the web, with a number or a percentage:

```css
.photo { filter: grayscale(100%) brightness(1.1); }
.photo:hover { filter: none; }
.glass {
    background: rgba(255, 255, 255, 0.6);
    backdrop-filter: blur(12px) saturate(140%);
}
@media (prefers-reduced-transparency: reduce) {
    .glass { background: #ffffff; }
}
```

**Text on glass.** Android 10 and 11 cannot blur, so there the background of the node covers a sharp picture, and text on it can be hard to read. `prefers-reduced-transparency` holds on these versions, and the rule above makes the glass solid. An app can turn it on for a setting of its own with `app.set_reduced_transparency(true)`. Filters that only change colors work on every version, except in a backdrop.

**What it costs.** A node without a filter costs nothing more. A filter alone costs little while nothing in it or behind it changes, because the CPU renderer then draws no part of it.

- With the CPU renderer, only the damaged part is filtered again. A blinking caret behind glass is cheap, and a video or a scrolling list behind a large panel costs several times what it costs without the glass. A blur of one or two pixels costs the most for its size, because wider ones work on a smaller copy of the picture, but a wide one reads more around the damage.
- With the GPU renderer, every frame draws the whole window, and what lies behind each glass panel once more for it. The size and the number of the panels count, and the radius hardly does. A few panels are fine at the refresh rate of a display, and a list with glass in every row is not. Put one glass panel behind the list instead.
- A high pixel density costs more on both, because there are more pixels to draw before they are blurred.

## Transitions

`transition` moves a node's background, border color, text color, corner radius, opacity, transform and filters under a spring whenever their values change, instead of switching them at once. The change can come from a state patch, a bound closure or a theme switch.

```rust
let row_item = panel()
    .padding(px(8.0))
    .corner_radius(6.0)
    .background(Color::TRANSPARENT)
    .hover(|p| p.background(ColorToken::SURFACE_HOVER))
    .transition(Spring::SNAPPY);
```

`Spring::SNAPPY` suits state changes, `Spring::SMOOTH` arrives without overshooting, and `Spring::BOUNCY` swings past its value and back. A `Spring` of your own sets its stiffness, damping and mass. Colors move in linear sRGB with premultiplied alpha, so a fade never passes through a darker or lighter color than its ends, and a background or border that appears or goes away fades in or out. A node can animate between two text colors of its own, but switches to or from an inherited color immediately. Children that inherit a moving text color follow it on every frame. A new value that arrives mid-motion continues from where the motion is, at the speed it has, so a hover that ends halfway turns back without a jump. The node's first paint shows its values as they are.

A transform moves part by part, so a node that rotates by half a turn goes around and does not shrink on the way:

```rust
let open = RwSignal::new(false);
let turned = open.clone();
let arrow = label("\u{203a}")
    .transform(move || Transform::new().rotate(if turned.get() { 90.0 } else { 0.0 }))
    .transition(Spring::SNAPPY);
```

Color, opacity, transform and filter changes repaint the affected nodes without a layout pass. Font sizes and other text metrics do not animate. The window keeps drawing frames while anything moves and goes idle once everything has arrived. When the system asks for reduced motion, every new value shows at once. The window reads that setting from the desktop's settings portal on Linux and the `prefers-reduced-motion` media query on the web, following their changes, and from the system's accessibility settings on Windows and macOS, when it starts and whenever it regains the focus. On Android it follows the setting that turns animations off. `App::set_reduced_motion` overrides it for your app. Layout properties never move.

## Styling children

`style_children` applies a patch to every direct child. The closure receives the child's inline style and a fresh patch builder. Return the builder with just the properties you want to set. The patch applies to children already added and to children added later.

```rust
let tags = row()
    .gap(6.0)
    .style_children(|_, patch| {
        patch
            .padding(SpaceToken::SMALL)
            .background(ColorToken::SURFACE_HOVER)
    })
    .children(["rust", "gui", "cpu"].map(label));
```

## Text style

Set a text property once on a container. Each descendant inherits the
computed value unless it sets that property itself. This works for
`text_color`, `font_family`, `font_size`, `font_weight`, `italic`,
`line_height`, `letter_spacing` and `text_align`, whether the value comes from a
builder, a binding, a state patch or a stylesheet.

```rust
let summary = column()
    .font_size(16.0)
    .line_height(1.4)
    .text_color(ColorToken::TEXT_MUTED)
    .hover(|p| p.text_color(ColorToken::TEXT))
    .child(label("Account").font_size(em(1.25)).font_weight(700))
    .child(label("Last updated yesterday"));
```

The heading is 20 logical pixels and bold. The second label stays at 16.
Both change color on hover. In `font_size`, `em(1.25)` means 1.25 times the
parent's font size. In a width, padding or other [length](./layout#lengths),
`em` uses the element's own computed font size.

`letter_spacing(Length::Em(0.08))` adds space after each letter, as for a small
heading in capitals, and a negative length draws the letters closer together.

In a stylesheet, set `color`, `font-family`, `font-size`, `font-weight`,
`font-style`, `line-height`, `letter-spacing` and `text-align`. For example, `.sidebar { color: var(--text-muted); font-size: 13px; }`
styles the text below a sidebar. An inherited color is already resolved.
To use a different `--text` in that subtree, set `color: var(--text)` where
you override the token. See [Text and input](./text-and-input#default-style)
for font choices and defaults.

## Stylesheets

[Writing themes](./themes) walks through a full cascade and shows how a
library supplies default rules. To share a palette across apps, see
[Desktop themes](./desktop-themes).

Use a stylesheet when the same look applies to several elements. Add
classes with `class` or `class_if`; widget libraries can also give elements a
type name with `style_name`. Register app styles during setup:

```rust
use smudge::core::app::App;
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

fn setup(app: &mut App) {
    app.add_stylesheet(Stylesheet::parse(
        "alerts.css",
        ".warning { background: #713825; } .warning:hover { background: #89472e; }",
    ));
}

let warning = panel().class("warning").width(px(90.0)).height(px(28.0));
```

Within a state, app sheets override desktop and widget defaults, and inline
builders override normal sheets only for fields they set. States stack
above the base appearance, so the hover rule can still change the
background. An app's important declaration beats normal inline styles; the
desktop's important declarations have final priority. Use
`App::bind_stylesheet` to keep an app sheet updated from a signal.

On the first layout and every resize, the viewport takes precedence over
the app root's `width` and `height` properties, even when a `:root` rule
marks them `!important`. Minimum and maximum sizes still constrain the
root. To size a panel independently of the window, place it inside the
root and style the child.

### Responsive layouts

A stylesheet can follow the size of the window:

```css
.page { flex-direction: column; padding: 8px; }
@media (min-width: 600px) {
    .page { flex-direction: row; padding: 24px; }
}
```

`min-width`, `max-width`, `min-height` and `max-height` take a length in
logical pixels and include that length. When the window crosses it, only
the nodes that such a rule matches are styled again, in the same frame. An
app without such rules does no work for this. On a phone the keyboard does
not count, so the layout stays while the user types.

A part of the app often needs to follow its own room instead, for example a
card that lies in a narrow side bar or in a wide page. Give the element
around it a name with `container`, and ask for its size:

```rust
use smudge::core::app::App;
use smudge::core::element::ContainerAxis;
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

fn setup(app: &mut App) {
    app.add_stylesheet(Stylesheet::parse(
        "cards.css",
        ".card { flex-direction: column; gap: 4px; }
         @container cards (min-width: 320px) {
             .card { flex-direction: row; gap: 16px; }
         }",
    ));
}

let cards = panel()
    .container("cards", ContainerAxis::Inline)
    .grow(1.0)
    .child(
        panel()
            .class("card")
            .child(label("Rain"))
            .child(label("Until the evening")),
    );
```

The width of an `Inline` container does not follow its content. It is the
width that the element would have if it were empty, so give it a width, let
it grow, or let its parent stretch it. This way no answer can change the
size that it came from. `Block` does the same for the height, and `Both`
for the two. A rule that asks for a side that the container does not contain
never matches, and a debug build reports it.

A rule finds the nearest container of the name above the element. It does
not match the container itself.

### Sheets in a narrow window

On a phone a menu is easier to reach along the bottom of the window. Name
the width below which menus, the lists of dropdowns and dialogs open there:

```css
:root { --sheet-breakpoint: 500px; }
```

Without this property they open beside their button or in the middle, at
any width. A part of the app can set it to `0` to keep its popups. The
popup, or the `backdrop` around a dialog, has the class `sheet` while it is
one, so `menu.sheet` changes the look of a sheet. An overlay of your own
takes part with `sheet_when_narrow` on its top element.
`sheet_when_narrow_telling(signal)` also tells you in a signal when it is a
sheet. A submenu that is a sheet starts with a row that goes back, a
`menu-item.back`, with the name of the item that opened it.

### Scoping a scrollbar rule

A scrollbar and its thumb are child elements. Use `>` to match the
vertical thumb of the `files` view without also matching the thumbs of
scroll views nested inside it.

```rust
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

let names = ["notes.md", "outline.md", "tasks.md"];
let files = scroll(column().children(names.map(label)))
    .class("files")
    .height(px(36.0));
let sheet = Stylesheet::parse(
    "files.css",
    "scroll-view.files > scrollbar.vertical > scrollbar-thumb { background-color: #1764b0; }",
);
```

Register `sheet` with `app.add_stylesheet(sheet)` during setup. The rule
changes the thumb's resting color. The vertical track stays eight logical
pixels wide, with the thumb inset two pixels on each side.

### Parts

To change a field's placeholder without recoloring what the user types,
put `::placeholder` at the end of the selector. It targets a part the
widget paints, not a separate element.

```rust
use smudge::core::stylesheet::Stylesheet;
use smudge::prelude::*;

let sheet = Stylesheet::parse(
    "search.css",
    ".search::placeholder { color: var(--accent); }
     .search::selection { background-color: var(--surface-selected); }
     .hint::link { color: var(--accent); }
     .hint::code { background-color: var(--surface-hover); }",
);

let search = text_input(RwSignal::new(String::new()))
    .class("search")
    .accessible_label("Filter files")
    .placeholder("Filter by name");
```

Register `sheet` with `app.add_stylesheet(sheet)` during setup. The first
two rules style the search field. Put `.class("hint")` on a rich text
paragraph below it to style its links and inline code, such as `*.rs`.

| Part | Where it applies | Properties the widget uses |
|---|---|---|
| `::selection` | Text inputs, text areas and each selectable label or rich text paragraph in a selection scope | `background-color` |
| `::placeholder` | Empty text inputs and text areas | `color` |
| `::link` | Rich text links | `color` and `text-decoration` (`underline` by default, or `none`). The keyboard focus ring uses `border-color`, `border-width` and `border-radius`. |
| `::code` | Spans marked `monospace: true` | `font-family`, `font-size`, `background-color` and `border-radius` |

Each part starts with its element's computed text properties, not its
background. Part rules follow the same state and priority order as other
rules. In the same state, a normal app rule overrides the default for
that part without changing the element. A span's explicit color, size or
background still wins over the corresponding part value.

The caret is a child element, not a painted part. It follows the text
color of its input or text area by default. To give the caret its own
color, set `background-color` on `text-caret`. Its
[`width`](./themes#change-the-sizes-of-a-control) makes it thicker.

## Window frames

An app that draws its own title bar turns the window system's frame off
and puts `window_frame` around its content. The frame has a title bar, a
border, and edges and corners that resize the window:

```rust
use smudge::widgets::window_frame;

let attributes = WindowAttributes::new()
    .title("Notes")
    .decorations(false);
let notes = RwSignal::new(String::new());
run(attributes, move || {
    window_frame(text_area(notes.clone()).grow(1.0))
})?;
```

The title bar shows the window's title, which `commands::set_title`
changes. A drag moves the window, a double click maximizes or restores it,
and a secondary press or a resting finger opens the window menu of the
desktop. The frame follows the state of the window: a maximized one has no
border and no edges to pull, a fullscreen one hides the bar, also one of your
own, and a window that is not `resizable` has no maximize button. The buttons
and the menu are there where `commands::supports` reports `Capability::Minimize`,
`Capability::Maximize` and `Capability::WindowMenu`. The buttons are no Tab
stops, and a press on the frame leaves the keyboard focus in the content.

### A title bar of your own

`title_bar` is the usual arrangement of two parts, and `window_frame` takes
any other. `title_area` is an empty bar that moves the window, and
`window_button` is a button with its name, its icon and what it does. Choose
the order and the icons, leave a button out, or put widgets between them.
This bar asks about unsaved changes, has its buttons on the left and a
search button of the app:

```rust
use smudge::commands;
use smudge::widgets::{
    WindowButton, title_area, window_button, window_button_with_icon, window_frame,
};

let close = window_button(WindowButton::Close).on_press(move || {
    if unsaved.get() {
        asking.set(true);
    } else {
        commands::close();
    }
});
let icon = label(|| String::from(if commands::maximized() { "-" } else { "+" }));
let bar = title_area()
    .child(close)
    .child(window_button_with_icon(WindowButton::Maximize, icon))
    .child(label(commands::title))
    .child(button("Search").on_press(search));
let framed = window_frame(content).title_bar(bar);
```

`on_press` replaces what a window button does.

### The look of the frame

A stylesheet changes the look. Set the border, the padding and the
background through the custom properties of `window-frame`:

```rust
use smudge::core::stylesheet::Stylesheet;

let sheet = Stylesheet::parse(
    "frame.css",
    "window-frame {
         --frame-border-width: 2px;
         --frame-border-color: var(--accent);
         --frame-padding: 0;
     }
     title-bar { height: 24px; background: #102030; color: #ffffff; }",
);
```

| Property | What it sets |
|---|---|
| `--frame-border-width` | The width of the border, 1 pixel by default. |
| `--frame-border-color` | The color of the border. |
| `--frame-padding` | The room between the border and what is inside, 4 pixels by default and none in a `floating()` frame. |
| `--frame-background` | The color behind the padding and the title bar. |

One rule is enough for every state, because a maximized window and a tiled
side drop the border whatever its width is. A `border` or a `padding` on
`window-body` itself would stay in all of them. The edges that resize are as
wide as the border and the padding together, and at least 5 pixels, so with
a thin border they lie a little over the content.

The title and the buttons fade while the window is not the active one, also
with colors of your own. `commands::active` reads that. It can stay `true` while
`commands::focused` is `false`, because some systems take the focus away while a
person moves the window or has one of its menus open. For more, the frame and the bar have classes for the
state of the window, such as `.active`, `.maximized` and `.tiled-left`, which
[Style names](/reference/style-names#window-frames) lists.

### Round corners and the shadow

Some compositors on Wayland, such as the one of GNOME, leave the frame of a
window to the app. There an ordinary window gets a `window_frame` without code
of your own. That one is `floating()`: it has round corners and a shadow, and a
press in the shadow, up to 10 pixels beside the window, resizes it. Two more
custom properties set its look:

```rust
use smudge::core::stylesheet::Stylesheet;

let sheet = Stylesheet::parse(
    "shadow.css",
    "window-frame {
         --frame-radius: 8px;
         --frame-shadow: 0 2px 12px 1px rgb(0 0 0 / 30%);
     }",
);
let plain = Stylesheet::parse(
    "plain.css",
    "window-frame { --frame-radius: 0; --frame-shadow: none; }",
);
```

| Property | What it sets |
|---|---|
| `--frame-radius` | The radius of the corners, 15 pixels by default. |
| `--frame-shadow` | The layers of the shadow, as for `box-shadow`. By default they are weaker while the window is not the active one. |

- **All that the window shows ends at the round corners,** also a picture up to
  its edge, a menu inside of it and the backdrop of a dialog.
- **The shadow is not a part of the window.** The size of the window, the places
  in it and its popups count from its corner, and content that changes never
  draws the shadow again.
- **A maximized or fullscreen window has neither.** A side that touches another
  window or the edge of the screen has no shadow and no round corners.
- **`WindowOptions::client_frame` decides** which frame such a window gets. Call
  `floating()` on your own one to keep the corners and the shadow, as
  [A frame that the app draws](./windows#a-frame-that-the-app-draws) shows.

### Limits of the frame

- The frame is a part of the window's content. The backdrop of a `modal`
  covers it, and while a modal window of the app is open it hears no presses,
  so the user cannot move or close the window behind.
- A frame that you put around the content yourself has no shadow and no round
  corners. Those need room outside of the window, which only
  [the frame of Smudge](#round-corners-and-the-shadow) has.
- A compositor that embeds Smudge tells its title bars about windows beside
  each other, as
  [Title bars for other programs](./embedding#title-bars-for-other-programs)
  shows.
