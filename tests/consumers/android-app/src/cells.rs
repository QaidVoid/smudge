//! The cells that the pixel check compares: text, every drawing operation
//! with its edge cases, and two scenes made of widgets.

use std::rc::Rc;
use std::sync::Arc;

use smudge::core::brush::{Extend, Gradient};
use smudge::core::image::Image;
use smudge::core::paint::{External, PaintOp};
use smudge::core::path::{FillRule, LineCap, LineJoin};
use smudge::core::style::Edges;
use smudge::core::widget::{PaintCx, Widget};
use smudge::prelude::*;
use smudge::widgets::{checkbox, slider, switch};

use crate::pixels::Surface;

/// The room around the text of a cell, in logical pixels.
const GAP: f32 = 4.0;

const WHITE: Color = Color::WHITE;
const BLUE: Color = Color::rgb(0x2b, 0x5d, 0xcf);
const AMBER: Color = Color::rgb(0xf0, 0xa0, 0x20);
const RED: Color = Color::rgb(200, 30, 40);

/// How much a cell may differ from the CPU renderer.
#[derive(Clone, Copy)]
pub(crate) enum Limit {
    /// The same glyphs at the same places, with almost the same edges.
    Text,
    /// Colors that differ little on average, and are not all grey.
    Emoji,
    /// Shapes, whose edges Android can cover a little differently.
    Shape {
        /// The most that a channel may differ away from edges.
        inside: u8,
        /// How many pixels at edges may differ by more than usual, and by how
        /// much at most.
        stray: (usize, u8),
    },
    /// Shapes with free paths among them. Android covers the edges of those in
    /// its own way, and on the emulator of Android 16 without any softness.
    Path {
        /// The most that a channel may differ away from edges.
        inside: u8,
        /// How many pixels at edges may differ by more than usual, and by how
        /// much at most, where edges are not soft.
        jagged: (usize, u8),
    },
    /// A line that fades to nothing along a gradient. The edges of its faint end
    /// have too little contrast to count as such, and a phone gives them slightly
    /// other shades, which nobody sees.
    ///
    /// The emulator of Android 16 draws free paths without soft edges, so the
    /// faint end differs more there. It also draws a few bright pixels at the
    /// start of the line, where the gradient is clear. A plain view that strokes
    /// the same path with a `LinearGradient` shows them there too.
    Fading,
    /// Shadows, which differ little in every pixel.
    Shadow,
}

const SHAPE: Limit = Limit::Shape {
    inside: 2,
    stray: (0, 0),
};

/// Rounded corners whose edges have too little contrast to count as such.
const FAINT: Limit = Limit::Shape {
    inside: 3,
    stray: (0, 0),
};

/// Corners of clips, fills and lines on parts of a pixel differ in two pixels.
const CORNER: Limit = Limit::Shape {
    inside: 2,
    stray: (2, 60),
};

/// Returns the limit of a free path whose edges may differ this much where they
/// are not soft.
const fn path(pixels: usize, most: u8) -> Limit {
    Limit::Path {
        inside: 2,
        jagged: (pixels, most),
    }
}

/// Lines that cross in colors with too little contrast for an edge.
///
/// The emulator of Android 16 draws free paths without soft edges, and where
/// the contrast is low, that counts as a difference inside. At a density of 420
/// it reaches 44 there, so the line over a fill fails.
const FAINT_PATH: Limit = Limit::Path {
    inside: 24,
    jagged: (500, 110),
};

/// Blurred lines.
const GLOW: Limit = Limit::Path {
    inside: 4,
    jagged: (360, 185),
};

/// Gradients with a hard edge along which the renderers can disagree about
/// whole pixels.
const SEAM: Limit = Limit::Shape {
    inside: 20,
    stray: (64, 255),
};

/// Gradients, which Android computes for each pixel and the CPU renderer reads
/// from a ramp.
const SHADE: Limit = Limit::Path {
    inside: 4,
    jagged: (360, 185),
};

/// Shadows behind other shapes.
const LIST: Limit = Limit::Shape {
    inside: 8,
    stray: (0, 0),
};

/// A clip that is turned. The emulator of Android 16 cuts it without soft edges,
/// also where the contrast is too low for an edge.
const TURNED: Limit = Limit::Path {
    inside: 12,
    jagged: (20, 110),
};

/// One thing to compare, on a white ground.
pub(crate) struct Cell {
    /// What the check calls it in its log.
    pub(crate) name: &'static str,
    /// How far it may be from the CPU renderer.
    pub(crate) limit: Limit,
    /// The size in logical pixels.
    pub(crate) size: (f32, f32),
    /// Makes the element, once for the app and once for the CPU renderer.
    pub(crate) build: Box<dyn Fn() -> AnyElement>,
}

