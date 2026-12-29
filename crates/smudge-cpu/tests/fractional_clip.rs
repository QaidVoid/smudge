//! Clip edges that fall inside a pixel cover that pixel by the fraction of
//! its area inside the clip.
//!
//! At scale factors like 1.25 most clip edges fall between pixels. The
//! renderer blends the partly covered pixel over the backdrop, two edges of
//! one clip multiply in the pixel they share, nested clips multiply, and a
//! scene whose edges all fall on whole pixels draws exactly as a whole-pixel
//! scissor would. Content under a fractional clip must also repaint from
//! partial damage, serially and across parallel bands that cut an edge
//! strip, exactly as a full repaint would.

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_cpu::CpuRenderer;

/// The color every clipped child draws with.
const CHILD: Color = Color::rgb(220, 60, 40);

/// The second child color, for scenes with two children under one clip.
const OTHER: Color = Color::rgb(40, 80, 200);

/// The clear color behind every clip.
const BACKDROP: Color = Color::WHITE;

/// The surface width of the damage scenes, in physical pixels.
const WIDTH: u32 = 1024;

/// The surface height of the damage scenes, in physical pixels.
const HEIGHT: u32 = 640;

/// The whole surface of the damage scenes.
const SURFACE: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: WIDTH,
    height: HEIGHT,
};

/// A color as the surface stores it.
fn solid(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, 255]
}

/// Blends the opaque `source` over the opaque `under` at a `coverage`
/// fraction of the pixel, the way the renderer composites a boundary.
///
/// The coverage rounds to a byte out of 255, the source is scaled by it as
/// premultiplied color, and `under` keeps the part the effective source
/// alpha leaves.
fn covered(source: Color, under: Color, coverage: f32) -> [u8; 4] {
    let alpha = (coverage * 255.0 + 0.5) as u32;
    let effective = (255 * alpha + 127) / 255;
    let mix = |source: u8, under: u8| {
        let scaled = (u32::from(source) * alpha + 127) / 255;
        ((scaled * 255 + u32::from(under) * (255 - effective) + 127) / 255) as u8
    };
    [
        mix(source.r, under.r),
        mix(source.g, under.g),
        mix(source.b, under.b),
        mix(255, under.a),
    ]
}

/// A filled rectangle with square corners.
fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// A full-bleed child of `color` under square clips opened in order.
fn clipped(clips: &[Rect], child: Rect, color: Color) -> DisplayList {
    let mut list = DisplayList::new();
    for rect in clips {
        list.push_clip(*rect);
    }
    list.push_op(fill(child, color));
    for _ in clips {
        list.pop_clip();
    }
    list.finish();
    list
}

/// A full-bleed child under a clip whose bottom edge ends at physical row
/// 2.5 at scale 1.25 and on row 2 at scale 1.
fn half_row() -> DisplayList {
    clipped(
        &[Rect::new(0.0, 0.0, 32.0, 2.0)],
        Rect::new(0.0, 0.0, 32.0, 8.0),
        CHILD,
    )
}

/// A full-bleed child under a clip whose left and bottom edges meet inside
/// the pixel at column 2, row 2 at scale 1.25.
fn corner() -> DisplayList {
    clipped(
        &[Rect::new(2.0, 0.0, 32.0, 2.0)],
        Rect::new(0.0, 0.0, 32.0, 8.0),
        CHILD,
    )
}

/// A full-bleed child under a clip whose edges all lie an eighth of a pixel
/// into their outermost pixels at scale 1.
fn slivers() -> DisplayList {
    clipped(
        &[Rect::new(0.875, 0.875, 4.125, 4.125)],
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CHILD,
    )
}

/// The clip of [`slivers`] with every corner but the top left one rounded.
fn mixed() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_rounded_clip(
        Rect::new(0.875, 0.875, 4.125, 4.125),
        Corners {
            top_left: 0.0,
            ..Corners::all(1.5)
        },
    );
    list.push_op(fill(Rect::new(0.0, 0.0, 8.0, 8.0), CHILD));
    list.pop_clip();
    list.finish();
    list
}

/// A full-bleed child under two clips whose fractional edges fall on the
/// same row.
fn nested() -> DisplayList {
    let rect = Rect::new(0.0, 0.0, 32.0, 2.0);
    clipped(&[rect, rect], Rect::new(0.0, 0.0, 32.0, 8.0), CHILD)
}

