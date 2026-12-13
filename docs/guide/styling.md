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
| `border_dash` | A `Dash` pattern, `None` for a solid border, or a closure returning an `Option<Dash>`. |
| `corner_radius` | An `f32`, a `RadiusToken`, or a closure, the same on all four corners. |
| `corner_radii` | A `Corners` of `f32` radii, a `CornerRadii` with an `f32` or a `RadiusToken` per corner, or a closure returning a `CornerRadii`, such as a card whose top corners are square under a header. |
| `shadows` | An `Rc<[Shadow]>`, or a closure returning one, with outer shadow layers in paint order. |
| `text_color` | The color of the node's own text, on a label or an input. A container ignores it; use `style_children` or `provide_text_style` to color the text below it. |
| `underline` | Whether a label's text draws an underline, in its text color. A rich text paragraph underlines only its link spans; a container ignores it. |

`Color::rgb(r, g, b)` and `Color::rgba(r, g, b, a)` take 8-bit sRGB channels. `Color::hsl(h, s, l)` and `Color::hsla(h, s, l, a)` build a color the way a palette is written down: `h` in degrees, `s` and `l` from 0 to 1, both clamped, and `Color::hsl(214.0, 0.77, 0.53)` is a sky blue. `Color::WHITE`, `Color::BLACK` and `Color::TRANSPARENT` are predefined.

Where two sides of different widths meet at a rounded corner, the border's inner edge curves as a quarter ellipse whose radii are the corner radius less each side's width, so the band narrows smoothly along the curve from the wider side to the narrower one.

A node with rounded corners that clips its children, with `clip(true)` or a scroll overflow, clips them to its rounded padding box, so a full-bleed or scrolled child never covers its corners. Each corner of the clip has the corner radius less the wider of the two border sides that meet there, and a press in a cut-off corner does not reach the children.

The border widths take space from the content, so changing them lays the node out again. None of the other properties affect size, so changing them repaints the node without laying anything out again.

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

## Theme tokens

A token names a role instead of a fixed value. Colors and radii resolve against the current theme at paint time. Spacing tokens resolve at layout time. A spacing change invalidates layout where the active style uses a token whose value changed. Parents and siblings can still move to accommodate the new sizes.

```rust
let surface = panel()
    .background(ColorToken::SURFACE)
    .border(1.0)
    .border_color(ColorToken::BORDER)
    .corner_radius(RadiusToken::MEDIUM)
    .child(label("Theme-aware").text_color(ColorToken::TEXT));
```

| Color tokens | Radius tokens |
|---|---|
| `SURFACE`, `SURFACE_HOVER`, `SURFACE_PRESSED`, `SURFACE_SELECTED` | `SMALL` |
| `TEXT`, `TEXT_MUTED` | `MEDIUM` |
| `ACCENT`, `ACCENT_HOVER`, `ACCENT_PRESSED`, `ACCENT_TEXT` | `LARGE` |
| `BORDER`, `FOCUS_RING` | |
| `LINK` | |
| `ERROR`, `SUCCESS`, `INFO`, `WARNING` | |
| `ERROR_SURFACE`, `SUCCESS_SURFACE`, `INFO_SURFACE`, `WARNING_SURFACE` | |
| `BACKDROP` | |

The four kind colors mark a success, something to know, a warning and a failure, and each `*_SURFACE` is the background for content of that kind, a tint of its color mixed over the surface color that text in the `TEXT` color reads on. A toast of a kind uses them for its border and background.

The built-in widgets use tokens throughout, so they follow the theme with no extra code. `Theme::light()` and `Theme::dark()` are the two built-in themes. A theme of your own sets each color with `Color::rgb`, `Color::rgba`, `Color::hsl` or `Color::hsla`, so a palette written as hue, saturation and lightness goes in as it is.

### Spacing tokens

`SpaceToken::SMALL`, `MEDIUM`, and `LARGE` are 4, 8, and 12 logical pixels in both built-in themes. Use them for `padding`, `margin`, or `gap` to give the app a consistent spacing scale. Fixed values still work. Use `Spacing::xy` when the horizontal and vertical values differ:

```rust
let form = column()
    .padding(SpaceToken::LARGE)
    .gap(SpaceToken::MEDIUM)
    .margin(SpaceToken::SMALL)
    .child(button("Save").padding_xy(Spacing::xy(SpaceToken::LARGE, px(6.0))));

let mut compact = Theme::light();
compact.space.insert(SpaceToken::LARGE.0, 8.0);
compact.space.insert(SpaceToken::MEDIUM.0, 4.0);
```

