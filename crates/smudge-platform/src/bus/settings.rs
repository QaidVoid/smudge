//! The replies and signals of the settings portal. A missing or malformed value is not a
//! change. A complete accent that is out of range is a change back to the desktop's
//! default.

use smudge_core::geometry::Color;

use super::wire::In;

/// The namespace the settings portal uses for desktop preferences.
pub(super) const APPEARANCE: &str = "org.freedesktop.appearance";

/// The user's light or dark preference.
pub(super) const COLOR_SCHEME: &str = "color-scheme";

/// The user's choice of an accent, if any.
pub(super) const ACCENT_COLOR: &str = "accent-color";

/// The user's contrast preference.
pub(super) const CONTRAST: &str = "contrast";

/// The user's motion preference.
pub(super) const REDUCED_MOTION: &str = "reduced-motion";

/// A complete setting of the expected type for its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    /// The unsigned scheme preference.
    Scheme(u32),
    /// The chosen opaque sRGB color, or no preference.
    Accent(Option<Color>),
    /// Whether the desktop asks for more contrast.
    Contrast(bool),
    /// The unsigned motion preference.
    Motion(u32),
}

impl Setting {
    /// The portal key for this value.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Scheme(_) => COLOR_SCHEME,
            Self::Accent(_) => ACCENT_COLOR,
            Self::Contrast(_) => CONTRAST,
            Self::Motion(_) => REDUCED_MOTION,
        }
    }
}

/// Decodes a reply to `ReadOne`, or to `Read` with its extra variant around the value.
pub(super) fn reply(mut body: In<'_>, key: &str, wrapped: bool) -> Option<Setting> {
    if wrapped && body.signature()? != "v" {
        return None;
    }
    setting(body, key)
}

/// Decodes a `SettingChanged` body for a recognized appearance key.
pub(super) fn change(mut body: In<'_>) -> Option<Setting> {
    if body.str()? != APPEARANCE {
        return None;
    }
    let key = body.str()?;
    setting(body, key)
}

/// Reads the variant that ends a reply or a signal.
fn setting(mut body: In<'_>, key: &str) -> Option<Setting> {
    let value = match (key, body.signature()?) {
        (COLOR_SCHEME, "u") => Setting::Scheme(body.u32()?),
        (REDUCED_MOTION, "u") => Setting::Motion(body.u32()?),
        (CONTRAST, "u") => Setting::Contrast(body.u32()? == 1),
        (ACCENT_COLOR, "(ddd)") => {
            let rgb = [body.f64()?, body.f64()?, body.f64()?];
            let accent = rgb.iter().all(|c| (0.0..=1.0).contains(c)).then(|| {
                let [r, g, b] = rgb.map(|c| (255.0 * c).round() as u8);
                Color::rgb(r, g, b)
            });
            Setting::Accent(accent)
        }
        _ => return None,
    };
    body.is_done().then_some(value)
}