/// A full-bleed child under a clip less than two pixels wide, whose two
/// vertical edges fall inside the same column.
fn narrow() -> DisplayList {
    clipped(
        &[Rect::new(1.25, 0.0, 1.5, 2.0)],
        Rect::new(0.0, 0.0, 8.0, 8.0),
        CHILD,
    )
}

/// A rounded clip whose top and bottom straight edges fall inside pixels,
/// with corners far from the middle column the cases read.
fn rounded() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_rounded_clip(Rect::new(0.0, 1.0, 32.0, 6.0), Corners::all(4.0));
    list.push_op(fill(Rect::new(0.0, 0.0, 32.0, 12.0), CHILD));
    list.pop_clip();
    list.finish();
    list
}

/// A whole-pixel clip moved by an offset that lands every edge inside a
/// pixel.
fn offset() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_offset(Point { x: 1.25, y: 2.0 });
    list.push_clip(Rect::new(0.0, 0.0, 8.0, 4.0));
    list.push_op(fill(Rect::new(-4.0, -4.0, 16.0, 12.0), CHILD));
    list.pop_clip();
    list.pop_offset();
    list.finish();
    list
}

/// Two children under one clip, the second over the first, both bleeding
/// past its fractional bottom edge.
fn overlap() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 32.0, 2.0));
    list.push_op(fill(Rect::new(0.0, 0.0, 16.0, 4.0), CHILD));
    list.push_op(fill(Rect::new(8.0, 0.0, 32.0, 4.0), OTHER));
    list.pop_clip();
    list.finish();
    list
}

/// Renders `list` once on a surface of `width` by `height` physical pixels
/// at `scale`, and asserts every pixel of `pixels`, named by `label`.
fn check(
    label: &str,
    list: &DisplayList,
    scale: f32,
    (width, height): (u32, u32),
    pixels: &[(u32, u32, [u8; 4])],
) {
    let mut renderer = CpuRenderer::new(width, height);
    let whole = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    renderer.render(&FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage: &[whole],
        full: true,
        clear_color: BACKDROP,
        scale,
    });
    for (x, y, expected) in pixels {
        let at = (*y * width + *x) as usize * 4;
        let pixel: [u8; 4] = renderer.pixels()[at..at + 4]
            .try_into()
            .expect("a pixel is four bytes");
        assert_eq!(pixel, *expected, "{label} at ({x}, {y})");
    }
}

#[test]
fn partly_covered_pixels_show_the_documented_blend() {
    check(
        "a fractional bottom edge",
        &half_row(),
        1.25,
        (40, 8),
        &[
            (20, 0, solid(CHILD)),
            (20, 2, covered(CHILD, BACKDROP, 0.5)),
            (20, 3, solid(BACKDROP)),
            (39, 2, covered(CHILD, BACKDROP, 0.5)),
        ],
    );
    check(
        "two edges of one clip",
        &corner(),
        1.25,
        (40, 8),
        &[
            (3, 1, solid(CHILD)),
            (2, 1, covered(CHILD, BACKDROP, 0.5)),
            (3, 2, covered(CHILD, BACKDROP, 0.5)),
            (2, 2, covered(CHILD, BACKDROP, 0.25)),
            (1, 1, solid(BACKDROP)),
            (2, 3, solid(BACKDROP)),
        ],
    );
    let sliver = covered(CHILD, BACKDROP, 1.0 / 64.0);
    check(
        "edges that barely reach their corner pixels",
        &slivers(),
        1.0,
        (8, 8),
        &[
            (0, 0, sliver),
            (4, 0, sliver),
            (0, 4, sliver),
            (4, 4, sliver),
            (2, 0, covered(CHILD, BACKDROP, 0.125)),
            (2, 2, solid(CHILD)),
        ],
    );
    check(
        "a square corner beside rounded ones",
        &mixed(),
        1.0,
        (8, 8),
        &[
            (0, 0, sliver),
            (4, 0, solid(BACKDROP)),
            (0, 4, solid(BACKDROP)),
            (4, 4, solid(BACKDROP)),
        ],
    );
    check(
        "nested fractional clips",
        &nested(),
        1.25,
        (40, 8),
        &[
            (20, 1, solid(CHILD)),
            (20, 2, covered(CHILD, BACKDROP, 0.25)),
            (20, 3, solid(BACKDROP)),
        ],
    );
    check(
        "a rounded clip's straight edges",
        &rounded(),
        1.25,
        (40, 16),
        &[
            (20, 0, solid(BACKDROP)),
            (20, 1, covered(CHILD, BACKDROP, 0.75)),
            (20, 3, solid(CHILD)),
            (20, 7, covered(CHILD, BACKDROP, 0.5)),
            (20, 8, solid(BACKDROP)),
        ],
    );
    check(
        "a clip narrower than two pixels",
        &narrow(),
        1.25,
        (16, 16),
        &[
            (1, 0, covered(CHILD, BACKDROP, 0.3125)),
            (1, 1, covered(CHILD, BACKDROP, 0.3125)),
            (1, 2, covered(CHILD, BACKDROP, 0.15625)),
            (0, 1, solid(BACKDROP)),
            (2, 1, solid(BACKDROP)),
            (1, 3, solid(BACKDROP)),
        ],
    );
    check(
        "an offset clip",
        &offset(),
        1.25,
        (16, 12),
        &[
            (5, 3, solid(CHILD)),
            (5, 2, covered(CHILD, BACKDROP, 0.5)),
            (5, 7, covered(CHILD, BACKDROP, 0.5)),
            (1, 3, covered(CHILD, BACKDROP, 0.4375)),
            (11, 3, covered(CHILD, BACKDROP, 0.5625)),
            (1, 2, covered(CHILD, BACKDROP, 0.21875)),
            (11, 7, covered(CHILD, BACKDROP, 0.28125)),
            (0, 3, solid(BACKDROP)),
            (12, 3, solid(BACKDROP)),
            (5, 8, solid(BACKDROP)),
        ],
    );
    check(
        "children overlapping inside a clip",
        &overlap(),
        1.25,
        (40, 8),
        &[
            (4, 1, solid(CHILD)),
            (12, 1, solid(OTHER)),
            (24, 1, solid(OTHER)),
            (4, 2, covered(CHILD, BACKDROP, 0.5)),
            (24, 2, covered(OTHER, BACKDROP, 0.5)),
            (12, 2, covered(OTHER, BACKDROP, 0.5)),
        ],
    );
}

