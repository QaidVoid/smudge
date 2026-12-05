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
    feature = "svg",
    feature = "webp"
))]
pub(super) const MAX_SIDE: u32 = 16_384;
#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "svg",
    feature = "webp"
))]
pub(super) const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(PNG) {
        #[cfg(feature = "png")]
        return crate::animation::decode_png(bytes);
    }
    if bytes.starts_with(JPEG) {
        #[cfg(feature = "jpeg")]
        return decode_jpeg(bytes).map(Decoded::from);
    }
    if bytes.starts_with(GIF) {
        #[cfg(feature = "gif")]
        return crate::animation::decode_gif(bytes);
    }
    if bytes.starts_with(RIFF) && bytes.get(8..12) == Some(WEBP) {
        #[cfg(feature = "webp")]
        return decode_webp(bytes);
    }
    if bytes.starts_with(ICO) {
        #[cfg(feature = "ico")]
        return crate::ico::decode(bytes).map(Decoded::from);
    }
    Err(ImageError::UnsupportedFormat)
}

#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "svg",
    feature = "webp"
))]
pub(super) fn rgba_len(width: u32, height: u32) -> Result<usize, ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Corrupt);
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(ImageError::TooLarge);
    }
    let len = width as usize * height as usize * 4;
    if len > MAX_RGBA_BYTES {
        return Err(ImageError::TooLarge);
    }
    Ok(len)
}

#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    feature = "svg",
    feature = "webp"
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

#[cfg(any(feature = "png", feature = "jpeg", feature = "gif", feature = "webp"))]
pub(super) fn image(width: u32, height: u32, pixels: Vec<u8>) -> Result<Image, ImageError> {
    Image::from_straight_rgba(width, height, pixels).map_err(|_| ImageError::Corrupt)
}

#[cfg(feature = "ico")]
pub(super) fn decode_png(bytes: &[u8]) -> Result<Image, ImageError> {
    let mut reader = png_reader(bytes)?;
    let (width, height, rgba) = png_frame(&mut reader)?;
    reader.finish().map_err(png_error)?;
    image(width, height, rgba)
}

/// A PNG reader over `bytes` that normalizes samples to 8 bits, after
/// checking the header's size against the loader's limits.
#[cfg(feature = "png")]
pub(super) fn png_reader(bytes: &[u8]) -> Result<png::Reader<std::io::Cursor<&[u8]>>, ImageError> {
    use png::{Decoder, Limits, Transformations};
    let mut decoder = Decoder::new_with_limits(
        std::io::Cursor::new(bytes),
        Limits {
            bytes: MAX_RGBA_BYTES,
        },
    );
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let header = decoder.read_header_info().map_err(png_error)?;
    rgba_len(header.width, header.height)?;
    decoder.read_info().map_err(png_error)
}

/// Decodes the reader's next image or animation frame into straight RGBA,
/// returning the frame's own width and height.
#[cfg(feature = "png")]
pub(super) fn png_frame(
    reader: &mut png::Reader<std::io::Cursor<&[u8]>>,
) -> Result<(u32, u32, Vec<u8>), ImageError> {
    use png::{BitDepth, ColorType};
    let len = reader
        .output_buffer_size()
        .filter(|&len| len <= MAX_RGBA_BYTES)
        .ok_or(ImageError::TooLarge)?;
    let mut samples = buffer(len)?;
    let frame = reader.next_frame(&mut samples).map_err(png_error)?;
    if frame.bit_depth != BitDepth::Eight || frame.color_type == ColorType::Indexed {
        return Err(ImageError::Corrupt);
    }
    samples.truncate(frame.buffer_size());
    let rgba = expand(
        samples,
        frame.color_type.samples(),
        rgba_len(frame.width, frame.height)?,
    )?;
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
fn decode_jpeg(bytes: &[u8]) -> Result<Image, ImageError> {
    use jpeg::JpegDecoder;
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
    let len = rgba_len(width, height)?;
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size <= len)
        .ok_or(ImageError::Corrupt)?;
    let mut samples = buffer(size)?;
    decoder.decode_into(&mut samples).map_err(jpeg_error)?;
    let channels = size / (len / 4);
    image(width, height, expand(samples, channels, len)?)
}

#[cfg(feature = "jpeg")]
fn jpeg_error(err: jpeg::errors::DecodeErrors) -> ImageError {
    match err {
        jpeg::errors::DecodeErrors::Unsupported(_) => ImageError::UnsupportedFormat,
        _ => ImageError::Corrupt,
    }
}

#[cfg(feature = "webp")]
fn decode_webp(bytes: &[u8]) -> Result<Decoded, ImageError> {
    use image_webp::WebPDecoder;
    let mut decoder = WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(webp_error)?;
    decoder.set_memory_limit(MAX_RGBA_BYTES);
    let (width, height) = decoder.dimensions();
    let len = rgba_len(width, height)?;
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size <= len)
        .ok_or(ImageError::Corrupt)?;
    check_webp_frames(bytes, width, height)?;
    if decoder.is_animated() {
        return crate::animation::decode_webp(decoder, width, height);
    }
    let mut samples = buffer(size)?;
    decoder.read_image(&mut samples).map_err(webp_error)?;
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    image(width, height, expand(samples, channels, len)?).map(Decoded::from)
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