/// The inset of an element whose upper left corner is at this place.
pub(crate) fn at(x: f32, y: f32) -> Edges<Length> {
    Edges {
        left: px(x),
        top: px(y),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

/// Every cell for a surface whose window has this size in logical pixels.
pub(crate) fn cells(surface: Surface, window: (f32, f32)) -> Vec<Cell> {
    let scale = surface.scale;
    let mut cells = texts(scale);
    cells.extend(shapes(scale));
    cells.extend(scopes(scale));
    cells.extend(pictures(scale));
    cells.extend(paths(scale));
    cells.extend(gradients());
    cells.extend(tints(scale));
    cells.extend(filters());
    if surface.blurs {
        cells.extend(blurs());
    }
    for (name, limit, build) in [
        ("the scene list", LIST, list as fn() -> AnyElement),
        ("the scene form", path(45, 220), form),
    ] {
        cells.push(Cell {
            name,
            limit,
            size: window,
            build: Box::new(build),
        });
    }
    cells
}

/// Lines of text, for a surface with this scale.
fn texts(scale: f32) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut text = |name, limit, size, build: Box<dyn Fn() -> Element<Label>>| {
        cells.push(Cell {
            name,
            limit,
            size,
            build: Box::new(move || {
                let place = at(GAP + 0.3, GAP + 0.4);
                panel()
                    .absolute()
                    .inset(place)
                    .child(build().text_color(Color::rgb(20, 20, 24)))
                    .into_any()
            }),
        });
    };
    let wide = (176.0, 40.0);
    let sample = "Hamburg 0123";
    let sized = |size: f32| Box::new(move || label("Hamburg 0123, fi").font_size(size));
    text("10 pixels", Limit::Text, wide, sized(10.0));
    text("14 pixels", Limit::Text, wide, sized(14.0));
    text("19.5 pixels", Limit::Text, wide, sized(19.5));
    let large = move || label("Rags 08").font_size(36.0);
    text("36 pixels", Limit::Text, (176.0, 60.0), Box::new(large));
    let weighted = |weight: u16| Box::new(move || label(sample).font_weight(weight));
    text("weight 300", Limit::Text, wide, weighted(300));
    text("weight 600", Limit::Text, wide, weighted(600));
    text("weight 900", Limit::Text, wide, weighted(900));
    let slanted = move || label(sample).italic(true);
    text("slanted", Limit::Text, wide, Box::new(slanted));
    let mono = move || {
        label(sample)
            .font_family(FontFamily::Monospace)
            .font_weight(700)
    };
    text("monospace, bold", Limit::Text, wide, Box::new(mono));
    let right = || label("שלום 123 עולם").font_size(18.0);
    text("Hebrew, from the right", Limit::Text, wide, Box::new(right));
    let arabic = || label("مرحبا بالعالم").font_size(18.0);
    text(
        "Arabic, from the right",
        Limit::Text,
        wide,
        Box::new(arabic),
    );
    let emoji = |size: f32| Box::new(move || label("😀🍎🚗").font_size(size));
    let devanagari = || label("नमस्ते दुनिया").font_size(18.0);
    text("Devanagari", Limit::Text, wide, Box::new(devanagari));
    let chinese = || label("你好，世界 漢字").font_size(18.0);
    text("Chinese", Limit::Text, wide, Box::new(chinese));
    text("emoji, 20 pixels", Limit::Emoji, wide, emoji(20.0));
    text("emoji, 40 pixels", Limit::Emoji, (176.0, 70.0), emoji(40.0));
    let huge = move || label("g").font_size(600.0 / scale);
    let size = 600.0 / scale;
    text(
        "a glyph of 600 pixels",
        Limit::Text,
        (size, size * 1.4),
        Box::new(huge),
    );
    cells
}

/// Turns the edges of a rectangle inside a cell into one on the surface.
type Place<'a> = dyn Fn(f32, f32, f32, f32) -> Rect + 'a;

/// Returns the operations of a drawing.
type Draw = dyn Fn(&PaintCx<'_>, &Place<'_>) -> Vec<PaintOp>;

/// Draws operations around the upper left corner of its element.
struct Drawing(Box<Draw>);

impl Widget for Drawing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let (x, y) = (cx.rect.x0, cx.rect.y0);
        out.extend((self.0)(cx, &|x0, y0, x1, y1| {
            Rect::new(x + x0, y + y0, x + x1, y + y1)
        }));
    }
}

