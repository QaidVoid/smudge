use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, GlyphRun, PaintOp, Shift};
use smudge_cpu::CpuRenderer;
use smudge_test::drawn::{DrawnRun, drawn_at};
use smudge_text::{FontFamily, FontWeight, TextLayout, TextStyle, TextSystem};

use super::{Atlas, LIMIT, PAGE, Text};
use crate::bitmaps::{Bitmaps, Pixels};
use crate::encode::Encoder;
use crate::wire;

/// A bitmap object of Java, which an old picture can still hold.
struct Bitmap {
    width: usize,
    height: usize,
    color: bool,
    pixels: RefCell<Vec<u8>>,
}

/// Java's side: the bitmaps under their numbers.
#[derive(Default)]
struct Java {
    bitmaps: Vec<Option<Rc<Bitmap>>>,
    /// The memory of every bitmap that was ever made.
    made: usize,
}

/// A picture that can be drawn at any time, with the objects it draws from.
struct Picture {
    size: (u32, u32),
    commands: Vec<i32>,
    floats: Vec<f32>,
    bitmaps: Vec<Option<Rc<Bitmap>>>,
    /// How many bitmaps came or changed with it.
    changes: usize,
    /// The bytes that they brought.
    sent: usize,
}

/// What Java copies from memory that Rust writes through cells.
fn copy<T: Copy>(cells: &[Cell<T>]) -> Vec<T> {
    cells.iter().map(Cell::get).collect()
}

/// What Java copies from a bitmap that the last picture changed.
fn bytes(pixels: Option<&Pixels>) -> Vec<u8> {
    match pixels.expect("the last picture changed the bitmap") {
        Pixels::Own(pixels) => copy(pixels),
        Pixels::Image(image) => image.pixels().to_vec(),
    }
}

impl Java {
    fn fetch(&mut self, encoder: &mut Encoder, size: (u32, u32)) -> Picture {
        let ints = copy(encoder.ints());
        let commands = ints[wire::HEADER..ints[wire::BITMAPS] as usize].to_vec();
        let mut records = &ints[ints[wire::BITMAPS] as usize..ints[wire::INTS] as usize];
        let (mut changes, mut sent) = (0, 0);
        while let [change, number, rest @ ..] = records {
            let place = *number as usize;
            records = rest;
            match *change {
                wire::BITMAP => {
                    if place >= self.bitmaps.len() {
                        self.bitmaps.resize_with(place + 1, || None);
                    }
                    self.bitmaps[place] = Some(Rc::new(Bitmap {
                        width: rest[0] as usize,
                        height: rest[1] as usize,
                        color: rest[2] != 0,
                        pixels: RefCell::new(bytes(encoder.bitmap(*number))),
                    }));
                    sent += bytes(encoder.bitmap(*number)).len();
                    self.made += bytes(encoder.bitmap(*number)).len();
                    records = &rest[3..];
                    changes += 1;
                }
                wire::REFILL => {
                    let bitmap = self.bitmaps[place].as_ref().expect("a bitmap to fill");
                    let mut pixels = bitmap.pixels.borrow_mut();
                    pixels.copy_from_slice(&bytes(encoder.bitmap(*number)));
                    sent += pixels.len();
                    changes += 1;
                }
                wire::FREE => self.bitmaps[place] = None,
                other => panic!("unknown change {other}"),
            }
        }
        Picture {
            size,
            commands,
            floats: copy(encoder.floats()),
            bitmaps: self.bitmaps.clone(),
            changes,
            sent,
        }
    }

    /// The memory of all bitmaps.
    fn copy(&self) -> usize {
        let bitmaps = self.bitmaps.iter().flatten();
        bitmaps.map(|bitmap| bitmap.pixels.borrow().len()).sum()
    }
}

impl Picture {
    /// Draws the glyphs over white with the arithmetic of the CPU renderer.
    fn draw(&self) -> Vec<u8> {
        let mut target = vec![255; (self.size.0 * self.size.1 * 4) as usize];
        self.each(|bitmap, color, x, y, from| {
            let at = (y * self.size.0 as usize + x) * 4;
            let pixels = bitmap.pixels.borrow();
            let alpha = u32::from(color.a);
            let part = |value: u8, by: u32| (u32::from(value) * by + 127) / 255;
            let (sources, cover) = if bitmap.color {
                let pixel = &pixels[from * 4..][..4];
                let colors = [0, 1, 2].map(|channel| part(pixel[channel], alpha) * 255);
                (colors, part(pixel[3], alpha))
            } else {
                let cover = part(pixels[from], alpha);
                let colors = [color.r, color.g, color.b];
                (colors.map(|channel| u32::from(channel) * cover), cover)
            };
            for (target, source) in target[at..][..3].iter_mut().zip(sources) {
                let under = u32::from(*target) * (255 - cover);
                *target = ((source + under + 127) / 255) as u8;
            }
        });
        target
    }

