# Custom drawing

<p class="lead">When no widget shows what you have in mind, draw it. A one-off drawing lives in a canvas closure. A drawing that appears in several places, sizes itself or speaks to a screen reader becomes a small type that implements the Widget trait. This page builds a meter both ways and says when each is the better tool.</p>

## Which one to build

Choose a [canvas](/guide/widgets#canvas) when the drawing is local to one view. The closure runs again whenever a signal it reads changes, and the theme and the clock are a method call away. The element around it carries the size, the margin and the press handlers. Choose a Widget when the drawing is a component: it measures itself, names itself to a screen reader, and hands out a constructor the rest of the app calls. The canvas is a function. The widget is a type.

## A one-off meter

The level is a signal and the closure reads it, so a write redraws this canvas and nothing else. A color taken from `painter.theme()` uses the canvas's token scope, and the canvas draws again when that scope changes:

```rust
use smudge::prelude::*;

let level = RwSignal::new(0.6_f32);
let shown = level.clone();
let meter = canvas(move |painter| {
    let size = painter.size();
    let track = Rect::new(0.0, size.height / 2.0 - 6.0, size.width, size.height / 2.0 + 6.0);
    painter.fill_rect(track, Corners::all(3.0), painter.theme().color(ColorToken::BORDER));
    let fill = track.width() * shown.get().clamp(0.0, 1.0);
    painter.fill_rect(
        Rect::new(track.x0, track.y0, track.x0 + fill, track.y1),
        Corners::all(3.0),
        painter.theme().color(ColorToken::ACCENT),
    );
    painter.text(
        &format!("{}%", (shown.get() * 100.0) as u32),
        Point {
            x: 0.0,
            y: track.y1 + 8.0,
        },
        12.0,
        painter.theme().color(ColorToken::TEXT_MUTED),
    );
})
.width(pct(100.0))
.height(px(48.0));
```

The canvas takes no size of its own, so give it an explicit height or let the parent stretch it with `grow`. `.animate(true)` keeps the frames coming for a drawing made from `painter.now()`, and the app asks for none while the canvas is hidden or scrolled out of sight. Under reduced motion an animating canvas draws one frame and stands there.

## A reusable widget

A widget of your own implements `measure`, which returns its content size, `paint`, which appends operations in paint coordinates, and `semantics`, which says what a screen reader reads. The element around it carries the style and the handlers:

```rust
use std::rc::Rc;

use smudge::core::paint::PaintOp;
use smudge::core::semantics::{Role, Semantics};
use smudge::core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget};
use smudge::prelude::*;

#[derive(Clone)]
struct Sparkline {
    samples: Rc<[f32]>,
}

impl Widget for Sparkline {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let width = input.known_width.unwrap_or(match input.available_width {
            AvailableSpace::Definite(width) => width,
            _ => 120.0,
        });
        Some(Size::new(width, 32.0))
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let area = cx.content;
        if self.samples.len() < 2 || area.width() <= 0.0 {
            return;
        }
        let step = area.width() / (self.samples.len() - 1) as f32;
        let top = area.y0 + 2.0;
        let bottom = area.y1 - 2.0;
        let line = Path::polyline(self.samples.iter().enumerate().map(|(index, sample)| Point {
            x: area.x0 + index as f32 * step,
            y: bottom - (bottom - top) * sample.clamp(0.0, 1.0),
        }));
        out.push(PaintOp::Path(std::sync::Arc::new(PathPaint::stroked(
            line,
            Stroke::new(1.5, cx.theme.color(ColorToken::ACCENT)),
        ))));
    }

    fn semantics(&self) -> Option<Semantics> {
        let values = self
            .samples
            .iter()
            .map(|sample| sample.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Some(Semantics {
            label: Some(String::from("Recent values")),
            value: Some(values),
            ..Semantics::new(Role::Image)
        })
    }
}
```

A widget whose `measure` keeps something for `paint` or for its handlers, such as the lines of a text, also implements `set_measured_aside` and `restore_measured`. A window that asks for the size of its content measures the widgets for a size it does not show, and with these two methods what it does show stays as it is.

The constructor binds the samples to the widget and asks for a repaint when they change, not a layout: the samples change nothing about the size `measure` returns. A binding whose write does change the measure returns `Dirty::Layout` instead, and the node is laid out and painted again:

```rust
use std::rc::Rc;

use smudge::core::element::Element;
use smudge::core::tree::Dirty;
use smudge::prelude::*;

struct Samples;

fn sparkline(read: impl Fn() -> Rc<[f32]> + 'static) -> Element<Sparkline> {
    Element::new(Sparkline {
        samples: Rc::from(Vec::new()),
    })
    .bind(Samples, read, |chart, samples| {
        chart.samples = samples;
        Dirty::Paint
    })
}

let samples = RwSignal::new(Rc::from([0.2_f32, 0.5, 0.4, 0.8, 0.65]));
let read = samples.clone();
let chart = sparkline(move || read.get()).height(px(32.0));
```

`measure` has to return the same size for the same input until the node is marked for layout, because the layout keeps its answers. A widget that often returns `Dirty::Layout` for a content of the same size can return `true` from `layout_mark_keeps_size_if_measure_does`. The frame then asks `measure` for the inputs of the last layout again, and only repaints the widget when no answer changed. Leave it `false` when the widget needs a layout for something besides its size, such as scrolling a caret into view.

A write to `samples` reruns the binding, and the next frame repaints exactly this node. To see what a change repaints and what it costs, open [the devtools](/guide/devtools) and read the frames and the reactive panel while the drawing moves.

## Drawing text that moves or changes color

Shaping a text and turning it into glyphs costs more than drawing it. A `GlyphRun` holds the glyphs, their positions relative to an origin and the font, but neither the place nor the brush. `PaintOp::Glyphs` adds those two, so a widget keeps the runs of its text and pushes them again wherever and in whichever color it needs them:

```rust
use std::sync::Arc;

use smudge::core::paint::{GlyphRun, PaintOp};
use smudge::core::widget::{PaintCx, Widget};
use smudge::prelude::*;
use smudge::text::{TextLayout, TextStyle};

struct Caption {
    runs: Vec<Arc<GlyphRun>>,
}

impl Caption {
    fn new(text: &str) -> Caption {
        let layout = TextLayout::new(text, &TextStyle::default(), None);
        Caption {
            runs: layout.paint_runs().into_iter().map(Arc::new).collect(),
        }
    }
}

impl Widget for Caption {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        for run in &self.runs {
            out.push(PaintOp::Glyphs {
                origin: cx.content.origin(),
                brush: cx.theme.color(ColorToken::TEXT).into(),
                run: Arc::clone(run),
            });
        }
    }
}
```

Make the runs again only when the text, the font or the width changes. The labels, the rich text and the inputs of the library do the same, so a color that fades and a row that moves shape nothing.

A `Brush` is a color or a `Gradient`, and `FillRect`, `StrokeRect` and `StrokeSides` have one too. The gradient of an operation lies in the same coordinates as its rectangle or its origin. `cx.text_brush()` returns what the style of the node paints its text with, and `BoxGradient::resolve` fits the gradient of a style to a rectangle.

**Coming from 0.7.** `GlyphRun` had a `color` field, and its glyphs and `ink_bounds` were absolute. Both now count from the origin of the operation. Write `PaintOp::Glyphs { origin, brush: color.into(), run }` where you wrote `PaintOp::Glyphs(run)`, leave the color out of the run, and add the origin where you read a glyph's position. `PaintOp::bounds` returns the ink where it is drawn. `TextLayout::paint_runs()` replaces `TextLayout::glyph_runs_at(origin, color)`.

The `color` of `PaintOp::FillRect`, `PaintOp::StrokeRect` and `PaintOp::StrokeSides` became a `brush` too. Write `brush: color.into()` where you wrote `color`. Where you read an operation, `brush.color()` returns the color, or `None` for a gradient.