/// An element over its whole parent that draws rectangles of the parent.
fn drawing(ops: impl Fn(&Place<'_>) -> Vec<PaintOp> + 'static) -> AnyElement {
    Element::new(Drawing(Box::new(move |_, rect| ops(rect))))
        .absolute()
        .inset(at(0.0, 0.0))
        .width(pct(100.0))
        .height(pct(100.0))
        .into_any()
}

fn cell(name: &'static str, limit: Limit, build: impl Fn() -> AnyElement + 'static) -> Cell {
    Cell {
        name,
        limit,
        size: (102.0, 72.0),
        build: Box::new(build),
    }
}

fn fill(rect: Rect, radius: Corners, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius,
        brush: color.into(),
    }
}

const FOUR: Corners = Corners {
    top_left: 2.0,
    top_right: 10.0,
    bottom_right: 20.0,
    bottom_left: 0.0,
};

/// Fills, borders and shadows.
fn shapes(scale: f32) -> Vec<Cell> {
    let one = move |name, limit, op: fn(Rect) -> PaintOp, by: f32| {
        cell(name, limit, move || {
            drawing(move |rect| {
                let whole = |value: f32| ((value * scale).round() + by) / scale;
                let at = rect(0.0, 0.0, 0.0, 0.0);
                vec![op(Rect::new(
                    whole(at.x0 + 14.0),
                    whole(at.y0 + 12.0),
                    whole(at.x0 + 86.0),
                    whole(at.y0 + 56.0),
                ))]
            })
        })
    };
    fn shadow(rect: Rect, radius: f32, blur: f32) -> PaintOp {
        PaintOp::Shadow {
            rect: Rect::new(
                rect.x0 + 14.0,
                rect.y0 + 10.0,
                rect.x1 - 14.0,
                rect.y1 - 10.0,
            ),
            radius,
            blur,
            color: Color::rgba(0, 0, 0, 160),
        }
    }
    fn border(rect: Rect, radius: f32, width: f32) -> PaintOp {
        PaintOp::StrokeRect {
            rect,
            radius: Corners::all(radius),
            width,
            brush: BLUE.into(),
        }
    }
    fn sides(rect: Rect, radius: f32, widths: [f32; 4]) -> PaintOp {
        let [top, right, bottom, left] = widths;
        PaintOp::StrokeSides {
            rect,
            radius: Corners::all(radius),
            widths: Edges {
                top,
                right,
                bottom,
                left,
            },
            brush: BLUE.into(),
        }
    }
    vec![
        one(
            "fill, whole pixels",
            SHAPE,
            |r| fill(r, Corners::ZERO, BLUE),
            0.0,
        ),
        one(
            "fill, parts of pixels",
            CORNER,
            |r| fill(r, Corners::ZERO, BLUE),
            0.4,
        ),
        one(
            "fill, rounded",
            SHAPE,
            |r| fill(r, Corners::all(12.0), BLUE),
            0.0,
        ),
        one(
            "fill, rounded, parts",
            SHAPE,
            |r| fill(r, Corners::all(12.0), BLUE),
            0.4,
        ),
        one("fill, four radii", SHAPE, |r| fill(r, FOUR, BLUE), 0.0),
        one(
            "fill, translucent circle",
            SHAPE,
            |r| {
                let circle = Rect::new(r.x0, r.y0, r.x0 + 44.0, r.y0 + 44.0);
                fill(circle, Corners::all(22.0), Color::rgba(200, 90, 40, 150))
            },
            0.0,
        ),
        one("border, 1", SHAPE, |r| border(r, 8.0, 1.0), 0.0),
        one("border, 3 square", CORNER, |r| border(r, 0.0, 3.0), 0.4),
        one(
            "border, four widths",
            SHAPE,
            |r| sides(r, 14.0, [2.0, 6.0, 4.0, 1.0]),
            0.0,
        ),
        one(
            "border, one side",
            SHAPE,
            |r| sides(r, 0.0, [0.0, 0.0, 3.0, 0.0]),
            0.0,
        ),
        one(
            "border, thick beside round",
            SHAPE,
            |r| sides(r, 20.0, [1.0, 1.0, 1.0, 30.0]),
            0.0,
        ),
        one("shadow, 1", Limit::Shadow, |r| shadow(r, 6.0, 1.0), 0.0),
        one("shadow, 4", Limit::Shadow, |r| shadow(r, 6.0, 4.0), 0.4),
        one("shadow, 12", Limit::Shadow, |r| shadow(r, 6.0, 12.0), 0.0),
        one("shadow, 24", Limit::Shadow, |r| shadow(r, 0.0, 24.0), 0.0),
        one(
            "shadow, circle",
            Limit::Shadow,
            |r| shadow(r, 40.0, 8.0),
            0.3,
        ),
        one("shadow, no blur", SHAPE, |r| shadow(r, 6.0, 0.0), 0.0),
    ]
}

