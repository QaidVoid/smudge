//! Desktop appearance and reduced motion, as the settings portal tells them.
//!
//! The scheme, accent and contrast settle together before the window's first frame.
//! Reduced motion is followed only on request.

use std::sync::atomic::{AtomicU64, Ordering};

use smudge_core::geometry::Color;
use smudge_core::theme::ColorScheme;

use crate::bus::{self, Setting, Wish};

/// The desktop preferences that determine the window's palette together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Appearance {
    /// The preferred scheme, if the portal has one.
    pub(crate) scheme: Option<ColorScheme>,
    /// The desktop's opaque accent, or none for the built-in palette.
    pub(crate) accent: Option<Color>,
    /// Whether the desktop requests more contrast.
    pub(crate) contrast: bool,
}

impl Appearance {
    /// Applies a palette change without resetting the other settings.
    pub(crate) fn update(&mut self, setting: Setting) -> bool {
        match setting {
            Setting::Scheme(value) => self.scheme = Some(scheme_of(value)),
            Setting::Accent(accent) => self.accent = accent,
            Setting::Contrast(contrast) => self.contrast = contrast,
            Setting::Motion(_) => return false,
        }
        true
    }
}

/// Reports that go on until they are told to end.
#[derive(Clone)]
pub(crate) struct Watch(u64);

impl Watch {
    fn next() -> Watch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Watch(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Ends the reports, and drops what they go to.
    #[cfg(target_os = "linux")]
    pub(crate) fn end(&self) {
        bus::post(Wish::End(self.0));
    }
}

/// Reports the initial palette together, then each change. A desktop with no bus reports
/// the defaults to release the window's first frame.
pub(crate) fn start(deliver: impl FnMut(Appearance) + Send + 'static) -> Watch {
    let watch = Watch::next();
    bus::post(Wish::Palette(watch.0, Box::new(deliver)));
    watch
}

/// Reports whether the desktop asks for reduced motion. A desktop with no answer reports
/// nothing.
pub(crate) fn start_reduced_motion(deliver: impl FnMut(bool) + Send + 'static) -> Watch {
    let watch = Watch::next();
    bus::post(Wish::Motion(watch.0, Box::new(deliver)));
    watch
}

/// The scheme a portal value names. A value of one is a dark preference;
/// anything else, including an unknown value, is no preference, which the
/// specification says to treat as zero, and which paints light here.
fn scheme_of(value: u32) -> ColorScheme {
    if value == 1 {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

/// Whether a portal value asks for reduced motion. A value of one does.
/// Anything else, including an unknown value, is no preference, which the
/// specification says to treat as zero.
pub(crate) fn reduced_of(value: u32) -> bool {
    value == 1
}

#[cfg(test)]
#[path = "color_scheme_tests.rs"]
mod tests;
