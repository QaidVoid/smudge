//! A widget that draws what its closure paints: paths, rectangles, images
//! and text, in its own coordinates, still or animated.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::brush::Brush;
use smudge_core::element::{Element, Value};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::paint::PaintOp;
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::style::ComputedText;
use smudge_core::theme::{ColorToken, ColorValue, Theme};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget};
use smudge_text::{TextLayout, TextStyle};

/// Where a canvas draws: the top left of its content box, in paint
/// coordinates, the content box's size, the theme it draws under, and the
/// frame's time.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    /// The top left of the content box.
    origin: Point,
    /// The size of the content box.
    size: Size,
    /// The token scope the canvas draws in.
    theme: Rc<Theme>,
    text: ComputedText,
    /// The seconds on the app's clock the canvas drew at.
    now: f64,
}

/// What a canvas's closure draws with.
///
/// Its coordinates are the canvas's own, in logical pixels, with the origin
/// at the top left of the content box, inside the border and padding, and
/// [`Painter::size`] the size of that box. Each call appends a drawing in
/// order, so a later one draws over an earlier one.
pub struct Painter {
    /// Where the canvas draws.
    place: Place,
    /// The operations drawn so far, in paint coordinates.
    ops: Vec<PaintOp>,
    /// Whether the closure asked for the theme.
    themed: Cell<bool>,
    colored: Cell<bool>,
    shaped: bool,
}

impl Painter {
    /// Returns the size of the canvas's content box, in logical pixels.
    pub fn size(&self) -> Size {
        self.place.size
    }

    /// Returns the seconds on the app's clock this drawing was made at,
    /// counted from the app's start.
    ///
    /// A canvas built with [`CanvasExt::animate`] draws again every frame
    /// with the frame's time, so a drawing made from it moves. Any other
    /// canvas reports the time it last drew at.
    pub fn now(&self) -> f64 {
        self.place.now
    }

    /// Returns the canvas's own token scope. A canvas that reads it draws
    /// again when those tokens change.
    pub fn theme(&self) -> &Theme {
        self.themed.set(true);
        &self.place.theme
    }

    /// Returns the canvas's computed text color, including inherited and
    /// animated color. Reading it redraws the canvas when the color changes.
    ///
    /// # Panics
    ///
    /// In debug builds, painting a drawing that reads this color panics if
    /// its Rust token is missing where it was set. Release builds use magenta.
    pub fn color(&self) -> Color {
        self.colored.set(true);
        self.place.text.color
    }

    /// Returns `rect`, in canvas coordinates, in paint coordinates.
    fn placed(&self, rect: Rect) -> Rect {
        let origin = self.place.origin;
        Rect::new(
            rect.x0 + origin.x,
            rect.y0 + origin.y,
            rect.x1 + origin.x,
            rect.y1 + origin.y,
        )
    }

    /// Draws `paint`: its path filled, stroked, or both.
    pub fn draw(&mut self, paint: PathPaint) {
        let paint = paint.translated(self.place.origin);
        self.ops.push(PaintOp::Path(Arc::new(paint)));
    }

    /// Fills `path` with `brush`, a color or a gradient.
    pub fn fill(&mut self, path: &Path, brush: impl Into<Brush>) {
        self.draw(PathPaint::filled(path.clone(), brush));
    }

    /// Strokes `path` with `stroke`.
    pub fn stroke(&mut self, path: &Path, stroke: Stroke) {
        self.draw(PathPaint::stroked(path.clone(), stroke));
    }

    /// Fills `rect` with `brush`, a color or a gradient, its corners rounded by
    /// `radius`.
    pub fn fill_rect(&mut self, rect: Rect, radius: Corners, brush: impl Into<Brush>) {
        let rect = self.placed(rect);
        let brush = brush.into().translated(self.place.origin);
        self.ops.push(PaintOp::FillRect {
            rect,
            radius,
            brush,
        });
    }

    /// Strokes the inside of `rect` with a line `width` wide in `brush`,
    /// a color or a gradient, its corners rounded by `radius`.
    pub fn stroke_rect(
        &mut self,
        rect: Rect,
        radius: Corners,
        width: f32,
        brush: impl Into<Brush>,
    ) {
        let rect = self.placed(rect);
        let brush = brush.into().translated(self.place.origin);
        self.ops.push(PaintOp::StrokeRect {
            rect,
            radius,
            width,
            brush,
        });
    }

    /// Draws `image` stretched over `rect`, its colors replaced by `tint`
    /// when one is given, with the image's alpha multiplying the tint's.
    pub fn image(&mut self, image: &Image, rect: Rect, tint: Option<Color>) {
        let rect = self.placed(rect);
        self.ops.push(PaintOp::Image {
            rect,
            radius: Corners::ZERO,
            image: image.clone(),
            tint,
        });
    }

