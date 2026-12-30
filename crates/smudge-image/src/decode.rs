#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
use smudge_core::image::Image;

use crate::{Decoded, ImageError, MAX_INPUT_BYTES};

pub(super) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8";
const GIF: &[u8] = b"GIF";
const RIFF: &[u8] = b"RIFF";
const WEBP: &[u8] = b"WEBP";
const ICO: &[u8] = b"\0\0\x01\0";

#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "webp",
    feature = "svg"
))]
pub(super) const MAX_SIDE: u32 = 16_384;

/// The step at which even the longest side has a single pixel.
const MAX_STEP: u8 = 28;

/// The retained pixel budget one load keeps: a still image, or all retained
/// frames of an animation together.
#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "webp",
    feature = "svg"
))]
pub(super) const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

/// Decodes bytes at the source pixel grid, refusing an image the retained
/// pixel budget cannot hold.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    decode_at(bytes, Resolution::Full)
}

/// Decodes bytes, scaling an image over the retained pixel budget down to
/// the largest size that fits and reporting the source size as the image's
/// natural size.
pub(super) fn decode_preview(bytes: &[u8]) -> Result<Decoded, ImageError> {
    decode_at(bytes, Resolution::Preview)
}

/// Decodes bytes `step` steps below the natural size, within the budgets of a
/// preview.
pub(super) fn decode_step(bytes: &[u8], step: u8) -> Result<Decoded, ImageError> {
    decode_at(bytes, Resolution::Step(step))
}

/// The pixels that a pasted image may have. Screenshots of several monitors have more than
/// what a load keeps.
#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
const MAX_PASTED_BYTES: usize = 256 * 1024 * 1024;

/// Decodes an image that another program sent at the source pixel grid.
pub(super) fn decode_pasted(bytes: &[u8]) -> Result<Decoded, ImageError> {
    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    return decode_with_budgets(
        bytes,
        Budgets {
            resolution: Resolution::Full,
            retained: MAX_PASTED_BYTES,
            ..Budgets::default()
        },
    );
    #[cfg(not(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp")))]
    decode_with_budgets(bytes)
}

/// Reads the natural size of an image from the start of its bytes.
pub(super) fn natural_size(bytes: &[u8]) -> Result<Raster, ImageError> {
    if bytes.starts_with(PNG) {
        #[cfg(feature = "png")]
        return png_decoder(bytes, Budgets::default()).map(|(_, size)| size);
    }
    if bytes.starts_with(JPEG) {
        #[cfg(feature = "jpeg")]
        return jpeg_decoder(bytes).map(|(_, size)| size);
    }
    if bytes.starts_with(GIF) {
        #[cfg(feature = "gif")]
        return match *bytes {
            [_, _, _, _, _, _, w0, w1, h0, h1, ..] => Raster::new(
                u16::from_le_bytes([w0, w1]).into(),
                u16::from_le_bytes([h0, h1]).into(),
            ),
            _ => Err(ImageError::Corrupt),
        };
    }
    if bytes.starts_with(RIFF) && bytes.get(8..12) == Some(WEBP) {
        #[cfg(feature = "webp")]
        return image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))
            .map_err(webp_error)
            .and_then(|decoder| {
                let (width, height) = decoder.dimensions();
                Raster::new(width, height)
            });
    }
    if bytes.starts_with(ICO) {
        #[cfg(feature = "ico")]
        return crate::ico::natural_size(bytes);
    }
    Err(ImageError::UnsupportedFormat)
}

fn decode_at(bytes: &[u8], resolution: Resolution) -> Result<Decoded, ImageError> {
    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    {
        decode_with_budgets(
            bytes,
            Budgets {
                resolution,
                ..Budgets::default()
            },
        )
    }
    #[cfg(not(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp")))]
    {
        let _ = resolution;
        decode_with_budgets(bytes)
    }
}

