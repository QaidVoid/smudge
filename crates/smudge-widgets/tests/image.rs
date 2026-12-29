//! Tests for the image widget.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::geometry::{Color, Corners, PixelRect, Size};
use smudge_core::image::Image;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, Edges, px};
use smudge_core::theme::ColorScheme;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_widgets::{ImageSizeExt, image};

/// A `seed`ed four by four gradient with a translucent band, so the painted
/// pixels exercise sampling and premultiplied blending.
fn gradient(seed: u8) -> Image {
    let mut pixels = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4u32 {
        for x in 0..4u32 {
            let alpha: u32 = if y % 3 == 0 { 128 } else { 255 };
            let premultiply = |channel: u32| ((channel * alpha + 127) / 255) as u8;
            pixels.push(premultiply(u32::from(seed).wrapping_add(x * 40) % 256));
            pixels.push(premultiply(((y * 255) / 3).min(255)));
            pixels.push(90);
            pixels.push(alpha as u8);
        }
    }
    Image::from_premultiplied_rgba(4, 4, pixels).expect("the gradient fills the buffer")
}

#[test]
fn swapping_the_source_repaints_only_the_image() {
    let source = RwSignal::new(None);
    let set = source.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().child(image(move || set.get()).width(px(4.0)).height(px(4.0)))
    });
    harness.frame();
    harness.settle();

    source.set(Some(gradient(0)));
    let second = harness.frame();
    assert!(!second.full, "a source swap repaints the image's rect only");
    assert_eq!(
        second.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        }],
        "the image measures as its pixel size divided by the scale"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn an_empty_source_paints_nothing() {
    let source = RwSignal::new(None);
    let set = source.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().child(image(move || set.get()).width(px(4.0)).height(px(4.0)))
    });
    let first = harness.frame();
    assert!(first.full, "the first frame repaints the whole surface");
    let mut blank = Harness::new(40.0, 40.0, 1.0, || {
        panel().child(panel().width(px(4.0)).height(px(4.0)))
    });
    blank.frame();
    harness.assert_matches(&blank);

    let after = harness.frame();
    assert!(
        after.damage.is_empty() && after.nodes_painted == 0,
        "an empty source paints nothing, so an idle frame costs no node"
    );
}