/// Clips, groups and offsets.
fn scopes(scale: f32) -> Vec<Cell> {
    let under = |children: fn() -> Vec<AnyElement>| {
        move |frame: Element<Panel>| frame.children(children()).into_any()
    };
    let whole = move |value: f32| (value * scale).round() / scale;
    let boxed = move |by: f32| {
        let size = |from: f32, to: f32| whole(to) - whole(from) + by / scale;
        panel()
            .absolute()
            .inset(at(whole(14.0), whole(12.0)))
            .width(px(size(14.0, 86.0)))
            .height(px(size(12.0, 56.0)))
    };
    let circle = || {
        vec![drawing(|rect| {
            vec![fill(
                rect(-10.0, -10.0, 52.0, 52.0),
                Corners::all(31.0),
                BLUE,
            )]
        })]
    };
    let over = || {
        vec![
            drawing(|rect| vec![fill(rect(-9.0, -9.0, 99.0, 99.0), Corners::ZERO, RED)]),
            drawing(|rect| vec![fill(rect(-9.0, -9.0, 50.0, 99.0), Corners::ZERO, BLUE)]),
        ]
    };
    let two = || {
        vec![drawing(|rect| {
            vec![
                fill(rect(0.0, 0.0, 48.0, 30.0), Corners::all(6.0), BLUE),
                fill(rect(24.0, 12.0, 72.0, 44.0), Corners::all(6.0), AMBER),
            ]
        })]
    };
    let nested = || {
        vec![
            panel()
                .width(pct(100.0))
                .height(pct(100.0))
                .opacity(0.6)
                .clip(true)
                .corner_radius(9.0)
                .child(drawing(|rect| {
                    vec![
                        fill(rect(-9.0, -9.0, 50.0, 50.0), Corners::ZERO, BLUE),
                        fill(rect(20.0, 9.0, 99.0, 99.0), Corners::ZERO, AMBER),
                    ]
                }))
                .into_any(),
        ]
    };
    let scrolled = move || {
        let offset = Point {
            x: 7.0 / scale,
            y: 11.0 / scale,
        };
        boxed(0.0)
            .clip(true)
            .scroll_offset(offset)
            .child(
                panel()
                    .width(px(300.0))
                    .height(px(300.0))
                    .child(label("scrolled").font_size(14.0).text_color(BLUE))
                    .child(drawing(|rect| {
                        vec![fill(rect(20.0, 24.0, 60.0, 64.0), Corners::all(8.0), AMBER)]
                    })),
            )
            .into_any()
    };
    let clip = move |by: f32, radius: f32| boxed(by).clip(true).corner_radius(radius);
    let (circle, over, two, nested) = (under(circle), under(over), under(two), under(nested));
    vec![
        cell("clip, whole pixels", SHAPE, move || circle(clip(0.0, 0.0))),
        cell("clip, parts of pixels", CORNER, move || {
            circle(clip(0.5, 0.0))
        }),
        cell("clip, rounded", SHAPE, move || circle(clip(0.0, 16.0))),
        cell("clip, parts, one over another", CORNER, move || {
            over(clip(0.5, 0.0))
        }),
        cell("clip, rounded, one over another", SHAPE, move || {
            over(clip(0.0, 16.0))
        }),
        cell("group, half opacity", SHAPE, move || {
            two(boxed(0.0).opacity(0.5))
        }),
        cell("group, inside a clip and with one", SHAPE, move || {
            nested(clip(0.5, 16.0).opacity(0.8))
        }),
        cell("offset by whole pixels", SHAPE, scrolled),
    ]
}

/// A picture with hard and soft steps and a translucent side.
fn picture() -> Image {
    let (width, height) = (64_u32, 48_u32);
    let pixels = (0..width * height).flat_map(|at| {
        let (x, y) = (at % width, at / width);
        let color = if (x / 8 + y / 8) % 2 == 0 {
            [x * 4, y * 5, 160]
        } else {
            [230, 200 - y * 3, x * 3]
        };
        let alpha = if x > 48 { 128 } else { 255 };
        let [red, green, blue] = color.map(|channel| channel.min(255) as u8);
        [red, green, blue, alpha]
    });
    Image::from_straight_rgba(width, height, pixels.collect()).expect("the size fits the pixels")
}