    /// Returns how many glyphs it draws.
    fn glyphs(&self) -> usize {
        let commands = self.commands.chunks(4);
        commands.map(|command| command[3] as usize).sum()
    }

    /// Returns the bytes that its glyphs read.
    fn read(&self) -> Vec<u8> {
        let mut read = Vec::new();
        self.each(|bitmap, _, _, _, from| {
            let depth = if bitmap.color { 4 } else { 1 };
            read.extend(&bitmap.pixels.borrow()[from * depth..][..depth]);
        });
        read
    }

    /// Calls `pixel` for every pixel of every glyph with its place on the
    /// surface and in the bitmap.
    fn each(&self, mut pixel: impl FnMut(&Bitmap, Color, usize, usize, usize)) {
        let (mut ints, mut floats) = (self.commands.as_slice(), self.floats.as_slice());
        while let [command, number, argb, count, rest @ ..] = ints {
            assert_eq!(*command, wire::GLYPHS, "the list has only text");
            let bitmap = self.bitmaps[*number as usize].as_ref();
            let bitmap = bitmap.expect("the picture draws from a bitmap that exists");
            let [a, r, g, b] = argb.to_be_bytes();
            let count = *count as usize;
            assert!(count <= wire::GLYPHS_MOST);
            let (targets, after) = floats.split_at(count * 8);
            let (sources, after) = after.split_at(count * 8);
            for (target, source) in targets.chunks(8).zip(sources.chunks(8)) {
                let whole = |value: f32| {
                    assert_eq!(value.fract(), 0.0);
                    value as usize
                };
                let (width, height) = (whole(target[6] - target[0]), whole(target[7] - target[1]));
                let size = (whole(source[6] - source[0]), whole(source[7] - source[1]));
                assert_eq!((width, height), size, "no glyph is stretched");
                assert!(whole(source[6]) <= bitmap.width && whole(source[7]) <= bitmap.height);
                for y in 0..height {
                    for x in 0..width {
                        let from = (whole(source[1]) + y) * bitmap.width + whole(source[0]) + x;
                        let (x, y) = (whole(target[0]) + x, whole(target[1]) + y);
                        pixel(bitmap, Color::rgba(r, g, b, a), x, y, from);
                    }
                }
            }
            (ints, floats) = (rest, after);
        }
    }
}

fn fonts() {
    let mut system = TextSystem::bundled_only();
    for font in [smudge_test::COLR_FONT, smudge_test::CBDT_FONT] {
        system.register_font(font).expect("the test font registers");
    }
    system.install();
}

fn text(text: &str, style: &TextStyle, x: f32, y: f32, color: Color) -> Vec<DrawnRun> {
    let runs = TextLayout::new(text, style, None).paint_runs();
    drawn_at(runs, Point { x, y }, color)
}

/// Returns `drawn` with the change that `change` makes to its run.
fn changed(mut drawn: DrawnRun, change: impl FnOnce(&mut GlyphRun)) -> DrawnRun {
    change(Arc::make_mut(&mut drawn.run));
    drawn
}

fn sized(size: f32) -> TextStyle {
    TextStyle {
        size,
        ..TextStyle::default()
    }
}

fn list(runs: impl IntoIterator<Item = DrawnRun>) -> DisplayList {
    let mut list = DisplayList::new();
    for run in runs {
        list.push_op(run.op());
    }
    list.finish();
    list
}

/// Runs `with` on a frame that shows `list` on a surface of `size`.
fn frame<R>(
    list: &DisplayList,
    size: (u32, u32),
    clear_color: Color,
    scale: f32,
    with: impl FnOnce(&FrameOutput<'_>) -> R,
) -> R {
    with(&FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        }],
        full: true,
        clear_color,
        scale,
    })
}

/// Encodes `list` and takes the picture over to `java`.
fn shown(
    encoder: &mut Encoder,
    java: &mut Java,
    list: &DisplayList,
    size: (u32, u32),
    scale: f32,
) -> Picture {
    frame(list, size, Color::rgba(0, 0, 0, 0), scale, |frame| {
        encoder.encode(frame, None, size);
    });
    java.fetch(encoder, size)
}

