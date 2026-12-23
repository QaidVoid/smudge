//! Mirrors docs/guide/ads.md: its Rust samples, held as modules.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
//! The allows hold what page text may carry without a compiler's
//! blessing, so page edits trip this check only for real API drift.
#![allow(dead_code)]

mod setup {
    use smudge::prelude::*;
    use smudge_ads::{AdsConfig, AdsState, ContentRating};

    fn home() -> impl IntoElement {
        smudge_ads::start(AdsConfig::new().max_content_rating(ContentRating::General));
        let ads = smudge_ads::state();
        label(move || {
            String::from(match ads.get() {
                AdsState::Ready => "Ads help to pay for this app",
                AdsState::Blocked(_) => "There are no ads right now",
                _ => "One moment",
            })
        })
    }
}

mod options {
    use smudge::prelude::*;
    use smudge_ads::PrivacyOptionsError;

    fn privacy_settings() -> impl IntoElement {
        let required = smudge_ads::privacy_options_required();
        let problem = RwSignal::new("");
        let shown = problem.clone();
        let open = move || {
            let problem = problem.clone();
            smudge_ads::show_privacy_options(move |end| {
                problem.set(match end {
                    Ok(()) | Err(PrivacyOptionsError::AlreadyOpen) => "",
                    Err(_) => "This did not open. Check the network and try again.",
                });
            });
        };
        column()
            .child(show(
                move || required.get(),
                move || button("Privacy choices for ads").on_press(open.clone()),
            ))
            .child(label(move || String::from(shown.get())))
    }
}

mod trying {
    use smudge_ads::AdsConfig;

    fn config() -> AdsConfig {
        AdsConfig::new()
            .test_device("33BE2250B43518CCDA7DE426D04EE231")
            .test_in_eea()
    }
}
