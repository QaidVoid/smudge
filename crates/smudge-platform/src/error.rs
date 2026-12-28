//! The error a window run returns.

use std::error::Error;
use std::fmt;

use smudge_core::window::Capability;

/// Something that stopped a window from opening, running or presenting a
/// frame.
#[derive(Debug)]
#[non_exhaustive]
pub enum PlatformError {
    /// The window system failed: the event loop or the window could not be
    /// created, or the presentation surface could not be created, resized or
    /// presented.
    Backend(BackendError),
    /// The window system cannot do something that the run needs.
    Unsupported(Capability),
    /// The connection to the window system broke while the app was running,
    /// for example because the compositor went away.
    Disconnected,
    /// The renderer could not be set up for the window.
    ///
    /// This holds what went wrong: a value of the `SMUDGE_RENDERER`
    /// environment variable that is not `cpu`, `gpu` or `auto`, a request
    /// for the GPU renderer without the `gpu` feature, a request for the GPU
    /// renderer with no usable adapter, or a window the GPU renderer cannot
    /// present to.
    Renderer(String),
    /// The attributes of an ordinary window gave a clear color that is not
    /// opaque.
    ///
    /// A window lets what is behind it through with
    /// [`WindowAttributes::transparent`](smudge_core::window::WindowAttributes::transparent),
    /// and needs an opaque color for where the window system cannot do so.
    ClearColor,
    /// The window options named a web canvas, through
    /// [`WindowOptions::web_canvas`](crate::WindowOptions::web_canvas), that
    /// the page does not have.
    ///
    /// This holds the id that names no element, or an element that is not a
    /// `<canvas>`. Only the web reports it.
    WebCanvas(String),
    /// A run without a window failed, which the `headless-cli` feature allows.
    ///
    /// This holds what went wrong: a variable that starts with
    /// `SMUDGE_HEADLESS_` and holds no such value, a script that cannot be read
    /// or a step of it that failed, a file that could not be written, a frame
    /// script that never stopped, no window at the end, or an accessibility
    /// audit that found problems. Without the feature nothing reports it.
    Headless(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::Backend(error) => error.fmt(formatter),
            PlatformError::Unsupported(capability) => {
                write!(formatter, "the window system does not support {capability}")
            }
            PlatformError::Disconnected => {
                formatter.write_str("the connection to the window system broke")
            }
            PlatformError::Renderer(message) => {
                write!(formatter, "the renderer could not be set up: {message}")
            }
            PlatformError::ClearColor => write!(
                formatter,
                "the clear color of an ordinary window must be opaque, and \
                 `WindowAttributes::transparent` lets what is behind it through"
            ),
            PlatformError::Headless(message) => {
                write!(formatter, "the run without a window failed: {message}")
            }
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
            PlatformError::Backend(error) => error.source(),
            _ => None,
        }
    }
}

/// A failure of the window system, with its own report of it.
///
/// Its text says what failed and why. [`Error::source`] gives the report as
/// the window system's library made it, whose type can change in any release.
#[derive(Debug)]
pub struct BackendError {
    what: &'static str,
    source: Box<dyn Error>,
}

impl BackendError {
    /// Creates the error for `what` failed, as in "the window could not be
    /// created", because of `source`.
    pub fn new(what: &'static str, source: impl Into<Box<dyn Error>>) -> BackendError {
        BackendError {
            what,
            source: source.into(),
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.what, self.source)
    }
}

impl Error for BackendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&*self.source)
    }
}

impl From<BackendError> for PlatformError {
    fn from(error: BackendError) -> PlatformError {
        PlatformError::Backend(error)
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