/// What the CPU renderer shows for `list` over white.
fn reference(list: &DisplayList, size: (u32, u32), scale: f32) -> Vec<u8> {
    let mut renderer = CpuRenderer::new(size.0, size.1);
    frame(list, size, Color::WHITE, scale, |frame| {
        renderer.render(frame);
    });
    renderer.pixels().to_vec()
}

/// A line of 30 letters whose size belongs to `step` alone.
fn letters(step: usize) -> Vec<DrawnRun> {
    let letters = "ABCDEFGHJKLMNOPRSTUVXYZabdefgh";
    text(
        letters,
        &sized(180.0 + step as f32 / 16.0),
        4.0,
        0.0,
        Color::BLACK,
    )
}

const LINE: (u32, u32) = (4400, 320);

#[test]
fn text_has_the_pixels_of_the_cpu_renderer() {
    fonts();
    let mut runs = Vec::new();
    let sample = "Hamburg 0123 fi, Type.";
    for (row, size) in [9.5, 14.0, 23.0, 40.0].into_iter().enumerate() {
        let y = 4.3 + row as f32 * 30.0;
        runs.extend(text(sample, &sized(size), 5.35, y, Color::rgb(20, 60, 90)));
    }
    let wide = TextStyle {
        family: FontFamily::named("Noto Sans Mono"),
        weight: FontWeight::BOLD,
        ..sized(17.0)
    };
    runs.extend(text(sample, &wide, 5.0, 150.6, Color::rgba(200, 0, 0, 120)));
    let slanted = text(sample, &sized(17.0), 5.0, 180.6, Color::BLACK);
    runs.extend(
        slanted
            .into_iter()
            .map(|run| changed(run, |run| run.skew = 12.0)),
    );
    let emoji = "\u{1F600}\u{2764}\u{2B50}";
    let families = [smudge_test::COLR_FAMILY, smudge_test::CBDT_FAMILY];
    for (column, family) in families.into_iter().enumerate() {
        let style = TextStyle {
            family: FontFamily::named(family),
            ..sized(30.0)
        };
        let x = 5.0 + 160.0 * column as f32;
        runs.extend(text(emoji, &style, x, 210.0, Color::rgba(0, 90, 0, 140)));
        runs.extend(text(emoji, &style, x, 250.0, Color::rgb(90, 0, 0)));
    }
    runs.extend(text("g", &sized(300.0), 330.7, -100.0, Color::BLACK));
    let clipped = text(sample, &sized(14.0), 6.0, 299.0, Color::BLACK);
    let ops = |runs: Vec<DrawnRun>| runs.into_iter().map(DrawnRun::op).collect();
    let (runs, clipped): (Vec<_>, Vec<_>) = (ops(runs), ops(clipped));
    for scale in [1.0, 2.0, 2.625] {
        let mut list = DisplayList::new();
        runs.iter().for_each(|run| list.push_op(run.clone()));
        list.push_clip(Rect::new(8.0, 304.0, 104.0, 312.0));
        list.push_offset(Point {
            x: 1.0 / scale,
            y: -2.0 / scale,
        });
        clipped.iter().for_each(|run| list.push_op(run.clone()));
        list.pop_offset();
        list.pop_clip();
        list.finish();
        let size = (1400, 850);
        let picture = shown(
            &mut Encoder::new(),
            &mut Java::default(),
            &list,
            size,
            scale,
        );
        let (commands, floats) = (&picture.commands, &picture.floats);
        let clip = commands.iter().position(|int| *int == wire::CLIP);
        assert!(clip.is_some(), "the list has a clip");
        let bare = without_clip(&picture);
        assert!(
            bare.draw() == reference(&list, size, scale),
            "at a scale of {scale}, with {} integers and {} floats",
            commands.len(),
            floats.len()
        );
    }
}

