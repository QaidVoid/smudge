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

mod between {
    use smudge::prelude::*;
    use smudge_ads::{Interstitial, ShowEvent};

    /// Runs once, when the app starts.
    fn ad_between_levels() -> Interstitial {
        smudge_ads::interstitial("ca-app-pub-3940256099942544/1033173712")
    }

    fn level_done(
        ad: Interstitial,
        level: u32,
        set_muted: WriteSignal<bool>,
        next_level: impl Fn() + Clone + 'static,
    ) -> impl IntoElement {
        button("Next level").on_press(move || {
            if !level.is_multiple_of(3) {
                return next_level();
            }
            let (set_muted, go_on) = (set_muted.clone(), next_level.clone());
            let shown = ad.show(move |event| match event {
                ShowEvent::Shown => set_muted.set(true),
                _ => {
                    set_muted.set(false);
                    go_on();
                }
            });
            if shown.is_err() {
                next_level();
            }
        })
    }
}

mod reward {
    use smudge::prelude::*;
    use smudge_ads::Rewarded;

    /// Runs once, when the app starts.
    fn ad_for_coins(coins: RwSignal<i32>) -> Rewarded {
        smudge_ads::rewarded("ca-app-pub-3940256099942544/5224354917", move |reward| {
            coins.update(|coins| *coins += reward.amount);
        })
    }

    fn more_coins(ad: Rewarded) -> impl IntoElement {
        let ready = ad.is_ready();
        show(
            move || ready.get(),
            move || {
                let ad = ad.clone();
                button("Watch an ad for 10 coins").on_press(move || {
                    let _ = ad.show(|_| {});
                })
            },
        )
    }
}

mod introduced {
    use smudge::prelude::*;
    use smudge_ads::{RewardedInterstitial, reward_intro};

    fn bonus(ad: RewardedInterstitial, go_on: impl Fn() + Clone + 'static) -> impl IntoElement {
        let offer = label("Watch a short ad and start the next level with 10 coins more?");
        reward_intro(offer, button("Watch the ad"), button("No, thanks"), move |choice| {
            let ended = go_on.clone();
            let shows = choice.is_some_and(|introduced| {
                let hear = move |event| {
                    if event != smudge_ads::ShowEvent::Shown {
                        ended();
                    }
                };
                ad.show(introduced, hear).is_ok()
            });
            if !shows {
                go_on();
            }
        })
        .gap(px(8.0))
    }
}

mod open {
    use smudge::prelude::*;
    use smudge_ads::{AppOpen, ShowEvent};

    fn ads_at_return(set_muted: WriteSignal<bool>) -> AppOpen {
        smudge_ads::app_open("ca-app-pub-3940256099942544/9257395921", move |event| {
            set_muted.set(event == ShowEvent::Shown);
        })
    }
}

mod loading {
    use smudge::prelude::*;
    use smudge_ads::AppOpen;

    fn loading(ad: &AppOpen) -> impl IntoElement {
        ad.show_while_loading();
        label("One moment")
    }
}

mod banners {
    use smudge::prelude::*;
    use smudge_ads::{BannerSize, banner, banner_view};

    fn page(content: impl IntoElement) -> impl IntoElement {
        let ad = banner("ca-app-pub-3940256099942544/9214589741", BannerSize::Anchored);
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .child(scroll(content).grow(1.0))
            .child(banner_view(&ad))
    }
}

mod collapsible {
    use smudge_ads::{Banner, BannerEdge, collapsible_banner};

    fn bottom_ad() -> Banner {
        collapsible_banner("ca-app-pub-3940256099942544/9214589741", BannerEdge::Bottom)
    }
}

mod lists {
    use std::rc::Rc;

    use smudge::prelude::*;
    use smudge::widgets::virtual_list_keyed;
    use smudge_ads::{Banner, banner_view, inline_banner};

    fn news(titles: RwSignal<Vec<String>>) -> impl IntoElement {
        let ads: Rc<[Banner]> = (0..10)
            .map(|_| inline_banner("ca-app-pub-3940256099942544/9214589741", 250))
            .collect();
        virtual_list_keyed(
            move || (0..titles.read(Vec::len)).collect(),
            |row| *row,
            60.0,
            move |row| match ads.get(row / 20) {
                Some(ad) if row % 20 == 10 => banner_view(ad),
                _ => label(format!("Row {row}")).into_any(),
            },
        )
    }
}

mod native {
    use smudge::prelude::*;
    use smudge_ads::{NativeAdLayout, native_ad, native_ad_view};

    fn between_two_articles() -> impl IntoElement {
        let unit = "ca-app-pub-3940256099942544/2247696110";
        let ad = native_ad(unit, NativeAdLayout::Card).label("Ad");
        native_ad_view(&ad)
    }
}

mod server {
    use smudge_ads::Rewarded;

    /// `id` comes from the server, which made it for the account that signed in.
    fn signed_in(ad: &Rewarded, id: String) {
        ad.set_server_data(id, "");
    }

    fn signed_out(ad: &Rewarded) {
        ad.set_server_data("", "");
    }
}
