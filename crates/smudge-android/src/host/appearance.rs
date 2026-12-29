//! How the person wants apps to look, which Java reads from Android's settings.

use smudge_core::app::App;
use smudge_core::geometry::Color;
use smudge_core::theme::ColorScheme;

/// What Android's settings say about the look of apps. The default is what a
/// phone without any of them says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Appearance {
    /// Whether apps are dark.
    pub(crate) dark: bool,
    /// Whether the person needs more contrast.
    pub(crate) contrast: bool,
    /// Whether animations are off.
    pub(crate) reduced_motion: bool,
    /// Whether Android cannot blur what lies behind a node.
    pub(crate) solid: bool,
    /// The accent of the phone's palette, where Android has one.
    pub(crate) accent: Option<Color>,
}

impl Appearance {
    /// Reports all of it to `app`, whose own choices count more.
    pub(super) fn report(self, app: &mut App) {
        app.set_system_color_scheme(Some(if self.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }));
        app.set_system_accent(self.accent);
        app.set_system_contrast(self.contrast);
        app.set_system_reduced_motion(self.reduced_motion);
        app.set_reduced_transparency(self.solid);
    }
}

#[cfg(test)]
#[path = "appearance_tests.rs"]
mod tests;
