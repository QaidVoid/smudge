//! Windows that are as large as their content.

use smudge_core::app::App;
use smudge_core::geometry::Size;
use smudge_core::window::{FitContent, SurfaceRole, WindowAttributes};

/// How a window follows the size of its content.
pub(crate) struct Fit {
    kind: FitContent,
    least: Size,
    most: Size,
    /// The size that the window was asked to have last.
    asked: Option<Size>,
}

impl Fit {
    /// Returns how a window with `attributes` follows its content, if it does.
    pub(crate) fn new(attributes: &WindowAttributes) -> Option<Fit> {
        let is_window = matches!(attributes.role, SurfaceRole::Toplevel(_));
        let kind = attributes.fit_content.filter(|_| is_window)?;
        let size = attributes.size;
        Some(Fit {
            kind,
            least: attributes.min_size.unwrap_or_default(),
            most: attributes.max_size.map_or(size, |most| Size {
                width: size.width.min(most.width),
                height: size.height.min(most.height),
            }),
            asked: None,
        })
    }

    /// Returns whether a window that has drawn a frame goes on following.
    pub(crate) fn lasts(&self) -> bool {
        self.kind == FitContent::Always
    }

    /// Returns the size that the window of `app` should have now, unless it is the
    /// one that it was asked to have last.
    pub(crate) fn ask(&mut self, app: &mut App) -> Option<Size> {
        let size = app.fitted_size(self.least, self.most);
        (self.asked.replace(size) != Some(size)).then_some(size)
    }
}