/// The picture without its one clip, which cuts its glyphs already.
fn without_clip(picture: &Picture) -> Picture {
    let mut commands = Vec::new();
    let mut floats = Vec::new();
    let (mut ints, mut rest) = (picture.commands.as_slice(), picture.floats.as_slice());
    while let Some((command, after)) = ints.split_first() {
        match *command {
            wire::GLYPHS => {
                commands.extend(&ints[..4]);
                let count = ints[3] as usize * 16;
                floats.extend(&rest[..count]);
                (ints, rest) = (&ints[4..], &rest[count..]);
            }
            wire::CLIP | wire::CLIP_PART => (ints, rest) = (after, &rest[4..]),
            wire::RESTORE => ints = after,
            other => panic!("the list has no command {other}"),
        }
    }
    Picture {
        commands,
        floats,
        bitmaps: picture.bitmaps.clone(),
        ..*picture
    }
}

#[test]
fn every_frame_draws_all_its_text_within_the_limit() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let mut step = 0;
    while java.made < 4 * LIMIT {
        let list = list((step..step + 3).flat_map(letters));
        let picture = shown(&mut encoder, &mut java, &list, LINE, 1.0);
        assert!(java.copy() <= LIMIT, "{} bytes", java.copy());
        assert_eq!(picture.glyphs(), 90);
        if step % 8 == 0 {
            let (drawn, reference) = (picture.draw(), reference(&list, LINE, 1.0));
            let mut both = drawn.iter().zip(&reference);
            let near = both.all(|(drawn, wanted)| drawn.abs_diff(*wanted) <= 1);
            assert!(near, "step {step}");
        }
        step += 1;
    }
}

#[test]
fn text_that_returns_in_any_order_stays_near_the_limit() {
    fonts();
    let limit = 4 * (PAGE * PAGE) as usize;
    let mut atlas = Atlas::new(limit);
    let mut bitmaps = Bitmaps::default();
    let glyphs: Vec<DrawnRun> = (0..900)
        .flat_map(|step| {
            let style = sized(20.0 + step as f32 / 64.0);
            let runs = text("abcdefghij", &style, 0.0, 0.0, Color::BLACK);
            let glyphs = runs[0].glyphs.clone().into_iter();
            glyphs.map(move |glyph| changed(runs[0].clone(), |run| run.glyphs = vec![glyph]))
        })
        .collect();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 400,
        height: 100,
    };
    let (mut random, mut quads) = (7_u32, Vec::new());
    for _ in 0..60 {
        bitmaps.begin();
        atlas.begin(&mut bitmaps, true);
        for _ in 0..150 {
            quads.clear();
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let run = &glyphs[(random >> 8) as usize % glyphs.len()];
            let text = Text {
                run: &run.run,
                origin: run.origin,
                ink: run.color(),
            };
            atlas.draw(&mut bitmaps, text, 1.0, Shift::default(), area, &mut quads);
            assert_eq!(quads.len(), 1);
        }
        atlas.end(&mut bitmaps);
        let bytes = atlas.pages.bytes;
        assert!(bytes <= limit + limit / 4, "{bytes} bytes");
    }
}

#[test]
fn no_later_frame_changes_what_an_earlier_one_shows() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let mut kept: Vec<(Picture, Vec<u8>)> = Vec::new();
    for step in 0..28 {
        let list = list(letters(step));
        let picture = shown(&mut encoder, &mut java, &list, LINE, 1.0);
        for (picture, pixels) in &kept {
            assert!(picture.read() == *pixels, "step {step} changed a picture");
        }
        let pixels = picture.read();
        kept.push((picture, pixels));
        if kept.len() > 2 {
            kept.remove(0);
        }
    }
}

#[test]
fn a_frame_that_needs_more_than_the_limit_is_whole() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let large = list((0..18).flat_map(letters));
    let picture = shown(&mut encoder, &mut java, &large, LINE, 1.0);
    assert!(java.copy() > LIMIT);
    assert!(picture.draw() == reference(&large, LINE, 1.0));
    shown(&mut encoder, &mut java, &large, LINE, 1.0);
    let again = shown(&mut encoder, &mut java, &large, LINE, 1.0);
    assert_eq!(again.changes, 0, "the same frame needs nothing new");
    let small = list(letters(0));
    shown(&mut encoder, &mut java, &small, LINE, 1.0);
    let picture = shown(&mut encoder, &mut java, &small, LINE, 1.0);
    assert!(java.copy() <= LIMIT, "the frame before needed less");
    assert_eq!(picture.changes, 0);
    assert!(picture.draw() == reference(&small, LINE, 1.0));
}

