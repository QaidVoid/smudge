//! An app that asks for consent and says how far its ads are.

#![forbid(unsafe_code)]

use smudge::prelude::*;

smudge::android_main!(main);

/// Opens the window.
pub fn main() -> Result<(), PlatformError> {
    run(WindowOptions::new("Ads", Size::new(320.0, 160.0)), || {
        smudge_ads::start(smudge_ads::AdsConfig::new());
        let state = smudge_ads::state();
        column()
            .child(label(move || format!("{:?}", state.get())))
            .child(button("Privacy").on_press(|| smudge_ads::show_privacy_options(|_| {})))
            .into_any()
    })
}