#[test]
fn the_same_scene_at_scale_one_draws_whole_pixels_exactly() {
    check(
        "the same scene at scale one",
        &half_row(),
        1.0,
        (40, 8),
        &[
            (20, 1, solid(CHILD)),
            (20, 2, solid(BACKDROP)),
            (20, 3, solid(BACKDROP)),
            (39, 7, solid(BACKDROP)),
        ],
    );
}

/// The logical position of a clip edge that must land on a `physical` row.
fn edge(scale: f32, physical: f32) -> f32 {
    physical / scale
}

/// A full-width damage rectangle.
fn band(y: u32, height: u32) -> PixelRect {
    PixelRect {
        x: 0,
        y,
        width: WIDTH,
        height,
    }
}

/// A scene whose clips carry fractional edges across the rows four parallel
/// bands split a full-height damage of the 1024 by 640 surface at.
///
/// At either test scale the straight edges land on physical rows 159.5,
/// 160.5, 479.5 and 480.5, so the partly covered rows touch the band edges
/// at rows 160 and 480 from both sides, one clip is nested inside another
/// over those rows, and children overlap inside a clip. The card's corners
/// straddle rows 160 and 480 too, and the offset clip's rounded edges fall
/// inside pixels. `color` is the full-bleed child of two of the clips and
/// fills a square whose corners barely reach rows 159 and 480, so a change of
/// it reaches every strip a damage rectangle covers.
fn bands_scene(color: Color, scale: f32) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(fill(
        Rect::new(0.0, 0.0, 819.2, 512.0),
        Color::rgb(30, 30, 50),
    ));
    list.push_clip(Rect::new(0.0, 0.0, 819.2, edge(scale, 160.5)));
    list.push_op(fill(Rect::new(0.0, 0.0, 819.2, 512.0), color));
    list.push_op(fill(
        Rect::new(100.0, 20.0, 500.0, 150.0),
        Color::rgba(250, 220, 60, 200),
    ));
    list.pop_clip();
    list.push_clip(Rect::new(400.0, 80.0, 819.2, edge(scale, 159.5)));
    list.push_group(0.5);
    list.push_op(fill(
        Rect::new(380.0, 60.0, 819.2, 200.0),
        Color::rgba(40, 80, 200, 180),
    ));
    list.push_op(fill(
        Rect::new(500.0, 100.0, 700.0, 220.0),
        Color::rgba(250, 120, 40, 150),
    ));
    list.pop_group();
    list.pop_clip();
    list.push_rounded_clip(
        Rect::new(60.0, 90.0, 660.0, edge(scale, 505.5)),
        Corners {
            top_left: 40.0,
            top_right: 33.3,
            bottom_right: 40.0,
            bottom_left: 12.5,
        },
    );
    list.push_op(fill(
        Rect::new(0.0, 0.0, 819.2, 512.0),
        Color::rgb(245, 245, 245),
    ));
    list.push_op(fill(
        Rect::new(150.0, edge(scale, 250.5), 500.0, edge(scale, 390.5)),
        Color::rgba(20, 120, 220, 200),
    ));
    list.pop_clip();
    list.push_clip(Rect::new(
        0.0,
        edge(scale, 300.0),
        819.2,
        edge(scale, 479.5),
    ));
    list.push_op(fill(
        Rect::new(0.0, edge(scale, 290.0), 819.2, 512.0),
        color,
    ));
    list.push_clip(Rect::new(
        200.0,
        edge(scale, 350.0),
        700.0,
        edge(scale, 478.5),
    ));
    list.push_op(fill(
        Rect::new(180.0, edge(scale, 340.0), 720.0, 512.0),
        Color::rgba(250, 250, 250, 255),
    ));
    list.pop_clip();
    list.pop_clip();
    list.push_op(fill(
        Rect::new(
            edge(scale, 799.875),
            edge(scale, 159.875),
            edge(scale, 900.125),
            edge(scale, 480.125),
        ),
        color,
    ));
    list.push_offset(Point { x: 3.7, y: -2.2 });
    list.push_rounded_clip(Rect::new(480.0, 380.0, 660.0, 520.0), Corners::all(30.0));
    list.push_op(fill(
        Rect::new(460.0, 360.0, 680.0, 540.0),
        Color::rgba(0, 180, 90, 220),
    ));
    list.pop_clip();
    list.pop_offset();
    list.finish();
    list
}