#[test]
fn a_run_of_twenty_thousand_glyphs_draws_all_of_them() {
    fonts();
    let run = text("abcdefghij", &sized(12.0), 0.0, 0.0, Color::BLACK).remove(0);
    let letters = run.glyphs.clone();
    let glyphs = (0..20_000)
        .map(|place| {
            let mut glyph = letters[place % letters.len()];
            glyph.x = 4.0 + (place % 200) as f32 * 9.3;
            glyph.y = 14.0 + (place / 200) as f32 * 15.0;
            glyph
        })
        .collect();
    let run = changed(run, |run| {
        run.glyphs = glyphs;
        run.ink_bounds = Rect::new(0.0, 0.0, 2000.0, 1600.0);
    });
    let list = list([run]);
    let size = (2000, 1600);
    let picture = shown(&mut Encoder::new(), &mut Java::default(), &list, size, 1.0);
    assert_eq!(picture.glyphs(), 20_000);
    assert!(picture.draw() == reference(&list, size, 1.0));
}

#[test]
fn text_that_did_not_change_sends_no_bitmap() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let line = list(letters(0));
    let size = LINE;
    let first = shown(&mut encoder, &mut java, &line, size, 1.0);
    assert!(first.changes > 0);
    shown(&mut encoder, &mut java, &line, size, 1.0);
    let second = shown(&mut encoder, &mut java, &line, size, 1.0);
    assert_eq!(second.changes, 0);
    assert!(second.draw() == first.draw());
}

/// A list of rows of emoji that all differ, of which `top` is the first that
/// shows.
fn rows(top: usize) -> (DisplayList, (u32, u32)) {
    let mut list = DisplayList::new();
    for row in 0..11 {
        for column in 0..14 {
            let step = (top + row) * 14 + column;
            let style = TextStyle {
                family: FontFamily::named(smudge_test::COLR_FAMILY),
                ..sized(80.0 + step as f32 / 32.0)
            };
            let (x, y) = (column as f32 * 120.0, row as f32 * 120.0);
            for run in text("\u{1F600}", &style, x, y, Color::BLACK) {
                list.push_op(run.op());
            }
        }
    }
    list.finish();
    (list, (1700, 1400))
}

#[test]
fn scrolling_up_sends_as_little_as_scrolling_down() {
    fonts();
    let sent = |tops: &mut dyn Iterator<Item = usize>| {
        let mut encoder = Encoder::new();
        let mut java = Java::default();
        let mut sent = Vec::new();
        for top in tops {
            let (list, size) = rows(top);
            sent.push(shown(&mut encoder, &mut java, &list, size, 1.0).sent);
        }
        sent[1..].iter().sum::<usize>()
    };
    let down = sent(&mut (0..14));
    let up = sent(&mut (0..14).rev());
    assert!(up <= down + down / 4, "{up} bytes up, {down} bytes down");
}

#[test]
fn a_few_new_glyphs_send_little() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let mut runs = Vec::new();
    for step in 0..40 {
        let style = sized(16.0 + step as f32 / 8.0);
        runs.extend(text(
            "g",
            &style,
            4.0 + 30.0 * step as f32,
            0.0,
            Color::BLACK,
        ));
        let list = list(runs.clone());
        let picture = shown(&mut encoder, &mut java, &list, (1300, 60), 1.0);
        assert!(picture.sent <= 64 << 10, "{} bytes", picture.sent);
        assert!(
            picture.draw() == reference(&list, (1300, 60), 1.0),
            "step {step}"
        );
    }
}

#[test]
fn glyphs_outside_every_clip_take_no_memory() {
    fonts();
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 40.0, 300.0));
    for step in 0..18 {
        for run in letters(step) {
            list.push_op(run.op());
        }
    }
    list.pop_clip();
    list.finish();
    let mut java = Java::default();
    let mut encoder = Encoder::new();
    for _ in 0..2 {
        shown(&mut encoder, &mut java, &list, LINE, 1.0);
        assert!(java.copy() <= 1 << 20, "{} bytes", java.copy());
    }
}

#[test]
fn the_first_frame_that_needs_less_frees_the_rest() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let large = list((0..18).flat_map(letters));
    shown(&mut encoder, &mut java, &large, LINE, 1.0);
    assert!(java.copy() > LIMIT);
    shown(&mut encoder, &mut java, &list([]), LINE, 1.0);
    assert!(java.copy() <= LIMIT, "{} bytes", java.copy());
}