/// Images and content from elsewhere.
fn pictures(scale: f32) -> Vec<Cell> {
    let source = picture();
    let shown =
        move |name, size: (f32, f32), radius: Corners, tint: Option<Color>, opacity: f32| {
            let source = source.clone();
            let limit = if opacity < 1.0 { FAINT } else { SHAPE };
            cell(name, limit, move || {
                let image = source.clone();
                let ops = drawing(move |rect| {
                    let whole = |value: f32| (value * scale).round() / scale;
                    let at = rect(14.0, 12.0, 14.0 + size.0, 12.0 + size.1);
                    vec![PaintOp::Image {
                        rect: Rect::new(whole(at.x0), whole(at.y0), whole(at.x1), whole(at.y1)),
                        radius,
                        image: image.clone(),
                        tint,
                    }]
                });
                let whole = panel().width(pct(100.0)).height(pct(100.0));
                whole.opacity(opacity).child(ops).into_any()
            })
        };
    let own = (64.0 / scale, 48.0 / scale);
    let large = (72.0, 44.0);
    let tint = Some(Color::rgba(30, 120, 60, 200));
    let fallback = picture();
    vec![
        shown("image, own size", own, Corners::ZERO, None, 1.0),
        shown("image, enlarged", large, Corners::ZERO, None, 1.0),
        shown("image, reduced", (15.0, 11.0), Corners::ZERO, None, 1.0),
        shown("image, rounded", large, Corners::all(14.0), None, 1.0),
        shown("image, four radii", large, FOUR, None, 1.0),
        shown("image, tinted", large, Corners::ZERO, tint, 1.0),
        shown("image, half opacity", large, Corners::all(14.0), None, 0.5),
        cell("content from elsewhere", SHAPE, move || {
            let fallback = fallback.clone();
            Element::new(Drawing(Box::new(move |cx, rect| {
                let content = External::new(1, 1, Some(fallback.clone()), None);
                vec![PaintOp::External {
                    rect: rect(14.0, 12.0, 86.0, 56.0),
                    radius: Corners::all(8.0),
                    id: cx.register_external(Rc::new(content)),
                }]
            })))
            .width(pct(100.0))
            .height(pct(100.0))
            .into_any()
        }),
    ]
}

/// Free paths.
fn paths(scale: f32) -> Vec<Cell> {
    fn blob(at: Point) -> Path {
        let point = |x: f32, y: f32| Point {
            x: at.x + x,
            y: at.y + y,
        };
        Path::new()
            .move_to(point(12.0, 40.0))
            .cubic_to(point(10.0, 0.0), point(60.0, 4.0), point(50.0, 30.0))
            .quad_to(point(90.0, 20.0), point(84.0, 56.0))
            .close()
    }
    fn star(at: Point) -> Path {
        let places = [
            (48.0, 6.0),
            (68.0, 62.0),
            (18.0, 26.0),
            (78.0, 26.0),
            (28.0, 62.0),
        ];
        Path::polygon(places.map(|(x, y)| Point {
            x: at.x + x,
            y: at.y + y,
        }))
    }
    let one = |name, limit, paint: fn(Point) -> PathPaint| {
        cell(name, limit, move || {
            drawing(move |rect| {
                let rect = rect(0.0, 0.0, 0.0, 0.0);
                let paint = paint(Point {
                    x: rect.x0,
                    y: rect.y0,
                });
                vec![PaintOp::Path(Arc::new(paint))]
            })
        })
    };
    vec![
        one("path, filled", path(360, 185), |at| {
            PathPaint::filled(blob(at), BLUE)
        }),
        one("path, even and odd", path(540, 200), |at| {
            PathPaint::filled(star(at), BLUE).with_fill_rule(FillRule::EvenOdd)
        }),
        one("path, wound", path(420, 200), |at| {
            PathPaint::filled(star(at), BLUE)
        }),
        one("path, round line", path(720, 225), |at| {
            let stroke = Stroke::new(3.0, BLUE).with_join(LineJoin::Round);
            PathPaint::stroked(blob(at), stroke.with_cap(LineCap::Round))
        }),
        one("path, dashes", path(570, 200), |at| {
            let stroke = Stroke::new(2.0, BLUE).with_dash(Dash::new([6.0, 4.0]));
            PathPaint::stroked(blob(at), stroke)
        }),
        one("path, line over fill", FAINT_PATH, |at| {
            let stroke = Stroke::new(4.0, Color::rgba(200, 30, 40, 128));
            PathPaint::filled(star(at), AMBER).with_stroke(stroke)
        }),
        one("path, blurred line", GLOW, |at| {
            PathPaint::stroked(star(at), Stroke::new(3.0, BLUE).with_blur(4.0))
        }),
        one("path, wide blur over fill", GLOW, |at| {
            let stroke = Stroke::new(8.0, Color::rgba(200, 30, 40, 200)).with_blur(20.0);
            PathPaint::filled(blob(at), AMBER).with_stroke(stroke)
        }),
        cell("path, line over fill on a clip", CORNER, move || {
            let ops = drawing(|rect| {
                let r = rect(-20.0, -20.0, 73.0, 99.0);
                let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)];
                let outline = Path::polygon(corners.map(|(x, y)| Point { x, y }));
                let paint = PathPaint::filled(outline, RED).with_stroke(Stroke::new(8.0, BLUE));
                vec![PaintOp::Path(Arc::new(paint))]
            });
            let whole = |value: f32| (value * scale).round() / scale;
            panel()
                .absolute()
                .inset(at(whole(14.0), whole(12.0)))
                .width(px(whole(86.0) - whole(14.0) + 0.5 / scale))
                .height(px(whole(44.0)))
                .clip(true)
                .child(ops)
                .into_any()
        }),
    ]
}