#[test]
fn the_image_fills_the_content_box_inside_a_painted_background_and_border() {
    // An image with padding, a border and a background must paint like a
    // panel with the same box around an image that fills the content box,
    // rounded concentrically: 10 less the 5 pixels of border and padding.
    let picture = gradient(30);
    let mut harness = Harness::new(40.0, 40.0, 1.0, {
        let picture = picture.clone();
        move || {
            panel().align_items(Align::Start).child(
                image(Some(picture))
                    .width(px(26.0))
                    .height(px(22.0))
                    .padding(px(3.0))
                    .border(2.0)
                    .border_color(Color::rgb(20, 40, 200))
                    .background(Color::rgb(200, 180, 20))
                    .corner_radius(10.0),
            )
        }
    });
    harness.frame();
    let mut expected = Harness::new(40.0, 40.0, 1.0, move || {
        panel().align_items(Align::Start).child(
            panel()
                .align_items(Align::Start)
                .padding(px(3.0))
                .border(2.0)
                .border_color(Color::rgb(20, 40, 200))
                .background(Color::rgb(200, 180, 20))
                .corner_radius(10.0)
                .child(
                    image(Some(picture))
                        .width(px(16.0))
                        .height(px(12.0))
                        .corner_radius(5.0),
                ),
        )
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn each_image_corner_rounds_by_its_own_radius_inside_the_box() {
    // Each corner of the image is its own corner radius less the 5 pixels of
    // border and padding beside it, and square where that leaves nothing.
    let picture = gradient(60);
    let radii = |top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32| Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    };
    let boxed = move |source: Option<Image>| {
        Harness::new(40.0, 40.0, 1.0, move || {
            panel().align_items(Align::Start).child(
                image(source)
                    .width(px(26.0))
                    .height(px(22.0))
                    .padding(px(3.0))
                    .border(2.0)
                    .border_color(Color::rgb(20, 40, 200))
                    .background(Color::rgb(200, 180, 20))
                    .corner_radii(radii(0.0, 6.0, 10.0, 14.0)),
            )
        })
    };
    let mut harness = boxed(Some(picture.clone()));
    harness.frame();
    let mut empty = boxed(None);
    empty.frame();
    // The content box runs from (5, 5) to (21, 17). Its square top left
    // corner shows the image, and its bottom corners, rounded by 9 and 5, do
    // not.
    assert_ne!(
        harness.pixel(5, 5),
        empty.pixel(5, 5),
        "the image fills its square corner"
    );
    assert_eq!(
        harness.pixel(5, 16),
        empty.pixel(5, 16),
        "the image leaves its rounded corner to the box"
    );
    assert_eq!(
        harness.pixel(20, 16),
        empty.pixel(20, 16),
        "the image leaves its bottom right corner, rounded by 5, to the box"
    );
    let mut expected = Harness::new(40.0, 40.0, 1.0, move || {
        panel().align_items(Align::Start).child(
            panel()
                .align_items(Align::Start)
                .padding(px(3.0))
                .border(2.0)
                .border_color(Color::rgb(20, 40, 200))
                .background(Color::rgb(200, 180, 20))
                .corner_radii(radii(0.0, 6.0, 10.0, 14.0))
                .child(
                    image(Some(picture))
                        .width(px(16.0))
                        .height(px(12.0))
                        .corner_radii(radii(0.0, 1.0, 5.0, 9.0)),
                ),
        )
    });
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn one_fixed_axis_keeps_the_aspect_ratio() {
    let wide = || {
        Image::from_premultiplied_rgba(40, 20, vec![255; 40 * 20 * 4])
            .expect("the pixels fill the buffer")
    };
    let harness_with = |element: smudge_core::element::Element<smudge_widgets::ImageView>| {
        let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
            panel().align_items(Align::Start).child(element)
        });
        harness.frame();
        harness.layout_dump()
    };
    let dump = harness_with(image(Some(wide())).width(px(100.0)));
    assert!(
        dump.contains("ImageView [0, 0, 100, 50]"),
        "a fixed width derives the height:\n{dump}"
    );
    let dump = harness_with(image(Some(wide())).height(px(30.0)));
    assert!(
        dump.contains("ImageView [0, 0, 60, 30]"),
        "a fixed height derives the width:\n{dump}"
    );
    let dump = harness_with(image(Some(wide())).width(px(100.0)).height(px(10.0)));
    assert!(
        dump.contains("ImageView [0, 0, 100, 10]"),
        "two fixed axes stretch:\n{dump}"
    );
}

#[test]
fn the_image_measures_against_the_window_scale() {
    // A four by four image with no size of its own measures as two logical
    // pixels at scale 2, so one image pixel still lands on one device pixel:
    // the node's rectangle says so, and a swap between two of these images
    // damages exactly those four device pixels.
    let source = RwSignal::new(Some(gradient(0)));
    let set = source.clone();
    let mut harness = Harness::new(40.0, 40.0, 2.0, move || {
        panel()
            .align_items(Align::Start)
            .child(image(move || set.get()))
    });
    harness.frame();
    let dump = harness.layout_dump();
    assert!(
        dump.contains("ImageView [0, 0, 2, 2]"),
        "the image measures two logical pixels at scale 2:\n{dump}"
    );
    source.set(Some(gradient(200)));
    let second = harness.frame();
    assert!(
        !second.full,
        "a swap between same-size images repaints only"
    );
    assert_eq!(
        second.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        }],
        "four image pixels cover four device pixels at scale 2"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn scaled_pixels_measure_and_relayout_at_their_natural_size() {
    let pixels = gradient(0);
    let source = RwSignal::new(Some(pixels.clone().with_natural_size(16, 12)));
    let read = source.clone();
    let mut harness = Harness::new(40.0, 40.0, 2.0, move || {
        panel()
            .align_items(Align::Start)
            .child(image(move || read.get()))
    });
    harness.frame();
    let dump = harness.layout_dump();
    assert!(dump.contains("ImageView [0, 0, 8, 6]"), "{dump}");

    source.set(Some(pixels.with_natural_size(24, 20)));
    assert!(harness.frame().layout_ran);
    let dump = harness.layout_dump();
    assert!(dump.contains("ImageView [0, 0, 12, 10]"), "{dump}");
    harness.assert_matches_full_repaint();

    let replacement = Image::from_premultiplied_rgba(2, 2, vec![255; 16])
        .expect("four pixels fill the buffer")
        .with_natural_size(24, 20);
    source.set(Some(replacement));
    let frame = harness.frame();
    assert!(!frame.layout_ran);
    assert!(!frame.damage.is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn one_fixed_axis_keeps_the_aspect_ratio_of_the_content_box() {
    // The fixed width includes the padding and the border, so the content
    // box is 100 less 2 * (10 + 2) = 76 wide, and the image's 2:1 ratio
    // makes it 38 tall inside 24 pixels of insets.
    let wide = Image::from_premultiplied_rgba(40, 20, vec![255; 40 * 20 * 4])
        .expect("the pixels fill the buffer");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(
            image(Some(wide))
                .width(px(100.0))
                .padding(px(10.0))
                .border(2.0),
        )
    });
    harness.frame();
    let dump = harness.layout_dump();
    assert!(
        dump.contains("ImageView [0, 0, 100, 62]"),
        "the padded content box keeps the image's aspect ratio:\n{dump}"
    );
}

#[test]
fn an_image_in_a_stretching_column_keeps_its_aspect_ratio() {
    // A column stretches its children across its width by default. The
    // stretched width counts as fixed, so the height follows the ratio
    // instead of staying at the image's pixel height.
    let wide = Image::from_premultiplied_rgba(40, 20, vec![255; 40 * 20 * 4])
        .expect("the pixels fill the buffer");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel()
            .column()
            .child(panel().column().width(px(120.0)).child(image(Some(wide))))
    });
    harness.frame();
    let dump = harness.layout_dump();
    assert!(
        dump.contains("ImageView [0, 0, 120, 60]"),
        "the stretched image keeps its aspect ratio:\n{dump}"
    );
}