    /// Draws `text` on one line in the canvas's font at `size` logical
    /// pixels in `color`, with the top left of its box at `at`, and returns
    /// the box's size.
    ///
    /// # Panics
    ///
    /// Panics when no text system is installed on the thread, as laying text
    /// out anywhere does.
    pub fn text(&mut self, text: &str, at: Point, size: f32, color: Color) -> Size {
        self.shaped = true;
        let style = TextStyle {
            size,
            ..TextStyle::from(&self.place.text)
        };
        self.glyphs(text, at, &style, color)
    }

    /// Draws `text` on one line in `style`'s family, weight, size, line
    /// height and color, with the top left of its box at `at`, and returns
    /// the box's size.
    ///
    /// A color that names a theme token resolves against the canvas's
    /// theme, and the canvas draws again when the theme changes, as after
    /// [`Painter::theme`].
    ///
    /// # Panics
    ///
    /// Panics when no text system is installed on the thread, as laying text
    /// out anywhere does. In debug builds it panics when the theme does not
    /// define the color's token, as [`ColorValue::resolve`] does.
    pub fn text_styled(&mut self, text: &str, at: Point, style: &TextStyle) -> Size {
        if matches!(style.color, ColorValue::Token(_)) {
            self.themed.set(true);
        }
        let color = style.color.resolve(&self.place.theme);
        self.glyphs(text, at, style, color)
    }

    /// Lays `text` out in `style` and draws it in `color` with the top left
    /// of its box at `at`, returning the box's size.
    fn glyphs(&mut self, text: &str, at: Point, style: &TextStyle, color: Color) -> Size {
        let layout = TextLayout::new(text, style, None);
        let origin = Point {
            x: at.x + self.place.origin.x,
            y: at.y + self.place.origin.y,
        };
        self.ops
            .extend(layout.paint_runs().into_iter().map(|run| PaintOp::Glyphs {
                origin,
                brush: color.into(),
                run: Arc::new(run),
            }));
        layout.size()
    }
}

/// The widget [`canvas`] builds.
pub struct Canvas {
    text: ComputedText,
    /// Where the canvas drew last, or `None` before its first paint, which
    /// the closure draws at.
    place: RwSignal<Option<Place>>,
    /// What the closure draws at `place`, run again when `place` or a
    /// signal the closure read changes.
    drawing: Memo<Option<Drawing>>,
    /// What the canvas painted last, which a change from the binding only
    /// repaints when it differs from.
    painted: RefCell<Option<Drawing>>,
    /// Whether the canvas draws again every frame while it shows.
    animate: bool,
}

/// What a canvas's closure drew.
#[derive(Clone, PartialEq)]
struct Drawing {
    /// The operations, in paint coordinates.
    ops: Rc<Vec<PaintOp>>,
    /// Whether the closure asked for the theme, so it draws again when the
    /// theme changes.
    themed: bool,
    colored: bool,
    shaped: bool,
}

/// Runs `draw` at `place` and returns what it drew.
fn record(draw: &dyn Fn(&mut Painter), place: Place) -> Drawing {
    let mut painter = Painter {
        place,
        ops: Vec::new(),
        themed: Cell::new(false),
        colored: Cell::new(false),
        shaped: false,
    };
    draw(&mut painter);
    Drawing {
        ops: Rc::new(painter.ops),
        themed: painter.themed.get(),
        colored: painter.colored.get(),
        shaped: painter.shaped,
    }
}

/// The key of the binding that repaints a canvas when what it read changed.
struct Redraw;

impl Canvas {
    /// Moves the place the closure draws at to `origin` and `size` under
    /// `theme` at `now`, keeping the copy of the theme it holds while that
    /// is the same.
    fn place_at(&self, origin: Point, size: Size, theme: &Theme, now: f64) {
        let kept = self.place.with(|known| {
            known
                .as_ref()
                .filter(|known| *known.theme == *theme)
                .map(|known| Rc::clone(&known.theme))
        });
        let theme = kept.unwrap_or_else(|| Rc::new(theme.clone()));
        self.place.set(Some(Place {
            origin,
            size,
            theme,
            text: self.text.clone(),
            now,
        }));
    }
}

impl Widget for Canvas {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        let metrics = self.text.same_metrics(text);
        self.text.clone_from(text);
        if metrics { Dirty::Paint } else { Dirty::Layout }
    }

    /// Paints nothing outside the canvas's border: what the closure drew
    /// goes inside it.
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

    /// Paints what the closure drew at the canvas's place, clipped to the
    /// box inside its border, moving the place first when the canvas moved,
    /// resized, the theme changed or, while it animates, the frame's time
    /// moved on, which draws it there. Since the closure reads a copy of
    /// the theme, this pass also consults the canvas's own scope to record
    /// that a token change must repaint the canvas.
    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let (origin, size) = (
            cx.content.origin(),
            Size {
                width: cx.content.width(),
                height: cx.content.height(),
            },
        );
        let moved = self.place.with(|known| {
            known.as_ref().is_none_or(|known| {
                known.origin != origin
                    || known.size != size
                    || (self.animate && known.now != cx.now)
            })
        });
        if moved {
            self.place_at(origin, size, cx.theme, cx.now);
        }
        let mut drawing = self.drawing.get();
        let stale = drawing.as_ref().is_some_and(|drawing| {
            self.place.with(|known| {
                known.as_ref().is_some_and(|known| {
                    (drawing.themed && *known.theme != *cx.theme)
                        || (drawing.colored && known.text.color != self.text.color)
                        || (drawing.shaped && !known.text.same_metrics(&self.text))
                })
            })
        });
        if stale {
            self.place_at(origin, size, cx.theme, cx.now);
            drawing = self.drawing.get();
        }
        if let Some(drawing) = &drawing {
            if drawing.colored {
                cx.text();
            }
            out.extend(drawing.ops.iter().cloned());
            if drawing.themed {
                cx.theme.color(ColorToken::TEXT);
            }
        }
        *self.painted.borrow_mut() = drawing;
    }

    /// Keeps the frames coming while the canvas animates and motion runs at
    /// full.
    fn animating(&self, cx: &PaintCx<'_>) -> bool {
        self.animate && !cx.reduced_motion
    }
}

