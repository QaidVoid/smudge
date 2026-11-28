#[cfg(any(feature = "png", feature = "jpeg", feature = "gif"))]
use smudge_core::image::Image;

use crate::{Decoded, ImageError, MAX_INPUT_BYTES};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = b"\xff\xd8";
const GIF: &[u8] = b"GIF";
#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    all(feature = "svg", not(target_arch = "wasm32"))
))]
pub(super) const MAX_SIDE: u32 = 16_384;
#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    all(feature = "svg", not(target_arch = "wasm32"))
))]
pub(super) const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(PNG) {
        #[cfg(feature = "png")]
        return decode_png(bytes).map(Decoded::from);
    }
    if bytes.starts_with(JPEG) {
        #[cfg(feature = "jpeg")]
        return decode_jpeg(bytes).map(Decoded::from);
    }
    if bytes.starts_with(GIF) {
        #[cfg(feature = "gif")]
        return crate::animation::decode(bytes);
    }
    Err(ImageError::UnsupportedFormat)
}

#[cfg(any(
    feature = "png",
    feature = "jpeg",
    feature = "gif",
    all(feature = "svg", not(target_arch = "wasm32"))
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
    all(feature = "svg", not(target_arch = "wasm32"))
))]
pub(super) fn buffer(len: usize) -> Result<Vec<u8>, ImageError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| ImageError::TooLarge)?;
    bytes.resize(len, 0);
    Ok(bytes)
}

#[cfg(any(feature = "png", feature = "jpeg"))]
fn expand(mut samples: Vec<u8>, channels: usize, len: usize) -> Result<Vec<u8>, ImageError> {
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

#[cfg(any(feature = "png", feature = "jpeg", feature = "gif"))]
pub(super) fn image(width: u32, height: u32, pixels: Vec<u8>) -> Result<Image, ImageError> {
    Image::from_straight_rgba(width, height, pixels).map_err(|_| ImageError::Corrupt)
}

#[cfg(feature = "png")]
fn decode_png(bytes: &[u8]) -> Result<Image, ImageError> {
    use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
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
    let mut reader = decoder.read_info().map_err(png_error)?;
    let len = reader
        .output_buffer_size()
        .filter(|&len| len <= MAX_RGBA_BYTES)
        .ok_or(ImageError::TooLarge)?;
    let mut samples = buffer(len)?;
    let frame = reader.next_frame(&mut samples).map_err(png_error)?;
    if frame.bit_depth != BitDepth::Eight || frame.color_type == ColorType::Indexed {
        return Err(ImageError::Corrupt);
    }
    reader.finish().map_err(png_error)?;
    samples.truncate(frame.buffer_size());
    let rgba = expand(
        samples,
        frame.color_type.samples(),
        rgba_len(frame.width, frame.height)?,
    )?;
    image(frame.width, frame.height, rgba)
}

#[cfg(feature = "png")]
fn png_error(err: png::DecodingError) -> ImageError {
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
