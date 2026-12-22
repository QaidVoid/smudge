//! The error a window run returns.

use std::error::Error;
use std::fmt;

#[cfg(not(target_os = "android"))]
use softbuffer::SoftBufferError;
#[cfg(not(target_os = "android"))]
use winit::error::{EventLoopError, OsError};

/// Something that stopped a window from opening, running or presenting a
/// frame.
#[derive(Debug)]
pub enum PlatformError {
    /// The event loop could not be created or run to completion.
    #[cfg(not(target_os = "android"))]
    EventLoop(EventLoopError),
    /// The operating system refused to create the window.
    #[cfg(not(target_os = "android"))]
    Window(OsError),
    /// The software presentation surface could not be created, resized or
    /// presented.
    #[cfg(not(target_os = "android"))]
    Surface(SoftBufferError),
    /// The renderer could not be set up for the window.
    ///
    /// This holds what went wrong: a value of the `SMUDGE_RENDERER`
    /// environment variable that is not `cpu`, `gpu` or `auto`, a request
    /// for the GPU renderer without the `gpu` feature, a request for the GPU
    /// renderer with no usable adapter, or a window the GPU renderer cannot
    /// present to.
    Renderer(String),
    /// The window options gave a clear color that is not opaque.
    ///
    /// Presentation copies only the color channels of the surface into the
    /// window, so a clear color with any transparency cannot be shown.
    ClearColor,
    /// The window options named a web canvas, through
    /// [`WindowOptions::web_canvas`](crate::WindowOptions::web_canvas), that
    /// the page does not have.
    ///
    /// This holds the id that names no element, or an element that is not a
    /// `<canvas>`. Only the web reports it.
    WebCanvas(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(not(target_os = "android"))]
            PlatformError::EventLoop(error) => write!(formatter, "the event loop failed: {error}"),
            #[cfg(not(target_os = "android"))]
            PlatformError::Window(error) => {
                write!(formatter, "the window could not be created: {error}")
            }
            #[cfg(not(target_os = "android"))]
            PlatformError::Surface(error) => {
                write!(formatter, "the presentation surface failed: {error}")
            }
            PlatformError::Renderer(message) => {
                write!(formatter, "the renderer could not be set up: {message}")
            }
            PlatformError::ClearColor => write!(
                formatter,
                "the clear color must be opaque, because presentation drops \
                 the alpha channel of the surface"
            ),
            PlatformError::WebCanvas(id) => {
                write!(
                    formatter,
                    "the page has no `<canvas>` element with the id `{id}`"
                )
            }
        }
    }
}

impl Error for PlatformError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            #[cfg(not(target_os = "android"))]
            PlatformError::EventLoop(error) => Some(error),
            #[cfg(not(target_os = "android"))]
            PlatformError::Window(error) => Some(error),
            #[cfg(not(target_os = "android"))]
            PlatformError::Surface(error) => Some(error),
            PlatformError::Renderer(_) => None,
            PlatformError::ClearColor | PlatformError::WebCanvas(_) => None,
        }
    }
}
