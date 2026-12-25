//! The size the person asked the system to show text at.
//!
//! Font sizes in styles are the sizes an app was designed with. A phone lets
//! the person choose larger or smaller text, and the windowing layer reports
//! that choice with [`App::set_text_scale`](crate::App::set_text_scale). From
//! then on every font size in a style is laid out at the size [`TextScale`]
//! gives it, and lengths in `em` and `lh` follow the text. Sizes in pixels
//! that are not font sizes stay as they are.
//!
//! A desktop window and the web report no scale, so text there has the size
//! its style names.
//!
//! Code that draws text itself, such as a canvas, asks [`text_scale`] for the
//! size. Here no system has reported a scale:
//!
//! ```
//! use smudge_core::text::{TextRole, text_scale};
//!
//! let size = || text_scale().scaled(12.0, TextRole::Caption);
//! assert_eq!(size(), 12.0);
//! ```

/// What a piece of text is for.
///
/// Some systems enlarge a title less than body text of the same size, and
/// decide it by the role rather than by the size. Android decides by the size
/// alone, so every role gives the same answer there. Text in the widget tree
/// counts as [`Body`](Self::Body).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextRole {
    /// Running text, and all text that names nothing else.
    #[default]
    Body,
    /// A label under an image or beside a control.
    Caption,
    /// A note at the end of a section.
    Footnote,
    /// A second line under a headline.
    Subheadline,
    /// Text set apart from the body.
    Callout,
    /// The heading of a paragraph or of a row.
    Headline,
    /// The heading of a section.
    Title,
    /// The heading of a whole screen.
    LargeTitle,
}

/// How large the person wants text to be, as sizes measured from the system.
///
/// A system can enlarge small text more than large text, so the scale is not
/// one factor. It holds the size the system gives each of
/// [`SAMPLED`](Self::SAMPLED), and a size between two of them lies on the line
/// between their results. A size below the first or above the last grows by
/// the same factor as that one.
///
/// The default leaves every size as it is.
///
/// ```
/// use smudge_core::text::{TextRole, TextScale};
///
/// let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| size * 2.0));
/// assert_eq!(twice.scaled(15.0, TextRole::Body), 30.0);
/// ```
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextScale {
    scaled: [f32; TextScale::SAMPLED.len()],
}

impl TextScale {
    /// The font sizes, in logical pixels, that a windowing layer asks the
    /// system about.
    pub const SAMPLED: [f32; 12] = [
        8.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 30.0, 48.0, 64.0, 96.0,
    ];

    /// Creates the scale that shows each size of [`SAMPLED`](Self::SAMPLED)
    /// at the size of the same place in `scaled`, in logical pixels.
    ///
    /// A list with a size that is not positive and finite gives the default
    /// scale.
    pub fn sampled(scaled: [f32; TextScale::SAMPLED.len()]) -> Self {
        if scaled.iter().all(|size| size.is_finite() && *size > 0.0) {
            Self { scaled }
        } else {
            Self::default()
        }
    }

    /// Returns the size, in logical pixels, to show text of `size` at when it
    /// is used for `role`.
    pub fn scaled(&self, size: f32, _role: TextRole) -> f32 {
        if self.scaled == Self::SAMPLED {
            return size;
        }
        let last = Self::SAMPLED.len() - 1;
        let above = Self::SAMPLED.partition_point(|&sampled| sampled < size);
        if above == 0 || above > last {
            let end = above.min(last);
            return size * (self.scaled[end] / Self::SAMPLED[end]);
        }
        let (from, to) = (Self::SAMPLED[above - 1], Self::SAMPLED[above]);
        let (low, high) = (self.scaled[above - 1], self.scaled[above]);
        low + (high - low) * ((size - from) / (to - from))
    }

    /// Returns how many times as high a box around one line of text has to
    /// be, at least once, for the text the person wants.
    #[doc(hidden)]
    pub fn line_box_growth(&self) -> f32 {
        const BODY: f32 = 14.0;
        (self.scaled(BODY, TextRole::Body) / BODY).max(1.0)
    }
}

impl Default for TextScale {
    fn default() -> Self {
        Self {
            scaled: Self::SAMPLED,
        }
    }
}

/// Returns how large the person wants text to be.
///
/// Text in the widget tree follows it already. A binding that reads this runs
/// again when the setting changes. With no live application above the running
/// code it returns the default, which leaves every size as it is.
pub fn text_scale() -> TextScale {
    crate::window::read_text_scale()
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
