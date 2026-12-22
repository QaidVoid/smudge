//! Browser accent and contrast reports for the app's window.

use smudge_core::geometry::Color;
#[cfg(target_arch = "wasm32")]
use winit::event_loop::EventLoopProxy;

#[cfg(target_arch = "wasm32")]
use crate::backend::PlatformEvent;
#[cfg(target_arch = "wasm32")]
use crate::web_clipboard::Listener;
#[cfg(target_arch = "wasm32")]
use smudge_core::app::App;

/// Sets both preferences before the first frame. Each listener stands on
/// its own so a missing media query never prevents an accent refresh.
#[cfg(target_arch = "wasm32")]
pub(crate) fn watch(app: &mut App, proxy: &EventLoopProxy<PlatformEvent>) -> Vec<Listener> {
    let Some(window) = web_sys::window() else {
        return Vec::new();
    };
    app.set_system_accent(accent());
    let mut listeners = Vec::with_capacity(3);
    if let Ok(Some(query)) = window.match_media("(prefers-contrast: more)") {
        app.set_system_contrast(query.matches());
        let report = proxy.clone();
        let current = query.clone();
        if let Ok(listener) = Listener::new(query.as_ref(), "change", false, move |_| {
            let _ = report.send_event(PlatformEvent::ContrastChanged(current.matches()));
        }) {
            listeners.push(listener);
        }
    }
    let focus = proxy.clone();
    if let Ok(listener) = Listener::new(window.as_ref(), "focus", false, move |_| {
        let _ = focus.send_event(PlatformEvent::RefreshAccent);
    }) {
        listeners.push(listener);
    }
    if let Some(document) = window.document() {
        let visibility = proxy.clone();
        let page = document.clone();
        if let Ok(listener) =
            Listener::new(document.as_ref(), "visibilitychange", false, move |_| {
                if !page.hidden() {
                    let _ = visibility.send_event(PlatformEvent::RefreshAccent);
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