/// Decodes bytes within the raster budgets of the selected resolution.
pub(super) fn decode_with_budgets(
    bytes: &[u8],
    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    budgets: Budgets,
) -> Result<Decoded, ImageError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(PNG) {
        #[cfg(feature = "png")]
        return crate::animation::decode_png(bytes, budgets);
    }
    if bytes.starts_with(JPEG) {
        #[cfg(feature = "jpeg")]
        return decode_jpeg(bytes, budgets).map(Decoded::from);
    }
    if bytes.starts_with(GIF) {
        #[cfg(feature = "gif")]
        return crate::animation::decode_gif(bytes, budgets);
    }
    if bytes.starts_with(RIFF) && bytes.get(8..12) == Some(WEBP) {
        #[cfg(feature = "webp")]
        return decode_webp(bytes, budgets);
    }
    if bytes.starts_with(ICO) {
        #[cfg(feature = "ico")]
        return crate::ico::decode(bytes, budgets).map(Decoded::from);
    }
    Err(ImageError::UnsupportedFormat)
}

/// The memory budgets a decode runs within. The retained budget bounds what
/// the load keeps, while the decode budgets bound transient allocation. The
/// decode budgets are not an aggregate peak-memory guarantee: codec scratch
/// and animation composition can hold more than one buffer at a time.
#[derive(Clone, Copy, Debug)]
#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
pub(super) struct Budgets {
    /// Whether the decode keeps the source pixel grid or scales an image
    /// over the retained budget down to the largest size that fits.
    pub(super) resolution: Resolution,
    /// The RGBA bytes a load keeps, for one still or across an animation's
    /// retained frames.
    pub(super) retained: usize,
    /// The source RGBA-equivalent bytes a full-frame decode may allocate
    /// before the result is scaled down.
    pub(super) full: usize,
    /// The source RGBA-equivalent bytes an animation may composite in total.
    #[cfg(any(feature = "png", feature = "gif", feature = "webp"))]
    pub(super) animation: usize,
}

#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
impl Default for Budgets {
    fn default() -> Self {
        Self {
            resolution: Resolution::Preview,
            retained: MAX_RGBA_BYTES,
            full: 256 * 1024 * 1024,
            #[cfg(any(feature = "png", feature = "gif", feature = "webp"))]
            animation: 1024 * 1024 * 1024,
        }
    }
}

/// Whether a decode keeps the source pixel grid or scales it to fit the
/// retained pixel budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Resolution {
    /// Keep the source dimensions and refuse an image the retained budget
    /// cannot hold.
    Full,
    /// Scale the image to the largest size that fits the retained budget.
    Preview,
    /// Scale the image to this step below its natural size, or to the largest
    /// size that fits the retained budget if that is smaller.
    Step(u8),
}

/// A raster of pixels a decode validates, allocates against, and scales to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Raster {
    width: u32,
    height: u32,
}