/// A picture with sharp edges in several colors, part of it translucent.
fn bars() -> AnyElement {
    let bar = |x: f32, color: Color| {
        panel()
            .absolute()
            .inset(at(x, 8.0))
            .width(px(16.0))
            .height(px(40.0))
            .corner_radius(5.0)
            .background(color)
    };
    panel()
        .absolute()
        .inset(at(8.0, 8.0))
        .width(px(80.0))
        .height(px(56.0))
        .child(bar(6.0, RED))
        .child(bar(26.0, AMBER))
        .child(bar(46.0, Color::rgba(43, 93, 207, 140)))
        .into_any()
}

/// The colors of a picture after each filter that changes them.
fn filters() -> Vec<Cell> {
    let one = |name, filter: Filter| {
        cell(name, SHAPE, move || {
            panel()
                .width(px(100.0))
                .height(px(70.0))
                .filter(filter)
                .child(bars())
                .into_any()
        })
    };
    let new = Filter::new;
    vec![
        one("filter, brighter", new().brightness(1.6)),
        one("filter, darker", new().brightness(0.4)),
        one("filter, contrast", new().contrast(1.8)),
        one("filter, saturated", new().saturate(2.5)),
        one("filter, grey", new().grayscale(1.0)),
        one("filter, two", new().contrast(0.5).saturate(0.3)),
    ]
}

/// Blurred pictures, and glass over sharp ones.
fn blurs() -> Vec<Cell> {
    let one = |name, build: fn() -> AnyElement| cell(name, LIST, build);
    fn blurred(deviation: f32) -> AnyElement {
        panel()
            .width(px(100.0))
            .height(px(70.0))
            .filter(Filter::new().blur(deviation))
            .child(bars())
            .into_any()
    }
    fn over(glass: AnyElement) -> AnyElement {
        panel()
            .width(px(102.0))
            .height(px(72.0))
            .child(bars())
            .child(glass)
            .into_any()
    }
    fn glass(filter: Filter) -> Element<Panel> {
        panel()
            .absolute()
            .inset(at(24.0, 20.0))
            .width(px(60.0))
            .height(px(36.0))
            .corner_radius(9.0)
            .background(Color::rgba(255, 255, 255, 70))
            .backdrop_filter(filter)
    }
    vec![
        one("blur, 1", || blurred(1.0)),
        one("blur, 3", || blurred(3.0)),
        one("blur, 9", || blurred(9.0)),
        one("blur in a blur", || {
            panel()
                .width(px(100.0))
                .height(px(70.0))
                .filter(Filter::new().blur(1.5).grayscale(0.7))
                .child(blurred(2.0))
                .into_any()
        }),
        one("blur, turned", || {
            panel()
                .width(px(100.0))
                .height(px(70.0))
                .transform(Transform::new().rotate(20.0).scale(0.8))
                .child(blurred(3.0))
                .into_any()
        }),
        one("glass", || {
            over(glass(Filter::new().blur(4.0).saturate(1.4)).into_any())
        }),
        one("glass over glass", || {
            let upper = glass(Filter::new().blur(3.0)).inset(at(40.0, 32.0));
            let lower = over(glass(Filter::new().blur(4.0)).into_any());
            panel().child(lower).child(upper).into_any()
        }),
        cell("glass, turned", TURNED, || {
            let glass = glass(Filter::new().blur(4.0));
            over(glass.transform(Transform::new().rotate(15.0)).into_any())
        }),
        one("glass in a fading, rounded node", || {
            panel()
                .width(px(100.0))
                .height(px(70.0))
                .corner_radius(16.0)
                .background(AMBER)
                .clip(true)
                .opacity(0.7)
                .child(over(glass(Filter::new().blur(4.0)).into_any()))
                .into_any()
        }),
    ]
}

