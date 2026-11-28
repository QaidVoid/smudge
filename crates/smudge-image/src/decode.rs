use smudge_core::image::Image;

use crate::{ImageError, MAX_INPUT_BYTES};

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
const MAX_RGBA_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn decode(bytes: &[u8]) -> Result<Image, ImageError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    if bytes.starts_with(PNG) {
        #[cfg(feature = "png")]
        return decode_png(bytes);
    }
    if bytes.starts_with(JPEG) {
        #[cfg(feature = "jpeg")]
        return decode_jpeg(bytes);
    }
    if bytes.starts_with(GIF) {
        #[cfg(feature = "gif")]
        return decode_gif(bytes);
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
fn image(width: u32, height: u32, pixels: Vec<u8>) -> Result<Image, ImageError> {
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

#[cfg(feature = "gif")]
fn decode_gif(bytes: &[u8]) -> Result<Image, ImageError> {
    use gif::{ColorOutput, DecodeOptions, MemoryLimit};
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(MemoryLimit::Bytes(
        std::num::NonZeroU64::new(MAX_RGBA_BYTES as u64).ok_or(ImageError::TooLarge)?,
    ));
    let mut decoder = options.read_info(bytes).map_err(gif_error)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let len = rgba_len(width, height)?;
    let frame = decoder
        .next_frame_info()
        .map_err(gif_error)?
        .ok_or(ImageError::Corrupt)?;
    let (frame_width, frame_height, left, top) = (
        u32::from(frame.width),
        u32::from(frame.height),
        u32::from(frame.left),
        u32::from(frame.top),
    );
    let size = rgba_len(frame_width, frame_height)?;
    if left + frame_width > width || top + frame_height > height {
        return Err(ImageError::Corrupt);
    }
    let mut pixels = buffer(size)?;
    decoder.read_into_buffer(&mut pixels).map_err(gif_error)?;
    if size == len {
        return image(width, height, pixels);
    }
    let mut canvas = buffer(len)?;
    let row_len = frame_width as usize * 4;
    for (row, pixels) in pixels.chunks_exact(row_len).enumerate() {
        let start = ((top as usize + row) * width as usize + left as usize) * 4;
        canvas[start..start + row_len].copy_from_slice(pixels);
    }
    image(width, height, canvas)
}

#[cfg(feature = "gif")]
fn gif_error(err: gif::DecodingError) -> ImageError {
    match err {
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    }
}