impl Raster {
    /// Checks a raster against the loader's side limits.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Corrupt`] for a zero side and
    /// [`ImageError::TooLarge`] for a side over [`MAX_SIDE`].
    #[cfg(any(
        feature = "png",
        feature = "jpeg",
        feature = "gif",
        feature = "webp",
        feature = "svg"
    ))]
    pub(super) fn new(width: u32, height: u32) -> Result<Raster, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::Corrupt);
        }
        if width > MAX_SIDE || height > MAX_SIDE {
            return Err(ImageError::TooLarge);
        }
        Ok(Raster { width, height })
    }

    /// The raster's width and height in pixels.
    pub(super) fn sides(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The raster's width in pixels.
    #[cfg(any(feature = "png", feature = "svg"))]
    pub(super) fn width(&self) -> u32 {
        self.width
    }

    /// The raster's height in pixels.
    #[cfg(any(feature = "png", feature = "svg"))]
    pub(super) fn height(&self) -> u32 {
        self.height
    }

    /// The raster's RGBA8 byte length.
    #[cfg(any(
        feature = "png",
        feature = "jpeg",
        feature = "gif",
        feature = "webp",
        feature = "svg"
    ))]
    pub(super) fn len(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Checks the raster against the full-frame decode budget, returning its
    /// byte length.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::TooLarge`] when the raster exceeds the budget's
    /// full-frame limit.
    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    pub(super) fn full(&self, budgets: Budgets) -> Result<usize, ImageError> {
        if self.len() > budgets.full {
            return Err(ImageError::TooLarge);
        }
        Ok(self.len())
    }

    /// The raster that is `step` steps smaller than this one. Two steps halve
    /// its sides, and no side has less than one pixel.
    pub(super) fn step(&self, step: u8) -> Raster {
        let halved = 0.5_f64.powi(i32::from(step / 2));
        let odd = [1.0, std::f64::consts::FRAC_1_SQRT_2][usize::from(step % 2)];
        let side = |side: u32| ((f64::from(side) * halved * odd).round() as u32).max(1);
        Raster {
            width: side(self.width),
            height: side(self.height),
        }
    }

    /// The last step whose raster still has a pixel for each of the `width`
    /// by `height` pixels it is drawn over, as far as this one has them.
    pub(super) fn step_for(&self, width: u32, height: u32) -> u8 {
        let (width, height) = (width.min(self.width), height.min(self.height));
        let covers = |step: &u8| {
            let raster = self.step(*step);
            raster.width >= width && raster.height >= height
        };
        (1..=MAX_STEP).take_while(covers).last().unwrap_or(0)
    }

    /// The largest raster of the same aspect whose pixels fit `allowed`
    /// bytes, never enlarged and at least one pixel on each side.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::TooLarge`] when `allowed` holds fewer than one
    /// pixel.
    #[cfg(any(
        feature = "png",
        feature = "jpeg",
        feature = "gif",
        feature = "webp",
        feature = "svg"
    ))]
    pub(super) fn fit(&self, allowed: usize) -> Result<Raster, ImageError> {
        if allowed < 4 {
            return Err(ImageError::TooLarge);
        }
        let pixels = allowed as u64 / 4;
        let source = u64::from(self.width) * u64::from(self.height);
        if source <= pixels {
            return Ok(*self);
        }
        let scale = (pixels as f64 / source as f64).sqrt();
        let mut width = ((f64::from(self.width) * scale) as u64).max(1);
        let mut height = ((f64::from(self.height) * scale) as u64).max(1);
        while width * height > pixels {
            if width > 1 && (width >= height || height == 1) {
                width -= 1;
            } else if height > 1 {
                height -= 1;
            } else {
                break;
            }
        }
        Raster::new(
            u32::try_from(width).map_err(|_| ImageError::TooLarge)?,
            u32::try_from(height).map_err(|_| ImageError::TooLarge)?,
        )
    }

    /// Builds an image on `target`'s pixel grid from straight-alpha RGBA8
    /// pixels on this raster's grid, reporting this raster's size as the
    /// image's natural size. A matching target copies the source pixels,
    /// while a smaller target reads rows directly from the borrowed canvas.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Corrupt`] when the buffer does not hold the
    /// raster's pixels or the target grid is larger than the source.
    #[cfg(any(feature = "png", feature = "gif"))]
    pub(super) fn straight(&self, target: Raster, canvas: &[u8]) -> Result<Image, ImageError> {
        if target == *self {
            if canvas.len() != self.len() {
                return Err(ImageError::Corrupt);
            }
            let mut pixels = Vec::new();
            pixels
                .try_reserve_exact(canvas.len())
                .map_err(|_| ImageError::TooLarge)?;
            pixels.extend_from_slice(canvas);
            self.straight_owned(target, pixels)
        } else {
            self.scale(target, canvas)
        }
    }

    /// Builds an image on `target`'s pixel grid from owned straight-alpha
    /// RGBA8 pixels on this raster's grid, consuming them without a copy
    /// when `target` is this raster's size.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Corrupt`] when the buffer does not hold the
    /// raster's pixels or the target grid is larger than the source.
    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    pub(super) fn straight_owned(
        &self,
        target: Raster,
        pixels: Vec<u8>,
    ) -> Result<Image, ImageError> {
        if target == *self {
            Image::from_straight_rgba(self.width, self.height, pixels)
                .map_err(|_| ImageError::Corrupt)
        } else {
            self.scale(target, &pixels)
        }
    }

    #[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
    fn scale(&self, target: Raster, canvas: &[u8]) -> Result<Image, ImageError> {
        if canvas.len() != self.len() {
            return Err(ImageError::Corrupt);
        }
        let mut scaler = Scaler::new(*self, target)?;
        for row in canvas.chunks_exact(self.width as usize * 4) {
            scaler.push(row);
        }
        Image::from_premultiplied_rgba(target.width, target.height, scaler.finish()?)
            .map_err(|_| ImageError::Corrupt)
            .map(|image| image.with_natural_size(self.width, self.height))
    }
}