/// Gradients of every shape as fills, a line and a glow, with their ends and
/// stops in places where the renderers could differ.
fn gradients() -> Vec<Cell> {
    const CLEAR: Color = Color::TRANSPARENT;
    let one = |name, limit, paint: fn(Point, Rect) -> PathPaint| {
        cell(name, limit, move || {
            drawing(move |rect| {
                let r = rect(10.0, 8.0, 80.0, 56.0);
                let start = Point { x: r.x0, y: r.y0 };
                vec![PaintOp::Path(Arc::new(paint(start, r)))]
            })
        })
    };
    fn fill(r: Rect, gradient: Gradient) -> PathPaint {
        let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)];
        let outline = Path::polygon(corners.map(|(x, y)| Point { x, y }));
        PathPaint::filled(outline, gradient)
    }
    fn to(start: Point, x: f32, y: f32) -> Point {
        Point {
            x: start.x + x,
            y: start.y + y,
        }
    }
    fn two(gradient: Gradient) -> Gradient {
        gradient.with_stop(0.0, RED).with_stop(1.0, BLUE)
    }
    fn wave(start: Point) -> (Path, Gradient) {
        let line = Path::new().move_to(to(start, 4.0, 30.0)).cubic_to(
            to(start, 24.0, -14.0),
            to(start, 46.0, 62.0),
            to(start, 66.0, 14.0),
        );
        let trail = Gradient::linear(to(start, 4.0, 0.0), to(start, 66.0, 0.0))
            .with_stop(0.1, CLEAR)
            .with_stop(0.7, RED)
            .with_stop(1.0, BLUE);
        (line, trail)
    }
    vec![
        one("gradient, slanted", SHADE, |start, r| {
            fill(r, two(Gradient::linear(start, to(start, 70.0, 48.0))))
        }),
        one("gradient, to nothing", SHADE, |start, r| {
            let gradient = Gradient::linear(start, to(start, 70.0, 0.0));
            fill(r, gradient.with_stop(0.0, RED).with_stop(1.0, CLEAR))
        }),
        one("gradient, stops at one place", SEAM, |start, r| {
            let gradient = Gradient::linear(start, to(start, 64.0, 0.0))
                .with_stop(0.25, RED)
                .with_stop(0.5, AMBER)
                .with_stop(0.5, BLUE);
            fill(r, gradient.with_stop(0.75, RED))
        }),
        one("gradient, again", SEAM, |start, r| {
            let gradient = Gradient::linear(to(start, 20.0, 0.0), to(start, 42.0, 9.0));
            fill(r, two(gradient).with_extend(Extend::Repeat))
        }),
        one("gradient, back and forth", SHADE, |start, r| {
            let gradient = Gradient::linear(to(start, 20.0, 0.0), to(start, 42.0, 9.0));
            fill(r, two(gradient).with_extend(Extend::Reflect))
        }),
        one("gradient, one stop", SHADE, |start, r| {
            fill(r, Gradient::radial(start, 9.0).with_stop(0.4, BLUE))
        }),
        one("gradient, no stops", SHADE, |start, r| {
            let stroke = Stroke::new(3.0, BLUE);
            fill(r, Gradient::conic(start, 0.0)).with_stroke(stroke)
        }),
        one("gradient, around a point", SHADE, |start, r| {
            fill(r, two(Gradient::radial(to(start, 30.0, 20.0), 34.0)))
        }),
        one("gradient, a disc", SEAM, |start, r| {
            let gradient = Gradient::radial(to(start, 30.0, 20.0), 18.0).with_stop(0.0, RED);
            fill(r, gradient.with_stop(1.0, BLUE).with_stop(1.0, CLEAR))
        }),
        one("gradient, rings", SHADE, |start, r| {
            let gradient = two(Gradient::radial(to(start, 30.0, 20.0), 12.0));
            fill(r, gradient.with_extend(Extend::Reflect))
        }),
        one("gradient, a turn", SEAM, |start, r| {
            fill(r, two(Gradient::conic(to(start, 30.0, 20.0), 0.9)))
        }),
        one("gradient, a turn to nothing", SEAM, |start, r| {
            let gradient = Gradient::conic(to(start, 30.0, 20.0), -2.0);
            fill(r, gradient.with_stop(0.2, CLEAR).with_stop(0.8, BLUE))
        }),
        one("gradient, line", Limit::Fading, |start, _| {
            let (line, trail) = wave(start);
            PathPaint::stroked(line, Stroke::new(5.0, trail).with_cap(LineCap::Round))
        }),
        one("gradient, blurred line", SHADE, |start, _| {
            let (line, trail) = wave(start);
            PathPaint::stroked(line, Stroke::new(5.0, trail).with_blur(9.0))
        }),
    ]
}