#[test]
fn a_page_of_scattered_glyphs_draws_from_each_bitmap_once() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let line = |step: usize, y: f32| {
        let alphabet = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        text(
            alphabet,
            &sized(30.0 + step as f32 / 8.0),
            4.0,
            y,
            Color::BLACK,
        )
    };
    for step in 0..40 {
        shown(&mut encoder, &mut java, &list(line(step, 0.0)), LINE, 1.0);
    }
    let size = (1600, 1500);
    let mut mixed = DisplayList::new();
    for row in 0..24_usize {
        let y = 60.0 * row as f32;
        mixed.push_op(PaintOp::FillRect {
            rect: Rect::new(0.0, y + 58.0, 1600.0, y + 59.0),
            radius: smudge_core::geometry::Corners::ZERO,
            brush: Color::rgb(200, 220, 240).into(),
        });
        let runs: Vec<_> = (0..40).flat_map(|step| line(step, y)).collect();
        for (place, run) in runs.iter().enumerate().skip(row % 3) {
            let Some(glyph) = run.glyphs.get((place * 7 + row) % run.glyphs.len()) else {
                continue;
            };
            let mut glyph = *glyph;
            glyph.x = 38.0 * place as f32;
            let run = changed(run.clone(), |run| run.glyphs = vec![glyph]);
            mixed.push_op(run.op());
        }
    }
    mixed.finish();
    let picture = shown(&mut encoder, &mut java, &mixed, size, 1.0);
    let draws = picture.commands.iter().filter(|int| **int == wire::GLYPHS);
    let bitmaps = java.bitmaps.iter().flatten().count();
    assert!(draws.count() <= bitmaps + 2, "{bitmaps} bitmaps");
}

/// Letters of one size that no other step has, from `y` down.
fn alphabet(step: usize, y: f32) -> Vec<DrawnRun> {
    let letters = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let style = sized(30.0 + step as f32 / 8.0);
    text(letters, &style, 4.0, y, Color::BLACK)
}

#[test]
fn text_beside_a_blinking_caret_sends_one_page_at_most_and_then_none() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    let (mut runs, mut joined) = (Vec::new(), 0);
    for step in 0..24 {
        runs.extend(alphabet(step, 60.0 * step as f32));
        let mut still = |caret: bool| {
            let mut list = list(runs.clone());
            if caret {
                list.push_op(PaintOp::FillRect {
                    rect: Rect::new(2.0, 4.0, 3.0, 40.0),
                    radius: smudge_core::geometry::Corners::ZERO,
                    brush: Color::BLACK.into(),
                });
            }
            list.finish();
            shown(&mut encoder, &mut java, &list, (1600, 1500), 1.0).changes
        };
        assert!(still(true) > 0, "step {step} has new glyphs");
        let first = still(false);
        assert!(first <= 1, "step {step} sent {first} pages");
        joined += first;
        for time in 0..6 {
            assert_eq!(still(time % 2 == 0), 0, "step {step}, frame {time}");
        }
    }
    assert!(joined > 0, "no strips ever became a page");
}

/// Emoji of up to 330 sizes, of which only every `every`th shows.
fn sizes(every: usize) -> (DisplayList, (u32, u32)) {
    let mut list = DisplayList::new();
    for step in (0..330).step_by(every) {
        let style = TextStyle {
            family: FontFamily::named(smudge_test::COLR_FAMILY),
            ..sized(80.0 + step as f32 / 32.0)
        };
        let (x, y) = ((step % 22) as f32 * 120.0, (step / 22) as f32 * 120.0);
        for run in text("\u{1F600}", &style, x, y, Color::BLACK) {
            list.push_op(run.op());
        }
    }
    list.finish();
    (list, (2700, 1900))
}

#[test]
fn a_picture_that_uses_little_of_many_pages_packs_them_once() {
    fonts();
    let mut encoder = Encoder::new();
    let mut java = Java::default();
    for every in [1, 4, 9, 20] {
        let (list, size) = sizes(every);
        let pictures: Vec<_> = (0..5)
            .map(|_| shown(&mut encoder, &mut java, &list, size, 1.0))
            .collect();
        let sent: Vec<_> = pictures.iter().map(|picture| picture.sent).collect();
        assert_eq!(sent[2..], [0; 3], "every {every}: {sent:?}");
        let whole = reference(&list, size, 1.0);
        for picture in &pictures[1..] {
            assert_eq!(picture.glyphs(), 330_usize.div_ceil(every));
            assert!(picture.draw() == whole, "every {every}");
        }
        if every > 1 {
            assert!(java.copy() <= LIMIT, "every {every}: {} bytes", java.copy());
        }
    }
}