Pass `compact` to `App::set_theme` or return it from a theme binding. The form's padding and gap get smaller, as does the button's horizontal padding. Its fixed vertical padding stays at 6 logical pixels. A custom spacing token uses zero until the app installs a theme that defines it.

### Switching the theme

`run_with` gives you the `App` once before the first frame. Bind the theme to a signal there:

```rust
let dark = RwSignal::new(true);
let toggle = dark.clone();

run_with(
    options,
    move || {
        column()
            .background(ColorToken::SURFACE)
            .child(button("Toggle theme").on_press(move || toggle.update(|d| *d = !*d)))
    },
    move |app| {
        app.bind_theme(move || if dark.get() { Theme::dark() } else { Theme::light() });
    },
)?;
```

### Following the desktop's preference

`App::follow_color_scheme` takes a theme for each side, so an app with a palette of its own follows the desktop's light or dark preference with that palette. Pass both in the configure step of `run_with`:

```rust
let mut light = Theme::light();
light.colors.insert(ColorToken::ACCENT.0, Color::hsl(155.0, 0.63, 0.38));
let mut dark = Theme::dark();
dark.colors.insert(ColorToken::ACCENT.0, Color::hsl(155.0, 0.63, 0.52));
let options = WindowOptions::default();

run_with(
    options,
    || {
        panel()
            .padding(px(12.0))
            .border(2.0)
            .border_color(ColorToken::ACCENT)
            .child(label("Saved"))
    },
    move |app| {
        app.set_color_scheme(ColorScheme::Dark);
        app.follow_color_scheme(light, Color::WHITE, dark, Color::rgb(20, 22, 26));
    },
)?;
```

Following replaces whatever `set_theme` or `bind_theme` installed, since its effect sets the theme on every change of the scheme. A platform that reports nothing keeps the light side, and `app.set_color_scheme(ColorScheme::Dark)` before the follow makes dark the side the app starts on, until the desktop reports a scheme. On Linux the window holds its first frame up to 1 s for the desktop's first answer, then paints on the side it has.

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

Patches apply in a fixed order: base, hovered, invalid, focused, pressed, then disabled. A pressed button that is also hovered therefore shows its pressed color, and a focus ring shows on an invalid field. A patch overrides only the properties it sets, and a state change re-resolves the node's style alone, repainting it when the patch sets paint properties. The `focused` patch applies only while focus last moved by keyboard, so a focus ring follows Tab and not a mouse click.

Patches hold fixed values. For a value that changes with your own state, bind the base property to a closure and let the patches override it while their state is active.

`disabled(true)`, or a closure, takes the node out of hit testing, so its pointer handlers do not run, and applies its `disabled_style` patch.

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

## Transitions

`transition` moves a node's background, border color, text color, corner radius and opacity under a spring whenever their values change, instead of switching them at once. The change can come from a state patch, a bound closure or a theme switch.

```rust
let row_item = panel()
    .padding(px(8.0))
    .corner_radius(6.0)
    .background(Color::TRANSPARENT)
    .hover(|p| p.background(ColorToken::SURFACE_HOVER))
    .transition(Spring::SNAPPY);
```

`Spring::SNAPPY` suits state changes, `Spring::SMOOTH` arrives without overshooting, and `Spring::BOUNCY` swings past its value and back. A `Spring` of your own sets its stiffness, damping and mass. Colors move in linear sRGB with premultiplied alpha, so a fade never passes through a darker or lighter color than its ends, and a background or border that appears or goes away fades in or out. A text color that becomes set or unset switches at once, since an unset text color is the widget's own. A new value that arrives mid-motion continues from where the motion is, at the speed it has, so a hover that ends halfway turns back without a jump. The node's first paint shows its values as they are.

A moving node repaints alone, with no layout. The window keeps drawing frames while anything moves and goes idle once everything has arrived. When the system asks for reduced motion, every new value shows at once. The window reads that setting from the desktop's settings portal on Linux and the `prefers-reduced-motion` media query on the web, following their changes, and from the system's accessibility settings on Windows and macOS, when it starts and whenever it regains the focus. `App::set_reduced_motion` overrides it for your app. Layout properties never move.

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

Labels and inputs read a text style from their ancestors when they mount. `provide_text_style` sets it for everything built below, so call it before building the widgets it should reach:

```rust
provide_text_style(TextStyle { size: 15.0, ..current_text_style() });
```

Individual labels override it with `.text_size(18.0)`. See [Text and input](./text-and-input).
## Stylesheets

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
