//! Pictures that are blurred or change their colors before they are shown.
//!
//! The blur is in whole numbers and on a grid of cells that is fixed to the
//! surface, so a part of a picture has the same bytes whichever part of the
//! surface is drawn.

use smudge_core::filter::{Boxes, Part, Scope, Scopes};
use smudge_core::geometry::PixelRect;

/// How many bytes of buffers stay for the next frame.
const BUDGET: usize = 16 * 1024 * 1024;

/// The filtered pictures of a frame, and the buffers they are made with.
#[derive(Default)]
pub(crate) struct Filters {
    pub(crate) scopes: Scopes,
    /// How many pixels lie between the corner of the surface and that of the
    /// rectangles of the parts, on both axes.
    pub(crate) margin: u32,
    /// What the frame needs of each scope.
    pub(crate) parts: Vec<Part>,
    /// The filtered pixels of each scope that the frame needs.
    pub(crate) pictures: Vec<Vec<u8>>,
    spare: Vec<Vec<u8>>,
    sums: Vec<u32>,
}

/// The finished pictures as something that is drawn finds them.
#[derive(Copy, Clone)]
pub(crate) struct Pictures<'a> {
    pub(crate) filters: &'a Filters,
    /// How many pixels lie between the corner of the rectangles of the parts and
    /// that of what is drawn, on both axes.
    pub(crate) margin: u32,
}

impl<'a> Pictures<'a> {
    /// Returns the pixels of a scope and the rectangle that they cover.
    pub(crate) fn get(self, scope: usize) -> (&'a [u8], PixelRect) {
        let output = self.filters.parts[scope].output;
        let region = PixelRect {
            x: output.x - self.margin,
            y: output.y - self.margin,
            ..output
        };
        (&self.filters.pictures[scope], region)
    }
}

impl Filters {
    /// Ends a frame. The buffers stay for the next one while the frames filter
    /// and the buffers are not too large.
    pub(crate) fn settle(&mut self, used: bool) {
        self.spare.append(&mut self.pictures);
        let held: usize = self.spare.iter().map(Vec::capacity).sum();
        if !used || held > BUDGET {
            self.spare = Vec::new();
            self.sums = Vec::new();
        }
    }

    /// Returns a buffer of transparent pixels for `rect`.
    pub(crate) fn take(&mut self, rect: PixelRect) -> Vec<u8> {
        let mut pixels = self.spare.pop().unwrap_or_default();
        pixels.clear();
        pixels.resize(rect.area() as usize * 4, 0);
        pixels
    }

    /// Filters `drawn`, the input of the scope `at`, and keeps the result as its
    /// picture.
    pub(crate) fn finish(&mut self, at: usize, mut drawn: Vec<u8>) {
        let Part { output, input } = self.parts[at];
        let mut other = self.spare.pop().unwrap_or_default();
        let (width, height) = (input.width as usize, input.height as usize);
        let scope: &Scope = &self.scopes.all[at];
        let step = scope.boxes.map_or(1, |boxes| boxes.step as usize);
        if let Some(boxes) = scope.boxes {
            if step > 1 {
                shrink(&drawn, width, height, step, &mut other);
                std::mem::swap(&mut drawn, &mut other);
            }
            let cells = (width.div_ceil(step), height.div_ceil(step));
            blur(&mut drawn, &mut other, &mut self.sums, cells, boxes);
        }
        grow(&drawn, input, step, output, &mut self.sums, &mut other);
        if let Some(tint) = scope.tint {
            tint.apply(&mut other);
        }
        self.pictures.push(other);
        self.spare.push(drawn);
    }
}

/// Averages each square of `step` by `step` pixels into one.
fn shrink(from: &[u8], width: usize, height: usize, step: usize, to: &mut Vec<u8>) {
    let count = (step * step) as u32;
    let shift = count.trailing_zeros();
    let cells = width.div_ceil(step);
    to.clear();
    to.resize(cells * height.div_ceil(step) * 4, 0);
    for (top, cells) in to.chunks_exact_mut(cells * 4).enumerate() {
        for (left, cell) in cells.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let mut sum = [count / 2; 4];
            for y in top * step..(top + 1) * step {
                let row = &from[y.min(height - 1) * width * 4..][..width * 4];
                for x in left * step..(left + 1) * step {
                    let pixel = &row[x.min(width - 1) * 4..][..4];
                    for (sum, color) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*color);
                    }
                }
            }
            *cell = sum.map(|sum| (sum >> shift) as u8);
        }
    }
}

