//! What a buffer held before never shows, whether the first operation hides
//! all of a damaged rectangle, almost all of it, or nothing.
//!
//! The reference draws the same scene after a transparent fill, which hides
//! nothing, so it always starts from the clear color.

use smudge_core::app::FrameOutput;
use smudge_core::brush::BoxGradient;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::theme::Theme;
use smudge_cpu::{ChannelOrder, CpuRenderer, PixelRenderer, XrgbRenderer};
use smudge_test::gradients::brush;

/// The scales the scenes are drawn at.
const SCALES: [f32; 5] = [1.0, 1.25, 1.5, 1.7, 2.0];

/// A small generator, so every run draws the same scenes.
struct Random(u64);

impl Random {
    /// Returns a number below `end`.
    fn below(&mut self, end: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % end
    }

    /// Returns one of `values`.
    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len() as u32) as usize]
    }

    /// Returns a color of any alpha.
    fn color(&mut self) -> Color {
        let word = self.below(u32::MAX);
        let [red, green, blue, _] = word.to_ne_bytes();
        Color::rgba(red, green, blue, self.pick(&[0, 90, 200, 255]))
    }

    /// Returns a rectangle inside `size`.
    fn area(&mut self, (width, height): (u32, u32)) -> PixelRect {
        let (x, y) = (self.below(width), self.below(height));
        PixelRect {
            x,
            y,
            width: 1 + self.below(width - x),
            height: 1 + self.below(height - y),
        }
    }
}

/// Adds a fill of `rect` with a color or a gradient, of which some have opaque
/// colors only.
fn fill(list: &mut DisplayList, rect: Rect, radius: f32, color: Color) {
    let brush = if color.a == 0 {
        color.into()
    } else if color.a == 255 && color.g.is_multiple_of(3) {
        let gradient = BoxGradient::linear(30.0).with_color(color);
        let gradient = gradient.with_color(Color::rgb(color.b, color.g, color.r));
        gradient.resolve(rect, &Theme::light()).into()
    } else {
        brush(color, rect)
    };
    list.push_op(PaintOp::FillRect {
        rect,
        radius: Corners::all(radius),
        brush,
    });
}

/// Adds a scene whose first fill hides `aim`, nearly hides it, or lies in a
/// scope that keeps it from doing so.
fn scene(list: &mut DisplayList, random: &mut Random, aim: PixelRect, scale: f32) {
    let edge = |random: &mut Random, at: u32| {
        let off = random.pick(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.3, -0.3, 1.0, -1.0]);
        (at as f32 + off) / scale
    };
    let ground = Rect::new(
        edge(random, aim.x),
        edge(random, aim.y),
        edge(random, aim.x + aim.width),
        edge(random, aim.y + aim.height),
    );
    let radius = random.pick(&[0.0, 0.0, 0.0, 0.0, 3.0]);
    let color = Color {
        a: random.pick(&[255, 255, 255, 255, 254, 128]),
        ..random.color()
    };
    let scope = random.below(12);
    match scope {
        0 => list.push_group(0.5),
        1 => list.push_clip(Rect::new(3.0, 3.0, 20.0, 20.0)),
        2 => list.push_rounded_clip(ground, Corners::all(5.0)),
        3 => list.push_offset(Point { x: 2.5, y: -1.0 }),
        4 => list.push_place(Point { x: -3.0, y: 2.0 }),
        _ => {}
    }
    fill(list, ground, radius, color);
    match scope {
        0 => list.pop_group(),
        1 | 2 => list.pop_clip(),
        3 => list.pop_offset(),
        4 => list.pop_place(),
        _ => {}
    }
    let group = random.below(3) == 0;
    if group {
        list.push_group(0.4);
    }
    for _ in 0..random.below(4) {
        let area = random.area((60, 60));
        let (x, y) = (area.x as f32 * 0.7, area.y as f32 * 0.7);
        let rect = Rect::new(x, y, x + area.width as f32, y + area.height as f32);
        let color = random.color();
        fill(list, rect, random.pick(&[0.0, 6.0]), color);
    }
    if group {
        list.pop_group();
    }
}