/// Chooses the raster a still image keeps: the source grid at full
/// resolution, and under a preview the largest raster of the same aspect
/// that fits the retained budget.
///
/// # Errors
///
/// Returns [`ImageError::TooLarge`] when a full-resolution image exceeds the
/// retained budget or no raster fits it.
#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
pub(super) fn still_target(source: Raster, budgets: Budgets) -> Result<Raster, ImageError> {
    match budgets.resolution {
        Resolution::Full => {
            if source.len() > budgets.retained {
                return Err(ImageError::TooLarge);
            }
            Ok(source)
        }
        Resolution::Preview => source.fit(budgets.retained),
        Resolution::Step(step) => source.step(step).fit(budgets.retained),
    }
}

/// Scales straight-alpha source rows into a premultiplied target raster,
/// averaging each target pixel over the exact source area it covers in
/// sRGB, so a partly covered source pixel contributes exactly its covered
/// fraction and a transparent neighbor cannot darken an edge.
#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
struct Scaler {
    source: Raster,
    target: Raster,
    /// Per target column, the first and last source column it covers.
    spans: Vec<(u32, u32)>,
    /// The premultiplied target rows, completed in order.
    out: Vec<u8>,
    /// The weighted channel sums of the target row still receiving rows.
    acc: Vec<u64>,
    /// The weighted channel sums of the most recently fed source row.
    line: Vec<u32>,
    /// The next target row to complete.
    row: u32,
    /// The number of source rows already fed.
    fed: u32,
}

/// Returns the channels of a straight-alpha pixel times its alpha.
#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
#[inline]
fn premultiplied(pixel: [u8; 4]) -> [u32; 4] {
    let [red, green, blue, alpha] = pixel.map(u32::from);
    if alpha == 255 {
        return [red, green, blue, alpha];
    }
    let times = |channel: u32| (channel * alpha + 127) / 255;
    [times(red), times(green), times(blue), alpha]
}

#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
#[inline]
fn add(sum: &mut [u32; 4], pixel: [u32; 4], weight: u32) {
    for (total, value) in sum.iter_mut().zip(pixel) {
        *total += weight * value;
    }
}

#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
impl Scaler {
    fn new(source: Raster, target: Raster) -> Result<Scaler, ImageError> {
        if target.width > source.width || target.height > source.height {
            return Err(ImageError::Corrupt);
        }
        let width = target.width as usize;
        let mut spans = Vec::new();
        spans
            .try_reserve_exact(width)
            .map_err(|_| ImageError::TooLarge)?;
        for x in 0..u64::from(target.width) {
            let left = x * u64::from(source.width);
            let right = left + u64::from(source.width);
            let unit = u64::from(target.width);
            spans.push((
                (left / unit) as u32,
                ((right - 1) / unit).min(u64::from(source.width) - 1) as u32,
            ));
        }
        Ok(Scaler {
            source,
            target,
            spans,
            out: buffer(target.len())?,
            acc: vec![0; width * 4],
            line: vec![0; width * 4],
            row: 0,
            fed: 0,
        })
    }

    /// Feeds one straight-alpha row of the source raster's width.
    fn push(&mut self, row: &[u8]) {
        let unit = u64::from(self.target.width);
        let width = u64::from(self.source.width);
        let pixels = row.as_chunks::<4>().0;
        for (x, (first, last)) in self.spans.iter().enumerate() {
            let left = x as u64 * width;
            let right = left + width;
            let weight = |sx: u32| {
                let at = u64::from(sx) * unit;
                right.min(at + unit).saturating_sub(left.max(at)) as u32
            };
            let pixels = &pixels[*first as usize..=*last as usize];
            let mut sum = [0u32; 4];
            if let [_, inner @ .., _] = pixels {
                for pixel in inner {
                    add(&mut sum, premultiplied(*pixel), 1);
                }
                sum = sum.map(|total| total * unit as u32);
                add(
                    &mut sum,
                    premultiplied(pixels[pixels.len() - 1]),
                    weight(*last),
                );
            }
            add(&mut sum, premultiplied(pixels[0]), weight(*first));
            self.line[x * 4..x * 4 + 4].copy_from_slice(&sum);
        }
        self.cover();
    }