#[test]
fn a_theme_switch_recolors_the_same_image_without_layout_or_reloading() {
    use std::cell::Cell;
    use std::rc::Rc;

    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::theme::{ColorToken, Theme};
    use smudge_widgets::ImageExt;

    let source = Image::from_straight_rgba(2, 2, [30, 90, 180, 255].repeat(4))
        .expect("four pixels fill the buffer");
    let source_id = source.id();
    let reads = Rc::new(Cell::new(0));
    let read = reads.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().child(
            image(move || {
                read.set(read.get() + 1);
                Some(source.clone())
            })
            .width(px(8.0))
            .height(px(8.0))
            .tint(ColorToken::ACCENT),
        )
    });
    harness.frame();
    let initial_reads = reads.get();
    assert_eq!(initial_reads, 1);
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
        (ColorScheme::Light, Theme::light()),
    ] {
        let color = theme.color(ColorToken::ACCENT);
        harness.app().set_color_scheme(Some(scheme));
        let frame = harness.frame();
        assert!(!frame.layout_ran);
        assert_eq!(harness.pixel(4, 4), Some([color.r, color.g, color.b, 255]));
        assert_eq!(reads.get(), initial_reads);
        let output = harness.app().frame();
        let images: Vec<_> = output
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Image { image, tint, .. }) => Some((image.id(), *tint)),
                _ => None,
            })
            .collect();
        assert_eq!(images, [(source_id, Some(color))]);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_reactive_tint_repaints_without_layout_and_keeps_source_pixels() {
    use smudge_core::theme::ColorValue;
    use smudge_widgets::ImageExt;

    let tint = RwSignal::new(ColorValue::from(Color::rgb(210, 40, 70)));
    let read = tint.clone();
    let source = Image::from_straight_rgba(1, 1, vec![30, 90, 180, 255])
        .expect("one pixel fills the buffer");
    let original = source.clone();
    let mut harness = Harness::new(40.0, 40.0, 1.0, move || {
        panel().child(
            image(Some(source))
                .width(px(8.0))
                .height(px(8.0))
                .tint(move || read.get()),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(4, 4), Some([210, 40, 70, 255]));
    tint.set(Color::rgb(40, 180, 90).into());
    let frame = harness.frame();
    assert!(!frame.layout_ran);
    assert!(!frame.damage.is_empty());
    assert_eq!(harness.pixel(4, 4), Some([40, 180, 90, 255]));
    assert_eq!(original.pixels(), &[30, 90, 180, 255]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_bound_natural_size_measures_without_pixels_and_in_place_of_theirs() {
    let (source, size) = (RwSignal::new(None), RwSignal::new(None));
    let (pixels, bound) = (source.clone(), size.clone());
    let drawn: Rc<RefCell<Vec<(u32, u32)>>> = Rc::default();
    let report = Rc::clone(&drawn);
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        let report = Rc::clone(&report);
        panel().align_items(Align::Start).child(
            image(move || pixels.get())
                .natural_size(move || bound.get())
                .on_drawn_size(move |width, height| report.borrow_mut().push((width, height)))
                .background(Color::BLACK),
        )
    });
    harness.frame();
    assert!(drawn.borrow().is_empty(), "an empty image is not drawn");
    size.set(Some((20, 10)));
    harness.frame();
    assert_eq!(*drawn.borrow(), [(20, 10)]);
    source.set(Some(gradient(0)));
    let report = harness.frame();
    assert_eq!(report.damage[0].width, 20, "the pixels stretch");
    assert_eq!(drawn.borrow().len(), 1);
    harness.assert_matches_full_repaint();
}

#[test]
fn the_drawn_size_follows_the_content_box_and_the_scale() {
    let padding = RwSignal::new(0.0);
    let bound = padding.clone();
    let drawn: Rc<RefCell<Vec<(u32, u32)>>> = Rc::default();
    let report = Rc::clone(&drawn);
    let mut harness = Harness::new(60.0, 60.0, 1.0, move || {
        let (bound, report) = (bound.clone(), Rc::clone(&report));
        panel().align_items(Align::Start).child(
            image(None)
                .on_drawn_size(move |width, height| report.borrow_mut().push((width, height)))
                .width(px(30.0))
                .height(px(20.0))
                .padding_edges(move || Edges::all(bound.get())),
        )
    });
    harness.frame();
    padding.set(5.0);
    harness.frame();
    harness.frame();
    assert_eq!(*drawn.borrow(), [(30, 20), (20, 10)]);
    harness.app().set_viewport(Size::new(60.0, 60.0), 1.25);
    harness.settle();
    assert_eq!(drawn.borrow().last(), Some(&(25, 13)), "rounded up");
}