/// The key of the binding that turns a canvas's animation on or off.
struct AnimateKey;

/// The builder methods a [`canvas`] adds to its element.
pub trait CanvasExt: Sized {
    /// Makes the canvas draw again every display refresh while it is
    /// mounted and shows, with [`Painter::now`] the frame's time, so its
    /// drawing can move with the clock.
    ///
    /// A canvas that is hidden, scrolled out of sight or unmounted asks for
    /// no frames. Under reduced motion an animating canvas draws one frame
    /// at the time motion stopped and asks for no more, until motion runs
    /// at full again.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Point};
    /// use smudge_core::path::Path;
    /// use smudge_core::style::px;
    /// use smudge_widgets::{CanvasExt, canvas};
    ///
    /// let pulse = canvas(|painter| {
    ///     let radius = 8.0 + 4.0 * painter.now().sin() as f32;
    ///     painter.fill(&Path::circle(Point { x: 16.0, y: 16.0 }, radius), Color::BLACK);
    /// })
    /// .animate(true)
    /// .width(px(32.0))
    /// .height(px(32.0));
    /// ```
    fn animate(self, on: impl Into<Value<bool>>) -> Self;
}

impl CanvasExt for Element<Canvas> {
    fn animate(self, on: impl Into<Value<bool>>) -> Self {
        self.bind(AnimateKey, on.into(), |canvas, on| {
            if canvas.animate == on {
                return Dirty::Clean;
            }
            canvas.animate = on;
            Dirty::Paint
        })
    }
}

/// Creates a canvas that draws what `draw` paints, in its own coordinates.
///
/// The `draw` callback may read signals and memos but must not write
/// signals, flush, or clean up owners, even indirectly.
///
/// `draw` runs with a [`Painter`] whose origin is the top left of the
/// canvas's content box, and draws again whenever a signal it read
/// changes, the canvas moves or resizes, or the theme, color or font
/// the closure used changes. It also draws every frame while it
/// animates, as [`CanvasExt::animate`] says. What it draws past its
/// box is cut off at the canvas's border. The canvas takes no size of its
/// own, so give it one, or let its parent stretch it.
///
/// ```
/// use smudge_core::geometry::{Color, Point};
/// use smudge_core::path::{Path, Stroke};
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_widgets::canvas;
///
/// let angle = RwSignal::new(0.0_f32);
/// let dial = canvas(move |painter| {
///     let size = painter.size();
///     let center = Point {
///         x: size.width / 2.0,
///         y: size.height / 2.0,
///     };
///     let radius = size.width.min(size.height) / 2.0 - 2.0;
///     painter.stroke(&Path::circle(center, radius), Stroke::new(2.0, Color::BLACK));
///     let tip = Point {
///         x: center.x + radius * angle.get().cos(),
///         y: center.y + radius * angle.get().sin(),
///     };
///     painter.stroke(&Path::line(center, tip), Stroke::new(3.0, Color::BLACK));
/// })
/// .width(px(64.0))
/// .height(px(64.0));
/// ```
#[track_caller]
pub fn canvas(draw: impl Fn(&mut Painter) + 'static) -> Element<Canvas> {
    let place = crate::signal(None::<Place>);
    let known = place.clone();
    // The closure runs only here, so a change of what it read and a move of
    // the canvas each draw once: the binding reads what the memo holds, and
    // paint, which moves the place, reads it again without running it.
    let drawing = Memo::new(move || known.get().map(|place| record(&draw, place)));
    let watched = drawing.clone();
    Element::new(Canvas {
        text: ComputedText::default(),
        place,
        drawing,
        painted: RefCell::new(None),
        animate: false,
    })
    .bind(
        Redraw,
        move || watched.get(),
        |canvas, drawing| {
            let painted = canvas.painted.borrow();
            let same = match (&*painted, &drawing) {
                (Some(painted), Some(drawing)) => Rc::ptr_eq(&painted.ops, &drawing.ops),
                (None, None) => true,
                _ => false,
            };
            if same { Dirty::Clean } else { Dirty::Paint }
        },
    )
}
