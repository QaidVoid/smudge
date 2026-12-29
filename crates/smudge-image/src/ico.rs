use smudge_core::image::Image;

use crate::ImageError;
use crate::decode::{Budgets, PNG, Raster, buffer, decode_png, still_target};

const DIRECTORY: usize = 6;
const ENTRY: usize = 16;
const INFO_HEADER: usize = 40;

/// Decodes the largest image of an icon. Among equal sizes the entry with the
/// most bits per pixel wins. PNG entries go through the PNG decoder and
/// uncompressed bitmap entries through [`decode_bitmap`].
pub(super) fn decode(bytes: &[u8], budgets: Budgets) -> Result<Image, ImageError> {
    let data = largest(bytes)?;
    if data.starts_with(PNG) {
        decode_png(data, budgets)
    } else {
        let source = natural_size(bytes)?;
        let target = still_target(source, budgets)?;
        source.full(budgets)?;
        let rgba = decode_bitmap(data, source.len())?;
        source.straight_owned(target, rgba)
    }
}

/// Returns the size of the image that [`decode`] chooses.
pub(super) fn natural_size(bytes: &[u8]) -> Result<Raster, ImageError> {
    let (width, height) = dimensions(largest(bytes)?)?;
    Raster::new(width, height)
}

fn largest(bytes: &[u8]) -> Result<&[u8], ImageError> {
    let count = usize::from(u16_at(bytes, 4)?);
    let mut best: Option<(u64, u16, &[u8])> = None;
    for index in 0..count {
        let entry = DIRECTORY + index * ENTRY;
        let bits = u16_at(bytes, entry + 6)?;
        let size = u32_at(bytes, entry + 8)? as usize;
        let offset = u32_at(bytes, entry + 12)? as usize;
        let data = slice(bytes, offset, size)?;
        let (width, height) = dimensions(data)?;
        let area = u64::from(width) * u64::from(height);
        if best.is_none_or(|(best_area, best_bits, _)| (area, bits) > (best_area, best_bits)) {
            best = Some((area, bits, data));
        }
    }
    best.map(|(_, _, data)| data).ok_or(ImageError::Corrupt)
}

fn dimensions(data: &[u8]) -> Result<(u32, u32), ImageError> {
    if data.starts_with(PNG) {
        return Ok((
            u32_at(data, 16)?.swap_bytes(),
            u32_at(data, 20)?.swap_bytes(),
        ));
    }
    let width = u32_at(data, 4)?;
    let height = u32_at(data, 8)? / 2;
    Ok((width, height))
}

/// Decodes a bottom-up, uncompressed bitmap whose height counts both the
/// color rows and the 1-bit transparency mask that follows them. A 32-bit
/// bitmap with any nonzero alpha uses its alpha and ignores the mask. The
/// bitmap's RGBA byte length arrives already checked as `len`.
fn decode_bitmap(data: &[u8], len: usize) -> Result<Vec<u8>, ImageError> {
    let header = u32_at(data, 0)? as usize;
    let width = u32_at(data, 4)?.cast_signed();
    let doubled = u32_at(data, 8)?.cast_signed();
    let bits = u16_at(data, 14)?;
    let compression = u32_at(data, 16)?;
    let colors = u32_at(data, 32)? as usize;
    if header < INFO_HEADER || width <= 0 || doubled <= 0 || doubled % 2 != 0 {
        return Err(ImageError::Corrupt);
    }
    if compression != 0 || !matches!(bits, 1 | 4 | 8 | 24 | 32) {
        return Err(ImageError::UnsupportedFormat);
    }
    let (width, height) = (width.unsigned_abs(), doubled.unsigned_abs() / 2);
    let (w, h) = (width as usize, height as usize);
    let palette_len = if bits <= 8 {
        let max = 1 << bits;
        match colors {
            0 => max,
            colors if colors <= max => colors,
            _ => return Err(ImageError::Corrupt),
        }
    } else {
        0
    };
    let palette = slice(data, header, palette_len * 4)?;
    let stride = (w * usize::from(bits)).div_ceil(32) * 4;
    let colors_start = header + palette.len();
    let pixels = slice(data, colors_start, stride * h)?;
    let mask_stride = w.div_ceil(32) * 4;
    let mask_start = colors_start + pixels.len();
    let mask = slice(data, mask_start, mask_stride * h).ok();
    let mut rgba = buffer(len)?;
    for (y, row) in pixels.chunks_exact(stride).enumerate() {
        let out = &mut rgba[(h - 1 - y) * w * 4..(h - y) * w * 4];
        for (x, dest) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let pixel = match bits {
                24 | 32 => {
                    let at = x * usize::from(bits / 8);
                    [
                        row[at + 2],
                        row[at + 1],
                        row[at],
                        if bits == 32 { row[at + 3] } else { 255 },
                    ]
                }
                _ => {
                    let bit = x * usize::from(bits);
                    let shift = 8 - usize::from(bits) - bit % 8;
                    let index = usize::from(row[bit / 8] >> shift) & ((1 << bits) - 1);
                    let color = palette
                        .get(index * 4..index * 4 + 4)
                        .ok_or(ImageError::Corrupt)?;
                    [color[2], color[1], color[0], 255]
                }
            };
            *dest = pixel;
        }
    }
    let uses_alpha = bits == 32 && rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
    if !uses_alpha {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        if let Some(mask) = mask {
            for (y, row) in mask.chunks_exact(mask_stride).enumerate() {
                let out = &mut rgba[(h - 1 - y) * w * 4..(h - y) * w * 4];
                for (x, dest) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    if row[x / 8] >> (7 - x % 8) & 1 == 1 {
                        dest[3] = 0;
                    }
                }
            }
        }
    }
    Ok(rgba)
}

fn slice(bytes: &[u8], start: usize, len: usize) -> Result<&[u8], ImageError> {
    start
        .checked_add(len)
        .and_then(|end| bytes.get(start..end))
        .ok_or(ImageError::Corrupt)
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ImageError> {
    let field = slice(bytes, at, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, ImageError> {
    let field = slice(bytes, at, 4)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}
