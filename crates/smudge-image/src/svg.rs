#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use resvg::{tiny_skia, usvg};
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, RenderEffect, prelude::*};
use smudge_core::window;

use crate::cache::Key;
use crate::decode::{MAX_RGBA_BYTES, MAX_SIDE, Raster, buffer};
#[cfg(not(target_arch = "wasm32"))]
use crate::{FileFormat, submit};
use crate::{ImageError, ImageSource, Job, LoadResolution, Source, Waiter, app_cache, start_bytes};

pub(super) const MAX_INPUT_BYTES: usize = 4 * 1024 * 1024;

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn load(path: &Path, size: f32, mode: LoadResolution) -> ImageSource {
    let Some((parent, root)) = Owner::app_scope() else {
        return ImageSource(None);
    };
    let source = Source::new(&parent, None);
    let weak = Rc::downgrade(&source);
    let send = source.receiver();
    let path = path.to_path_buf();
    let cache = app_cache(&root);
    let mut last = None;
    let mut active = None;
    source.owner.with(|| {
        RenderEffect::new(move || {
            let Some(source) = weak.upgrade() else { return };
            let pixels = physical_size(size, window::scale());
            if last == Some(pixels) {
                return;
            }
            last = Some(pixels);
            active.take();
            let pixels = match pixels {
                Ok(pixels) => pixels,
                Err(error) => {
                    source.state.set(Some(Err(error)));
                    return;
                }
            };
            let Some(root) = Owner::app_root() else {
                return;
            };
            source.state.set(None);
            let live = Arc::new(());
            let waiter = Waiter {
                send: send.clone(),
                live: Arc::downgrade(&live),
            };
            active = Some(live);
            submit(
                &root,
                Job::File(
                    Arc::clone(&cache),
                    path.clone(),
                    FileFormat::Svg(pixels, mode),
                    waiter,
                ),
            );
        });
    });
    ImageSource(Some(source))
}

pub(super) fn load_bytes(
    bytes: impl AsRef<[u8]> + Into<Vec<u8>>,
    size: f32,
    mode: LoadResolution,
) -> ImageSource {
    let Some((parent, root)) = Owner::app_scope() else {
        return ImageSource(None);
    };
    if bytes.as_ref().len() > MAX_INPUT_BYTES {
        return ImageSource(Some(Source::new(&parent, Some(Err(ImageError::TooLarge)))));
    }
    let cache = app_cache(&root);
    let hash = cache.hash(bytes.as_ref());
    let bytes = bytes.into();
    let source = Source::new(&parent, None);
    let weak = Rc::downgrade(&source);
    let send = source.receiver();
    let mut last = None;
    let mut active = None;
    source.owner.with(|| {
        RenderEffect::new(move || {
            let Some(source) = weak.upgrade() else {
                return;
            };
            let pixels = physical_size(size, window::scale());
            if last == Some(pixels) {
                return;
            }
            last = Some(pixels);
            active.take();
            let pixels = match pixels {
                Ok(pixels) => pixels,
                Err(error) => {
                    source.state.set(Some(Err(error)));
                    return;
                }
            };
            let Some(root) = Owner::app_root() else {
                return;
            };
            source.state.set(None);
            let key = Key::SvgBytes(hash, bytes.len(), pixels, mode);
            let live = Arc::new(());
            let waiter = Waiter {
                send: send.clone(),
                live: Arc::downgrade(&live),
            };
            let ready = start_bytes(
                &cache,
                &root,
                key,
                || bytes.clone(),
                waiter,
                |cache, key, bytes| Job::SvgBytes(cache, key, bytes, pixels, mode),
            );
            if let Some(image) = ready {
                source.state.set(Some(Ok(image)));
            } else {
                active = Some(live);
            }
        });
    });
    ImageSource(Some(source))
}

fn physical_size(size: f32, scale: f32) -> Result<u32, ImageError> {
    if !size.is_finite() || size <= 0.0 || !scale.is_finite() || scale <= 0.0 {
        return Err(ImageError::InvalidSize);
    }
    let pixels = (f64::from(size) * f64::from(scale)).ceil();
    if pixels > f64::from(MAX_SIDE) {
        return Err(ImageError::TooLarge);
    }
    Ok(pixels as u32)
}

/// Renders bytes with their longest side at `pixels`, refusing a raster over
/// the retained pixel budget.
///
/// # Errors
///
/// Returns the loader's document and size limits as [`ImageError`].
pub(super) fn render(bytes: &[u8], pixels: u32) -> Result<Image, ImageError> {
    render_tree(document(bytes)?, pixels, MAX_RGBA_BYTES, false)
}

/// Renders bytes at the largest raster of the same aspect that fits the
/// retained pixel budget, reporting the requested size as the image's
/// natural size.
///
/// # Errors
///
/// Returns the loader's document and size limits as [`ImageError`].
pub(super) fn render_preview(bytes: &[u8], pixels: u32) -> Result<Image, ImageError> {
    render_tree(document(bytes)?, pixels, MAX_RGBA_BYTES, true)
}

fn document(bytes: &[u8]) -> Result<usvg::Tree, ImageError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(ImageError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ImageError::Corrupt)?;
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => ImageError::TooLarge,
        roxmltree::Error::DtdDetected => ImageError::UnsupportedFormat,
        _ => ImageError::Corrupt,
    })?;
    let tree = usvg::Tree::from_xmltree(
        &doc,
        &usvg::Options {
            max_depth: 64,
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        },
    )
    .map_err(|error| match error {
        usvg::Error::ElementsLimitReached
        | usvg::Error::ParsingFailed(roxmltree::Error::NodesLimitReached) => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    })?;
    drop(doc);
    Ok(tree)
}

/// Renders `tree` so its longest side spans `pixels`, keeping the raster at
/// or under `retained` bytes. A preview renders a raster that fits and
/// reports the requested size as the image's natural size; a full render
/// refuses a raster over the budget.
fn render_tree(
    tree: usvg::Tree,
    pixels: u32,
    retained: usize,
    preview: bool,
) -> Result<Image, ImageError> {
    let width = f64::from(tree.size().width());
    let height = f64::from(tree.size().height());
    let longest = width.max(height);
    let requested = Raster::new(
        (width / longest * f64::from(pixels)).ceil() as u32,
        (height / longest * f64::from(pixels)).ceil() as u32,
    )?;
    let target = if preview {
        requested.fit(retained)?
    } else {
        if requested.len() > retained {
            return Err(ImageError::TooLarge);
        }
        requested
    };
    let scale = if target == requested {
        f64::from(pixels) / longest
    } else {
        (f64::from(target.width()) / width).min(f64::from(target.height()) / height)
    };
    let scale = scale as f32;
    if !scale.is_finite() || scale == 0.0 {
        return Err(ImageError::Corrupt);
    }
    let size =
        tiny_skia::IntSize::from_wh(target.width(), target.height()).ok_or(ImageError::Corrupt)?;
    let mut pixmap =
        tiny_skia::Pixmap::from_vec(buffer(target.len())?, size).ok_or(ImageError::Corrupt)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let image = Image::from_premultiplied_rgba(target.width(), target.height(), pixmap.take())
        .map_err(|_| ImageError::Corrupt)?;
    Ok(match preview {
        true => image.with_natural_size(requested.width(), requested.height()),
        false => image,
    })
}
