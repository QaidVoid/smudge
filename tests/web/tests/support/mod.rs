//! Waits for the browser to present a frame.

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

/// Waits until the presentation count exceeds `previous`, not just until
/// the page receives an animation callback.
pub(super) async fn wait_for_present(window: &Window, frames: &Cell<u32>, previous: u32) {
    for _ in 0..120 {
        next_frame(window).await;
        if frames.get() > previous {
            return;
        }
    }
    panic!("the app did not present a new frame");
}
