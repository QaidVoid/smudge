use smudge_core::element::IntoElement;
use smudge_core::geometry::Color;
use smudge_core::style::{Edges, pct, px};
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{
    Banner, BannerEdge, BannerSize, banner, banner_view, collapsible_banner, inline_banner,
};
use crate::full_screen::tests::{UNIT, ok};
use crate::tests::{LOG, Phone, is_quiet};

/// Says that the slot of a place has a new width.
const PLACED: u8 = 9;

fn place(banner: &Banner) -> u32 {
    banner.place.number
}

#[test]
fn a_banner_loads_once_it_is_in_the_layout() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| banner(UNIT, BannerSize::Anchored));
    assert!(is_quiet());
    phone.event(PLACED, place(&ad), "");
    let message = phone.answer("load", ok());
    assert_eq!(message[0], 4);
    assert_eq!(message[5..9], place(&ad).to_le_bytes());
    assert_eq!(&message[9..], UNIT.as_bytes());
    assert!(is_quiet());
}

#[test]
fn a_new_width_gets_a_new_ad_and_lets_the_old_one_go_once() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| banner(UNIT, BannerSize::Anchored));
    let other = phone.app(|| banner(UNIT, BannerSize::Standard));
    phone.event(PLACED, place(&ad), "");
    let old = phone.brings();
    phone.event(PLACED, place(&other), "");
    phone.brings();
    phone.event(PLACED, place(&ad), "");
    phone.drops(old);
    let new = phone.brings();
    assert_ne!(old, new);
    assert!(is_quiet());
    phone.app(|| drop(ad));
    phone.drops(new);
    assert!(is_quiet());
}

#[test]
fn a_banner_that_waits_after_a_failure_keeps_waiting_at_a_new_width() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| collapsible_banner(UNIT, BannerEdge::Bottom));
    phone.event(PLACED, place(&ad), "");
    phone.answer("load", crate::Answer::Failed(String::from("no edge")));
    LOG.with_borrow_mut(|log| {
        assert_eq!(
            log.pop().as_deref(),
            Some("no ad for ca-app-pub-1/2, because no edge")
        );
    });
    phone.event(PLACED, place(&ad), "");
    assert!(is_quiet());
    phone.waits(60);
    phone.brings();
}

#[test]
fn a_change_of_the_consent_empties_a_banner_and_fills_it_again() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| banner(UNIT, BannerSize::Anchored));
    phone.event(PLACED, place(&ad), "");
    let old = phone.brings();
    phone.tap();
    phone.says("options", true, true, "");
    phone.drops(old);
    phone.brings();
    assert!(is_quiet());
}

#[test]
fn what_shows_a_banner_keeps_its_ad() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| banner(UNIT, BannerSize::Anchored));
    phone.event(PLACED, place(&ad), "");
    let number = phone.brings();
    let view = phone.app(|| banner_view(&ad));
    phone.app(|| drop(ad));
    assert!(is_quiet());
    phone.app(|| drop(view));
    phone.drops(number);
}

/// Returns the pixels of the page that a red box around `ad` takes, in the first
/// picture.
fn first_picture(ad: impl FnOnce() -> Banner) -> [Vec<u32>; 2] {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        let red = panel().background(Color::rgb(255, 0, 0));
        panel().column().child(red.child(banner_view(&ad())))
    });
    harness.frame();
    let red = |x, y| harness.pixel(x, y) == Some([255, 0, 0, 255]);
    [
        (0..200).filter(|x| red(*x, 5)).collect(),
        (0..200).filter(|y| red(5, *y)).collect(),
    ]
}

#[test]
fn a_fixed_size_has_its_height_at_once_and_is_no_wider_than_the_page() {
    let [columns, rows] = first_picture(|| banner(UNIT, BannerSize::Standard));
    assert_eq!(columns, Vec::from_iter(0..200));
    assert_eq!(rows, Vec::from_iter(0..50));
}

#[test]
fn a_banner_of_an_invalid_unit_is_empty() {
    let mut phone = Phone::ready();
    let inline = phone.app(|| inline_banner(UNIT, 250));
    let [ad, invalid] = [UNIT, "banner"].map(|unit| {
        let make = || banner(unit, BannerSize::Standard);
        phone.app(make)
    });
    assert_eq!(ad.view, Some(format!("{} 1 0 0", place(&ad))));
    assert_eq!(inline.view, Some(format!("{} 0 0 250", place(&inline))));
    assert_eq!(invalid.view, None);
    let rows = first_picture(|| banner("banner", BannerSize::Standard));
    assert_eq!(rows, [[], []]);
}

/// Returns the rows of a page of 200 by 200 that show a banner at its bottom.
fn rows(harness: &Harness) -> Vec<u32> {
    let is_banner = |y: &u32| harness.pixel(5, *y) == Some([255, 0, 0, 255]);
    (0..200).filter(is_banner).collect()
}

#[test]
fn a_banner_leaves_while_the_keyboard_is_open() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        let ad = banner(UNIT, BannerSize::Anchored);
        let red = panel().background(Color::rgb(255, 0, 0)).shrink(0.0);
        panel()
            .column()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .child(panel().height(px(400.0)).shrink(1.0).grow(1.0))
            .child(red.child(banner_view(&ad)))
            .into_any()
    });
    harness.settle();
    let bars = Edges {
        bottom: 20.0,
        ..Edges::all(0.0)
    };
    harness.app().set_insets(bars, 0.0);
    harness.settle();
    assert_eq!(rows(&harness), Vec::from_iter(120..180));
    harness.app().set_insets(bars, 80.0);
    harness.settle();
    assert_eq!(rows(&harness), []);
    harness.app().set_insets(bars, 0.0);
    harness.settle();
    assert_eq!(rows(&harness), Vec::from_iter(120..180));
}

#[test]
fn an_ad_outlives_the_row_that_shows_it() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| inline_banner(UNIT, 250));
    phone.event(PLACED, place(&ad), "");
    let number = phone.brings();
    for _ in 0..3 {
        let row = phone.app(|| banner_view(&ad));
        phone.app(|| drop(row));
    }
    assert!(is_quiet());
    phone.app(|| drop(ad));
    phone.drops(number);
}

#[test]
fn a_banner_in_a_list_stays_while_the_keyboard_is_open() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        let red = panel().background(Color::rgb(255, 0, 0)).shrink(0.0);
        let ad = inline_banner(UNIT, 250);
        panel().column().child(red.child(banner_view(&ad)))
    });
    harness.app().set_insets(Edges::all(0.0), 80.0);
    harness.settle();
    assert_eq!(rows(&harness), Vec::from_iter(0..60));
}
