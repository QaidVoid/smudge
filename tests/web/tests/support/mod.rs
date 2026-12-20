//! Waits for the browser to present frames and deliver results.

use std::cell::Cell;

use js_sys::Promise;
use wasm_bindgen_futures::JsFuture;
use web_sys::Window;

async fn next_frame(window: &Window) {
    JsFuture::from(Promise::new(&mut |resolve, _| {
        window
            .request_animation_frame(&resolve)
            .expect("request an animation frame");
    }))
    .await
    .expect("receive an animation frame");
}

/// Checks `missing` after each animation frame until it names nothing, for at
/// most 120 frames, and returns what it still names then.
pub(super) async fn wait_for(
    window: &Window,
    mut missing: impl FnMut() -> Vec<&'static str>,
) -> Vec<&'static str> {
    let mut left = Vec::new();
    for _ in 0..120 {
        next_frame(window).await;
        left = missing();
        if left.is_empty() {
            break;
        }
    }
    left
}

/// Waits until the presentation count exceeds `previous`, not just until
/// the page receives an animation callback.
pub(super) async fn wait_for_present(window: &Window, frames: &Cell<u32>, previous: u32) {
    let left = wait_for(window, || {
        if frames.get() > previous {
            Vec::new()
        } else {
            vec!["a new frame"]
        }
    })
    .await;
    assert!(left.is_empty(), "the app did not present a new frame");
}