    /// Adds the fed row to the target row that covers it, completing that
    /// target row when its coverage ends here and starting the next one
    /// with the straddling part of the row.
    fn cover(&mut self) {
        let unit = u64::from(self.target.height);
        let height = u64::from(self.source.height);
        let sy = u64::from(self.fed);
        self.fed += 1;
        let mut top = u64::from(self.row) * height;
        let mut bottom = top + height;
        let weight = bottom
            .min((sy + 1) * unit)
            .saturating_sub(top.max(sy * unit));
        if weight > 0 {
            self.add(weight);
        }
        if sy == (bottom - 1) / unit {
            self.write();
            self.row += 1;
            top = u64::from(self.row) * height;
            bottom = top + height;
            let straddle = bottom
                .min((sy + 1) * unit)
                .saturating_sub(top.max(sy * unit));
            if straddle > 0 {
                self.add(straddle);
            }
        }
    }

    fn add(&mut self, weight: u64) {
        for (acc, line) in self.acc.iter_mut().zip(&self.line) {
            *acc += weight * u64::from(*line);
        }
    }

    fn write(&mut self) {
        let area = u64::from(self.source.width) * u64::from(self.source.height);
        let round = area / 2;
        let offset = self.row as usize * self.target.width as usize * 4;
        for (target, acc) in self.out[offset..offset + self.line.len()]
            .iter_mut()
            .zip(&self.acc)
        {
            *target = ((acc + round) / area) as u8;
        }
        self.acc.fill(0);
    }

    fn finish(self) -> Result<Vec<u8>, ImageError> {
        if self.row != self.target.height {
            return Err(ImageError::Corrupt);
        }
        Ok(self.out)
    }
}

#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "webp",
    feature = "ico",
    feature = "svg"
))]
pub(super) fn buffer(len: usize) -> Result<Vec<u8>, ImageError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| ImageError::TooLarge)?;
    bytes.resize(len, 0);
    Ok(bytes)
}

#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
pub(super) fn expand(
    mut samples: Vec<u8>,
    channels: usize,
    len: usize,
) -> Result<Vec<u8>, ImageError> {
    if samples.len() != len / 4 * channels {
        return Err(ImageError::Corrupt);
    }
    if channels == 4 {
        return Ok(samples);
    }
    samples
        .try_reserve_exact(len - samples.len())
        .map_err(|_| ImageError::TooLarge)?;
    samples.resize(len, 0);
    for i in (0..len / 4).rev() {
        let start = i * channels;
        let pixel = match &samples[start..start + channels] {
            [gray] => [*gray, *gray, *gray, 255],
            [gray, alpha] => [*gray, *gray, *gray, *alpha],
            [r, g, b] => [*r, *g, *b, 255],
            _ => return Err(ImageError::Corrupt),
        };
        samples[i * 4..i * 4 + 4].copy_from_slice(&pixel);
    }
    Ok(samples)
}

/// Decodes a still PNG for the icon decoder, which hands the loader single
/// embedded images.
#[cfg(feature = "ico")]
pub(super) fn decode_png(bytes: &[u8], budgets: Budgets) -> Result<Image, ImageError> {
    let mut reader = png_reader(bytes, budgets)?;
    png_still(&mut reader, budgets)
}

/// A PNG reader over `bytes` that normalizes samples to 8 bits, after
/// checking the header's size against the loader's side limits, refusing a
/// full-resolution image the retained budget cannot hold, and bounding the
/// decoder's allocations by the decode budget.
#[cfg(feature = "png")]
pub(super) fn png_reader(
    bytes: &[u8],
    budgets: Budgets,
) -> Result<png::Reader<std::io::Cursor<&[u8]>>, ImageError> {
    let (decoder, source) = png_decoder(bytes, budgets)?;
    if budgets.resolution == Resolution::Full && source.len() > budgets.retained {
        return Err(ImageError::TooLarge);
    }
    decoder.read_info().map_err(png_error)
}

#[cfg(feature = "png")]
type PngDecoder<'a> = png::Decoder<std::io::Cursor<&'a [u8]>>;

/// A PNG decoder over `bytes` that has read the header, and the size it tells.
#[cfg(feature = "png")]
fn png_decoder(bytes: &[u8], budgets: Budgets) -> Result<(PngDecoder<'_>, Raster), ImageError> {
    use png::{Decoder, Limits, Transformations};
    let mut decoder = Decoder::new_with_limits(
        std::io::Cursor::new(bytes),
        Limits {
            bytes: budgets.full,
        },
    );
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let header = decoder.read_header_info().map_err(png_error)?;
    let source = Raster::new(header.width, header.height)?;
    Ok((decoder, source))
}