/// Blurs `width` by `height` cells. `other` and `sums` are for the work.
///
/// Each axis takes its turn as the columns of a picture that is flipped for it,
/// because whole rows add up faster than the pixels of a row do.
fn blur(
    cells: &mut Vec<u8>,
    other: &mut Vec<u8>,
    sums: &mut Vec<u32>,
    (mut width, mut height): (usize, usize),
    boxes: Boxes,
) {
    let weights = boxes.weights();
    other.clear();
    other.resize(cells.len(), 0);
    for _ in 0..2 {
        let flipped = other.as_chunks_mut::<4>().0;
        for (y, row) in cells.chunks_exact(width * 4).enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                flipped[x * height + y] = *pixel;
            }
        }
        std::mem::swap(cells, other);
        (width, height) = (height, width);
        match &weights {
            Some(weights) => {
                let weights = &weights[..=3 * (boxes.half as usize + 1)];
                blur_at_once(cells, other, sums, width * 4, weights);
                std::mem::swap(cells, other);
            }
            None => {
                for _ in 0..3 {
                    average(cells, other, sums, width * 4, boxes);
                    std::mem::swap(cells, other);
                }
            }
        }
    }
}

/// Averages the columns of cells with `row` bytes in a row, once.
fn average(from: &[u8], to: &mut [u8], sums: &mut Vec<u32>, row: usize, boxes: Boxes) {
    let (half, edge, share) = (boxes.half as usize, boxes.edge, boxes.share());
    let last = from.len() / row - 1;
    let line = |y: usize| &from[y.min(last) * row..][..row];
    sums.clear();
    sums.extend(line(0).iter().map(|color| u32::from(*color) * boxes.half));
    for y in 0..=half {
        for (sum, color) in sums.iter_mut().zip(line(y)) {
            *sum += u32::from(*color);
        }
    }
    for (y, to) in to.chunks_exact_mut(row).enumerate() {
        let next = line(y + half + 1);
        let last = line(y.saturating_sub(half));
        let before = line(y.saturating_sub(half + 1));
        let around = next.iter().zip(last).zip(before);
        for ((to, sum), ((next, last), before)) in to.iter_mut().zip(&mut *sums).zip(around) {
            let next = u32::from(*next);
            let sides = (u32::from(*before) + next) * edge;
            *to = (((*sum * 64 + sides) * share + (1 << 23)) >> 24) as u8;
            *sum = *sum + next - u32::from(*last);
        }
    }
}

/// Blurs the columns of cells with `row` bytes in a row by the sum of the pixels
/// around each one. `weights` are out of 65536, from the pixel itself outward.
fn blur_at_once(from: &[u8], to: &mut [u8], sums: &mut Vec<u32>, row: usize, weights: &[u32]) {
    let last = from.len() / row - 1;
    let line = |y: usize| &from[y.min(last) * row..][..row];
    for (y, to) in to.chunks_exact_mut(row).enumerate() {
        sums.clear();
        sums.resize(row, 1 << 15);
        for (by, weight) in weights.iter().enumerate() {
            let pair = line(y.saturating_sub(by)).iter().zip(line(y + by));
            let weight = if by == 0 { weight / 2 } else { *weight };
            for (sum, (first, second)) in sums.iter_mut().zip(pair) {
                *sum += (u32::from(*first) + u32::from(*second)) * weight;
            }
        }
        for (to, sum) in to.iter_mut().zip(&*sums) {
            *to = (sum >> 16) as u8;
        }
    }
}

/// Puts the pixels of `output` into `to`, from cells of `step` pixels that cover
/// `input`. Between the centers of the cells the colors go over evenly.
fn grow(
    cells: &[u8],
    input: PixelRect,
    step: usize,
    output: PixelRect,
    line: &mut Vec<u32>,
    to: &mut Vec<u8>,
) {
    let width = (input.width as usize).div_ceil(step);
    let height = (input.height as usize).div_ceil(step);
    let (left, top) = ((output.x - input.x) as usize, (output.y - input.y) as usize);
    let row = output.width as usize * 4;
    to.clear();
    if step == 1 {
        for y in top..top + output.height as usize {
            to.extend_from_slice(&cells[(y * width + left) * 4..][..row]);
        }
        return;
    }
    to.resize(row * output.height as usize, 0);
    let double = 2 * step;
    // The two cells around a pixel, and how much of `double` the second one gets.
    let around = |at: usize, count: usize| {
        let place = at * 2 + 1 + step;
        let second = place / double;
        let first = second.saturating_sub(1).min(count - 1);
        (first, second.min(count - 1), (place % double) as u32)
    };
    let shift = (double * double).trailing_zeros();
    line.resize(width * 4, 0);
    for (y, to) in to.chunks_exact_mut(row).enumerate() {
        let (first, second, part) = around(top + y, height);
        let [first, second] = [first, second].map(|y| &cells[y * width * 4..][..width * 4]);
        for ((line, first), second) in line.iter_mut().zip(first).zip(second) {
            *line = u32::from(*first) * (double as u32 - part) + u32::from(*second) * part;
        }
        for (x, to) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (first, second, part) = around(left + x, width);
            let [first, second] = [first, second].map(|cell| &line[cell * 4..][..4]);
            for at in 0..4 {
                let sum = first[at] * (double as u32 - part) + second[at] * part;
                to[at] = ((sum + (1 << (shift - 1))) >> shift) as u8;
            }
        }
    }
}

#[cfg(test)]
#[path = "filters_tests.rs"]
mod tests;
