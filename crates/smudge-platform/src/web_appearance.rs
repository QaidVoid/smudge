//! Browser accent, contrast and language reports for the app's window.

use smudge_core::geometry::Color;

#[cfg(target_arch = "wasm32")]
use crate::backend::{PlatformEvent, Waker};
#[cfg(target_arch = "wasm32")]
use crate::web_clipboard::Listener;
#[cfg(target_arch = "wasm32")]
use smudge_core::app::App;

/// Sets the accent and the contrast before the first frame, and whether the device is
/// one for fingers. Each listener stands on its own so a missing media query
/// never prevents an accent refresh.
#[cfg(target_arch = "wasm32")]
pub(crate) fn watch(app: &mut App, waker: &Waker) -> Vec<Listener> {
    let Some(window) = web_sys::window() else {
        return Vec::new();
    };
    app.set_system_accent(accent());
    if let Ok(Some(query)) = window.match_media("(pointer: coarse)")
        && query.matches()
    {
        app.point_by_finger();
    }
    let mut listeners = Vec::with_capacity(4);
    if let Ok(Some(query)) = window.match_media("(prefers-contrast: more)") {
        app.set_system_contrast(query.matches());
        let report = waker.clone();
        let current = query.clone();
        if let Ok(listener) = Listener::new(query.as_ref(), "change", false, move |_| {
            report.post(PlatformEvent::ContrastChanged(current.matches()));
        }) {
            listeners.push(listener);
        }
    }
    let focus = waker.clone();
    if let Ok(listener) = Listener::new(window.as_ref(), "focus", false, move |_| {
        focus.post(PlatformEvent::RefreshAccent);
    }) {
        listeners.push(listener);
    }
    let languages = waker.clone();
    if let Ok(listener) = Listener::new(window.as_ref(), "languagechange", false, move |_| {
        languages.post(PlatformEvent::LanguagesChanged);
    }) {
        listeners.push(listener);
    }
    if let Some(document) = window.document() {
        let visibility = waker.clone();
        let page = document.clone();
        if let Ok(listener) =
            Listener::new(document.as_ref(), "visibilitychange", false, move |_| {
                if !page.hidden() {
                    visibility.post(PlatformEvent::RefreshAccent);
                }
            })
        {
            listeners.push(listener);
        }
    }
    listeners
}

/// Browsers have no accent change event. Read the system color afresh on
/// startup, a color scheme change, or a return to the page.
#[cfg(target_arch = "wasm32")]
pub(crate) fn accent() -> Option<Color> {
    use wasm_bindgen::JsCast;

    let window = web_sys::window()?;
    let document = window.document()?;
    let probe = document
        .create_element("span")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    let style = probe.style();
    for (name, value) in [
        ("display", "none"),
        ("forced-color-adjust", "none"),
        ("color", "AccentColor"),
    ] {
        style
            .set_property_with_priority(name, value, "important")
            .ok()?;
    }
    read_accent(&style.get_property_value("color").ok()?, || {
        document.body()?.append_child(&probe).ok()?;
        let color = window
            .get_computed_style(&probe)
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("color").ok());
        probe.remove();
        color
    })
}

/// An unsupported declaration would otherwise yield inherited page text.
/// CSSOM serializes sRGB as comma-separated rgb() or rgba(). A completely
/// transparent result supplies no visible accent. Other accents are opaque.
fn read_accent(declared: &str, computed: impl FnOnce() -> Option<String>) -> Option<Color> {
    if !declared.eq_ignore_ascii_case("AccentColor") {
        return None;
    }
    let value = computed()?;
    let (function, channels) = value.strip_suffix(')')?.split_once('(')?;
    let mut channels = channels.split(',').map(str::trim);
    let r = channels.next()?.parse().ok()?;
    let g = channels.next()?.parse().ok()?;
    let b = channels.next()?.parse().ok()?;
    match function {
        "rgb" => {}
        "rgba" => {
            let alpha = channels.next()?.parse::<f64>().ok()?;
            if !(alpha > 0.0 && alpha <= 1.0) {
                return None;
            }
        }
        _ => return None,
    }
    channels.next().is_none().then_some(Color::rgb(r, g, b))
}

#[cfg(test)]
#[path = "web_appearance_tests.rs"]
mod tests;