/// Decodes a still PNG from a prepared reader into the raster its
/// resolution keeps, streaming a non-interlaced image row by row so the
/// peak stays at the target raster plus a few rows, and checking the rest
/// of the file afterwards.
#[cfg(feature = "png")]
pub(super) fn png_still(
    reader: &mut png::Reader<std::io::Cursor<&[u8]>>,
    budgets: Budgets,
) -> Result<Image, ImageError> {
    use png::{BitDepth, ColorType};
    let (width, height) = reader.info().size();
    let source = Raster::new(width, height)?;
    let target = still_target(source, budgets)?;
    let (color, depth) = reader.output_color_type();
    if depth != BitDepth::Eight || color == ColorType::Indexed {
        return Err(ImageError::Corrupt);
    }
    if reader.info().interlaced {
        source.full(budgets)?;
        let (frame_width, frame_height, rgba) = png_frame(reader, budgets)?;
        if (frame_width, frame_height) != (width, height) {
            return Err(ImageError::Corrupt);
        }
        reader.finish().map_err(png_error)?;
        return source.straight_owned(target, rgba);
    }
    let channels = color.samples();
    let row_len = width as usize * 4;
    let mut row = Vec::new();
    row.try_reserve_exact(row_len)
        .map_err(|_| ImageError::TooLarge)?;
    let mut scaler = Scaler::new(source, target)?;
    while let Some(line) = reader.next_row().map_err(png_error)? {
        row.clear();
        row.extend_from_slice(line.data());
        row = expand(row, channels, row_len)?;
        scaler.push(&row);
    }
    reader.finish().map_err(png_error)?;
    Image::from_premultiplied_rgba(target.width(), target.height(), scaler.finish()?)
        .map_err(|_| ImageError::Corrupt)
        .map(|image| image.with_natural_size(width, height))
}

/// Decodes the reader's next image or animation frame into straight RGBA,
/// returning the frame's own width and height.
#[cfg(feature = "png")]
pub(super) fn png_frame(
    reader: &mut png::Reader<std::io::Cursor<&[u8]>>,
    budgets: Budgets,
) -> Result<(u32, u32, Vec<u8>), ImageError> {
    use png::{BitDepth, ColorType};
    let len = reader
        .output_buffer_size()
        .filter(|&len| len <= budgets.full)
        .ok_or(ImageError::TooLarge)?;
    let mut samples = buffer(len)?;
    let frame = reader.next_frame(&mut samples).map_err(png_error)?;
    if frame.bit_depth != BitDepth::Eight || frame.color_type == ColorType::Indexed {
        return Err(ImageError::Corrupt);
    }
    samples.truncate(frame.buffer_size());
    let len = Raster::new(frame.width, frame.height)?.len();
    let rgba = expand(samples, frame.color_type.samples(), len)?;
    Ok((frame.width, frame.height, rgba))
}

#[cfg(feature = "png")]
pub(super) fn png_error(err: png::DecodingError) -> ImageError {
    match err {
        png::DecodingError::LimitsExceeded => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    }
}

#[cfg(feature = "jpeg")]
type JpegDecoder<'a> = jpeg::JpegDecoder<jpeg::zune_core::bytestream::ZCursor<&'a [u8]>>;

/// A JPEG decoder over `bytes` that has read the headers, and the size they
/// tell.
#[cfg(feature = "jpeg")]
fn jpeg_decoder(bytes: &[u8]) -> Result<(JpegDecoder<'_>, Raster), ImageError> {
    use jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default()
        .set_max_width(u16::MAX.into())
        .set_max_height(u16::MAX.into())
        .set_strict_mode(true)
        .jpeg_set_max_scans(64)
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(jpeg_error)?;
    let info = decoder.info().ok_or(ImageError::Corrupt)?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    Ok((decoder, Raster::new(width, height)?))
}

#[cfg(feature = "jpeg")]
fn decode_jpeg(bytes: &[u8], budgets: Budgets) -> Result<Image, ImageError> {
    let (mut decoder, source) = jpeg_decoder(bytes)?;
    let target = still_target(source, budgets)?;
    let len = source.full(budgets)?;
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size <= len)
        .ok_or(ImageError::Corrupt)?;
    let mut samples = buffer(size)?;
    decoder.decode_into(&mut samples).map_err(jpeg_error)?;
    let channels = size / (len / 4);
    source.straight_owned(target, expand(samples, channels, len)?)
}