/// Returns a random scene, the same scene for the reference, its damage and
/// its clear color.
fn frames(
    random: &mut Random,
    size: (u32, u32),
    scale: f32,
) -> (DisplayList, DisplayList, Vec<PixelRect>, Color) {
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    let mut damage = vec![whole];
    if random.below(3) != 0 {
        damage = (0..1 + random.below(4))
            .map(|_| random.area(size))
            .collect();
    }
    let aim = random.pick(&damage);
    let seed = random.0;
    let mut list = DisplayList::new();
    scene(&mut list, random, aim, scale);
    let mut reference = DisplayList::new();
    fill(
        &mut reference,
        Rect::new(0.0, 0.0, 9999.0, 9999.0),
        0.0,
        Color::rgba(0, 0, 0, 0),
    );
    scene(&mut reference, &mut Random(seed), aim, scale);
    (list, reference, damage, random.color())
}

/// Assembles a frame of `list`.
fn output<'a>(
    list: &'a DisplayList,
    externals: &'a ExternalTable,
    damage: &'a [PixelRect],
    clear_color: Color,
    scale: f32,
) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage,
        full: false,
        clear_color,
        scale,
    }
}

#[test]
fn window_buffers_that_take_turns_never_show_what_they_held() {
    let size = (47, 39);
    let externals = ExternalTable::default();
    let mut random = Random(0x9e37_79b9);
    let make = || {
        [
            XrgbRenderer::new(size.0, size.1),
            XrgbRenderer::with_alpha(size.0, size.1),
        ]
    };
    let (mut renderers, mut references) = (make(), make());
    let mut buffers: [Vec<u32>; 4] =
        std::array::from_fn(|_| (0..size.0 * size.1).map(|_| random.below(!0)).collect());
    for round in 0..12_000 {
        let scale = random.pick(&SCALES);
        let (list, reference, damage, clear) = frames(&mut random, size, scale);
        let kind = random.below(2) as usize;
        let buffer = &mut buffers[kind * 2 + round % 2];
        let mut expected = buffer.clone();
        let frame = output(&list, &externals, &damage, clear, scale);
        renderers[kind].render_into(&frame, buffer);
        let frame = output(&reference, &externals, &damage, clear, scale);
        references[kind].render_into(&frame, &mut expected);
        assert!(*buffer == expected, "round {round}: {damage:?} at {scale}");
    }
}

#[test]
fn rows_with_a_stride_never_show_what_they_held() {
    let size = (47, 39);
    let externals = ExternalTable::default();
    let mut random = Random(0x51_7cc1);
    let (mut renderer, mut other) = (PixelRenderer::new(), PixelRenderer::new());
    for round in 0..4_000 {
        let scale = random.pick(&SCALES);
        let (list, reference, damage, clear) = frames(&mut random, size, scale);
        let stride = (size.0 + random.below(9)) * 4;
        let order = random.pick(&[ChannelOrder::Rgba, ChannelOrder::Bgra]);
        let mut pixels: Vec<u8> = (0..stride * size.1)
            .map(|_| random.below(256) as u8)
            .collect();
        let mut expected = pixels.clone();
        renderer
            .render_into(
                &output(&list, &externals, &damage, clear, scale),
                &mut pixels,
                size,
                stride,
                order,
            )
            .expect("the damage lies inside the surface");
        other
            .render_into(
                &output(&reference, &externals, &damage, clear, scale),
                &mut expected,
                size,
                stride,
                order,
            )
            .expect("the damage lies inside the surface");
        assert!(pixels == expected, "round {round}: {damage:?} at {scale}");
    }
}

#[test]
fn bands_never_show_the_frame_before() {
    let size = (1024, 700);
    let externals = ExternalTable::default();
    let mut random = Random(0xabcd_ef01);
    let mut renderer = CpuRenderer::new(size.0, size.1);
    let mut other = CpuRenderer::new(size.0, size.1);
    let mut banded = 0;
    for round in 0..60 {
        let scale = random.pick(&SCALES);
        let (list, reference, damage, clear) = frames(&mut random, size, scale);
        let frame = output(&list, &externals, &damage, clear, scale);
        let workers = renderer.render_with_workers(&frame, 4);
        banded += usize::from(workers > 1);
        other.render_with_workers(&output(&reference, &externals, &damage, clear, scale), 1);
        assert!(
            renderer.pixels() == other.pixels(),
            "round {round}: {damage:?} at {scale} on {workers} threads"
        );
    }
    assert!(banded > 10, "only {banded} frames were drawn in bands");
}
