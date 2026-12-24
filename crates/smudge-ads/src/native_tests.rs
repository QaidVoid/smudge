use smudge_core::element::IntoElement;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::{NativeAd, NativeAdLayout, native_ad, native_ad_view};
use crate::full_screen::tests::{UNIT, ok};
use crate::tests::{Phone, is_quiet};

/// Says that the slot of a place has a new width.
const PLACED: u8 = 9;

/// Says that an ad did not load or cannot show.
const NOT_LOADED: u8 = 2;

/// Shows an ad below a text size of its own.
fn page(phone: &mut Phone, ad: &NativeAd) {
    let ad = ad.clone();
    phone.open_page(move || {
        let view = native_ad_view(&ad);
        panel().font_size(20.0).child(view).into_any()
    });
}

/// Returns the colors, the lengths and the label in what Java reads.
fn read(look: &[u8]) -> (Vec<u32>, Vec<f32>, String) {
    let words: Vec<_> = look[..40]
        .chunks(4)
        .map(|word| <[u8; 4]>::try_from(word).expect("four bytes"))
        .collect();
    let label = String::from_utf8(look[40..].to_vec()).expect("a text");
    let colors = words[..6].iter().copied().map(u32::from_le_bytes);
    let lengths = words[6..].iter().copied().map(f32::from_le_bytes);
    (colors.collect(), lengths.collect(), label)
}

#[test]
fn a_native_ad_loads_with_the_looks_of_its_place() {
    let mut phone = Phone::ready();
    phone.harness.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root { --surface: #010203; --accent: #0a0b0c; --radius-medium: 7px; \
         --space-small: 3px; --space-medium: 11px; }",
    ));
    let ad = phone.app(|| native_ad(UNIT, NativeAdLayout::Card).label(" Anzeige "));
    page(&mut phone, &ad);
    assert!(is_quiet());
    phone.event(PLACED, ad.place.number, "");
    let message = phone.answer("load", ok());
    assert_eq!(message[0], 5);
    assert_eq!(message[5..9], ad.place.number.to_le_bytes());
    let (look, unit) = message[13..].split_at(message[9].into());
    assert_eq!(unit, UNIT.as_bytes());
    let (colors, lengths, label) = read(look);
    assert_eq!((colors[0], colors[3]), (0xff01_0203, 0xff0a_0b0c));
    assert_eq!(lengths, [7.0, 3.0, 11.0, 20.0]);
    assert_eq!(label, "Anzeige");
}

#[test]
fn a_change_of_the_theme_reaches_the_ad_that_shows() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| native_ad(UNIT, NativeAdLayout::Row));
    page(&mut phone, &ad);
    phone.event(PLACED, ad.place.number, "");
    phone.brings();
    phone.harness.settle();
    assert!(is_quiet());
    phone
        .harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", ":root { --text: #112233; }"));
    phone.harness.settle();
    let message = phone.answer("look", ok());
    assert_eq!(message[..4], ad.place.number.to_le_bytes());
    let (colors, _, label) = read(&message[4..]);
    assert_eq!((colors[1], label.as_str()), (0xff11_2233, "Ad"));
    assert!(is_quiet());
}

#[test]
fn the_label_is_never_empty() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| native_ad(UNIT, NativeAdLayout::Row));
    assert_eq!(ad.clone().label(" ").label, "Ad");
    assert_eq!(ad.label("Sponsored").label, "Sponsored");
}

#[test]
fn each_layout_has_its_view_and_an_invalid_unit_has_none() {
    let mut phone = Phone::ready();
    let make = |unit, layout| move || native_ad(unit, layout);
    let [row, card] =
        [NativeAdLayout::Row, NativeAdLayout::Card].map(|layout| phone.app(make(UNIT, layout)));
    assert_eq!(row.view, Some(format!("{} 0", row.place.number)));
    assert_eq!(card.view, Some(format!("{} 1", card.place.number)));
    assert_eq!(phone.app(make("ad", NativeAdLayout::Row)).view, None);
}

#[test]
fn a_view_keeps_its_native_ad() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| native_ad(UNIT, NativeAdLayout::Card));
    phone.event(PLACED, ad.place.number, "");
    let number = phone.brings();
    let view = phone.app(|| native_ad_view(&ad));
    phone.app(|| drop(ad));
    assert!(is_quiet());
    phone.app(|| drop(view));
    phone.drops(number);
}

#[test]
fn a_native_ad_leaves_no_gap_where_there_are_no_ads() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        let red = panel()
            .height(px(20.0))
            .background(smudge_core::geometry::Color::rgb(255, 0, 0));
        let ad = native_ad("no unit", NativeAdLayout::Card);
        let page = panel().column().gap(px(10.0));
        page.child(native_ad_view(&ad)).child(red)
    });
    harness.settle();
    assert_eq!(harness.pixel(0, 0), Some([255, 0, 0, 255]));
}

#[test]
fn each_refused_ad_makes_the_place_wait_longer() {
    let mut phone = Phone::ready();
    let ad = phone.app(|| native_ad(UNIT, NativeAdLayout::Row));
    phone.event(PLACED, ad.place.number, "");
    for pause in [60, 120, 240] {
        let number = phone.loads();
        phone.event(NOT_LOADED, number, "a video");
        phone.event(PLACED, ad.place.number, "");
        phone.waits(pause - 1);
        assert!(is_quiet());
        phone.waits(1);
    }
    phone.brings();
}