#[cfg(feature = "jpeg")]
fn jpeg_error(err: jpeg::errors::DecodeErrors) -> ImageError {
    match err {
        jpeg::errors::DecodeErrors::Unsupported(_) => ImageError::UnsupportedFormat,
        _ => ImageError::Corrupt,
    }
}

#[cfg(feature = "webp")]
fn decode_webp(bytes: &[u8], budgets: Budgets) -> Result<Decoded, ImageError> {
    use image_webp::WebPDecoder;
    let mut decoder = WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(webp_error)?;
    decoder.set_memory_limit(budgets.full);
    let (width, height) = decoder.dimensions();
    let source = Raster::new(width, height)?;
    check_webp_frames(bytes, width, height)?;
    if decoder.is_animated() {
        return crate::animation::decode_webp(decoder, source, budgets);
    }
    let target = still_target(source, budgets)?;
    let len = source.full(budgets)?;
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size <= len)
        .ok_or(ImageError::Corrupt)?;
    let mut samples = buffer(size)?;
    decoder.read_image(&mut samples).map_err(webp_error)?;
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    source
        .straight_owned(target, expand(samples, channels, len)?)
        .map(Decoded::from)
}

/// Rejects an extended WebP whose lossy frame declares a size other than its
/// canvas, or for an animation, any frame's rectangle. The decoder
/// allocates a lossy frame at the size the frame declares before comparing
/// it, so a small file could otherwise force a large allocation.
#[cfg(feature = "webp")]
fn check_webp_frames(bytes: &[u8], width: u32, height: u32) -> Result<(), ImageError> {
    if bytes.get(12..16) != Some(b"VP8X") {
        return Ok(());
    }
    for (fourcc, payload) in riff_chunks(&bytes[12..]) {
        match fourcc {
            b"VP8 " => return check_vp8(payload, width, height),
            b"ANMF" => {
                let side = |at: usize| -> Result<u32, ImageError> {
                    let field = payload.get(at..at + 3).ok_or(ImageError::Corrupt)?;
                    Ok(u32::from_le_bytes([field[0], field[1], field[2], 0]) + 1)
                };
                let (frame_width, frame_height) = (side(6)?, side(9)?);
                let inner = payload.get(16..).unwrap_or_default();
                if let Some((_, payload)) =
                    riff_chunks(inner).find(|(fourcc, _)| *fourcc == b"VP8 ")
                {
                    check_vp8(payload, frame_width, frame_height)?;
                }
            }
            _ => (),
        }
    }
    Ok(())
}

#[cfg(feature = "webp")]
fn check_vp8(payload: &[u8], width: u32, height: u32) -> Result<(), ImageError> {
    let header = payload.get(..10).ok_or(ImageError::Corrupt)?;
    if header[0] & 1 != 0 || header[3..6] != [0x9d, 0x01, 0x2a] {
        return Err(ImageError::Corrupt);
    }
    let frame_width = u32::from(u16::from_le_bytes([header[6], header[7]]) & 0x3fff);
    let frame_height = u32::from(u16::from_le_bytes([header[8], header[9]]) & 0x3fff);
    if (frame_width, frame_height) != (width, height) {
        return Err(ImageError::Corrupt);
    }
    Ok(())
}

/// Iterates over the `(fourcc, payload)` chunks of a RIFF chunk list,
/// stopping at the first chunk whose header or payload is truncated.
#[cfg(feature = "webp")]
fn riff_chunks(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let header = bytes.get(..8)?;
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let payload = bytes.get(8..8usize.checked_add(size)?)?;
        let fourcc = &header[..4];
        bytes = bytes.get(8 + size + size % 2..).unwrap_or_default();
        Some((fourcc, payload))
    })
}

#[cfg(feature = "webp")]
pub(super) fn webp_error(err: image_webp::DecodingError) -> ImageError {
    match err {
        image_webp::DecodingError::MemoryLimitExceeded => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    }
}

#[cfg(all(test, feature = "png"))]
#[path = "decode_tests.rs"]
mod tests;
