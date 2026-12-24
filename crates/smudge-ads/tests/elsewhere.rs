//! What the banners do on a system without ads.
#![cfg(not(target_os = "android"))]

use smudge_ads::{BannerSize, banner, banner_view};
use smudge_core::geometry::Color;
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_test::Harness;

#[test]
fn a_banner_leaves_no_room_and_no_gap() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        let ad = banner("ca-app-pub-1/2", BannerSize::Standard);
        let red = panel().height(pct(100.0)).background(Color::rgb(255, 0, 0));
        panel()
            .row()
            .gap(px(10.0))
            .width(pct(100.0))
            .height(pct(100.0))
            .child(banner_view(&ad))
            .child(red.grow(1.0))
    });
    harness.settle();
    for x in [0, 99] {
        assert_eq!(harness.pixel(x, 50), Some([255, 0, 0, 255]));
    }
}