/// Renders `list` over `damage` with at most `workers` threads at `scale`
/// and returns how many threads drew.
fn render(
    renderer: &mut CpuRenderer,
    list: &DisplayList,
    damage: &[PixelRect],
    workers: usize,
    scale: f32,
) -> usize {
    renderer.render_with_workers(
        &FrameOutput {
            list,
            externals: &ExternalTable::default(),
            damage,
            full: false,
            clear_color: BACKDROP,
            scale,
        },
        workers,
    )
}

/// Changes the children under the clips and repaints `damage` with at most
/// `workers` threads at `scale`. Asserts that every damaged pixel equals a
/// full serial repaint of the new list and every other pixel a full repaint
/// of the old one, and returns how many threads drew the damage.
fn repaint_matches_full(damage: &[PixelRect], workers: usize, scale: f32) -> usize {
    let before = bands_scene(Color::rgb(220, 60, 40), scale);
    let after = bands_scene(Color::rgb(40, 200, 120), scale);
    let mut damaged = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut damaged, &before, &[SURFACE], 1, scale);
    let drew = render(&mut damaged, &after, damage, workers, scale);
    let mut old = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut old, &before, &[SURFACE], 1, scale);
    let mut new = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut new, &after, &[SURFACE], 1, scale);
    let width = WIDTH as usize;
    let differs = (0..width * HEIGHT as usize)
        .map(|index| ((index % width) as u32, (index / width) as u32))
        .find(|&(x, y)| {
            let inside = damage.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&x)
                    && (rect.y..rect.y + rect.height).contains(&y)
            });
            let expected = if inside { &new } else { &old };
            let at = (y as usize * width + x as usize) * 4;
            damaged.pixels()[at..at + 4] != expected.pixels()[at..at + 4]
        });
    assert_eq!(
        differs, None,
        "damage {damage:?} on {workers} workers at scale {scale}"
    );
    drew
}

#[test]
fn damage_over_edge_strips_matches_a_full_repaint() {
    let corner = PixelRect {
        x: 780,
        y: 120,
        width: 220,
        height: 65,
    };
    let strips = [
        band(150, 20),
        band(310, 20),
        band(470, 20),
        corner,
        band(160, 1),
        band(480, 1),
    ];
    for scale in [1.25, 1.5] {
        assert_eq!(
            repaint_matches_full(&strips, 1, scale),
            1,
            "at scale {scale}"
        );
        for rect in strips {
            repaint_matches_full(&[rect], 1, scale);
        }
    }
}

#[test]
fn bands_that_cut_an_edge_strip_match_a_full_repaint() {
    for scale in [1.25, 1.5] {
        assert!(
            repaint_matches_full(&[SURFACE], 4, scale) > 1,
            "the damage is drawn in bands at scale {scale}"
        );
    }
}