/// Text and shadows in a translucent red, whose alpha a renderer can miss where
/// black hides it, and faded lines, where letters that join or have a mark above
/// must not show through each other. The last cell has enough operations for a
/// part that Android keeps.
fn tints(scale: f32) -> Vec<Cell> {
    const LIGHT: Color = Color::rgb(247, 242, 233);
    const DARK: Color = Color::rgb(24, 26, 32);
    let glows = move |name, limit, ground, places: &'static [f32]| {
        cell(name, limit, move || {
            drawing(move |rect| {
                let whole = |value: f32| (value * scale).round() / scale;
                let at = rect(14.0, 12.0, 86.0, 56.0);
                let at = Rect::new(whole(at.x0), whole(at.y0), whole(at.x1), whole(at.y1));
                let glow = |x: &f32| PaintOp::Shadow {
                    rect: rect(x - 8.0, 26.0, x + 8.0, 42.0),
                    radius: 8.0,
                    blur: 16.0,
                    color: Color::rgba(200, 30, 40, 150),
                };
                let ground = fill(at, Corners::ZERO, ground);
                std::iter::once(ground)
                    .chain(places.iter().map(glow))
                    .collect()
            })
        })
    };
    let text = |name, line: &'static str, color, opacity| Cell {
        name,
        limit: Limit::Text,
        size: (176.0, 40.0),
        build: Box::new(move || {
            panel()
                .absolute()
                .inset(at(GAP + 0.3, GAP + 0.4))
                .child(
                    label(line)
                        .font_size(18.0)
                        .text_color(color)
                        .opacity(opacity),
                )
                .into_any()
        }),
    };
    let dark = Color::rgb(20, 20, 24);
    vec![
        text(
            "text, red",
            "Hamburg 0123",
            Color::rgba(200, 30, 40, 150),
            1.0,
        ),
        text("text, faded", "AVA Towel, gyp", dark, 0.5),
        text("text, faded, joined", "مرحبا بالعالم", dark, 0.5),
        text(
            "text, faded, marks",
            "x\u{302} q\u{303} नमस्ते दुनिया",
            dark,
            0.5,
        ),
        glows("shadow, red on light", Limit::Shadow, LIGHT, &[50.0]),
        glows("shadow, red on dark", SHAPE, DARK, &[50.0]),
        glows(
            "shadows, red in a part",
            Limit::Shadow,
            LIGHT,
            &[24.0, 37.0, 50.0, 63.0, 76.0],
        ),
    ]
}

/// A row with a picture, a shadow and two lines of text, the second one with an
/// opacity.
pub(crate) fn card(index: usize, avatar: &Image, opacity: f32) -> Element<Panel> {
    let shadow = Shadow::new(Point { x: 0.0, y: 2.0 }, 6.0, Color::rgba(0, 0, 0, 70));
    row()
        .gap(px(12.0))
        .padding(px(10.0))
        .align_items(Align::Center)
        .background(WHITE)
        .corner_radius(10.0)
        .shadows(Rc::<[Shadow]>::from([shadow]))
        .child(
            image(Some(avatar.clone()))
                .width(px(40.0))
                .height(px(40.0))
                .corner_radius(20.0),
        )
        .child(
            column()
                .gap(px(2.0))
                .child(label(format!("Contact {index}")).font_weight(600))
                .child(label("A message, 12:04").font_size(12.0).opacity(opacity)),
        )
}

/// Returns the picture that every card shows.
pub(crate) fn avatar() -> Image {
    picture()
}

/// A list that ends on a part of a pixel, in the middle of a row.
fn list() -> AnyElement {
    let avatar = avatar();
    let cards = (0..12).map(|index| card(index, &avatar, 0.7).into_any());
    panel()
        .width(pct(100.0))
        .height(px(401.3))
        .clip(true)
        .background(Color::rgb(236, 238, 242))
        .child(column().gap(px(10.0)).padding(px(12.0)).children(cards))
        .into_any()
}

fn form() -> AnyElement {
    column()
        .gap(px(14.0))
        .padding(px(16.0))
        .child(label("Your account").font_size(22.0).font_weight(700))
        .child(text_input(RwSignal::new("Ada Lovelace".to_owned())).width(px(260.0)))
        .child(checkbox("Remember me", RwSignal::new(true)))
        .child(checkbox("Send news", RwSignal::new(false)))
        .child(switch("Dark colors", RwSignal::new(true)))
        .child(slider(RwSignal::new(40.0), 0.0..=100.0, 1.0).width(px(220.0)))
        .child(progress(Some(0.3)).width(px(220.0)))
        .child(
            row()
                .gap(px(10.0))
                .child(button("Save"))
                .child(button("Cancel")),
        )
        .into_any()
}
