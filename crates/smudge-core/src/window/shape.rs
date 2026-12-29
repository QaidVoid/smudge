//! The shape of a window whose frame the app draws.

use crate::geometry::Corners;
use crate::style::Shadow;

/// The round corners and the shadow of a window whose frame the app draws.
///
/// They are those of the element that the frame is made of. The app draws nothing
/// outside of the corners, and it leaves the shadow to the windowing layer, because
/// that lies outside of the window.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct WindowShape {
    /// The radius of each corner in logical pixels.
    pub corners: Corners,
    /// The layers of the shadow in paint order, each with a literal color.
    pub shadows: Vec<Shadow>,
    /// Whether nothing shows through the window inside of the corners.
    pub opaque: bool,
}
