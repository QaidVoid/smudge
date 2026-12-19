use smudge_core::geometry::Size;
use smudge_core::widget::panel;
use smudge_test::Harness;

use super::tests::{TestImageFile, in_app, load_and_wait, wait_for_images, wake_when_done};
use super::*;

const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4"><rect width="8" height="4" fill="#ff0000" opacity=".5"/></svg>"##;

#[test]
fn a_scaled_svg_keeps_its_aspect_ratio_and_reuses_pixels_at_a_previous_scale() {
    let file = TestImageFile::new(SVG);
    let viewport = Size {
        width: 20.0,
        height: 20.0,
    };
    let mut harness = Harness::new(viewport.width, viewport.height, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let source = in_app(&mut harness, || load_svg(&file.0, 8.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    let first = source.image().expect("SVG ready at initial scale");
    assert_eq!((first.width(), first.height()), (8, 4));
    assert_eq!(&first.pixels()[..4], &[128, 0, 0, 128]);

    harness.app().set_viewport(viewport, 2.0);
    harness.frame();
    assert_eq!(source.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    let second = source.image().expect("SVG ready after scale change");
    assert_eq!((second.width(), second.height()), (16, 8));
    assert_ne!(first.id(), second.id());

    harness.app().set_viewport(viewport, 1.0);
    harness.frame();
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    assert_eq!(source.image().expect("SVG ready again").id(), first.id());
}

#[test]
fn svg_file_and_byte_requests_use_the_effects_scale_and_subtree_lifetime() {
    let file = TestImageFile::new(SVG);
    let mut outer = Harness::new(20.0, 20.0, 1.0, panel);
    let mut inner = in_app(&mut outer, || Harness::new(20.0, 20.0, 2.0, panel));
    let done = wake_when_done(&mut inner);
    let parent = in_app(&mut inner, Owner::new);
    let load = super::tests::effect_loader(&parent, move |_| {
        [load_svg(&file.0, 8.0), load_svg_bytes(SVG, 8.0)]
    });
    let sources = in_app(&mut outer, || load(1));
    wait_for_images(&mut inner, &done, &sources);
    for source in &sources {
        let image = source.image().unwrap();
        assert_eq!((image.width(), image.height()), (16, 8));
    }
    parent.cleanup();
    for source in sources {
        assert_eq!(source.state(), LoadState::Failed(ImageError::NoApp));
    }
}

#[test]
fn broken_svg_reports_corrupt() {
    let file = TestImageFile::new(b"<svg");
    assert_eq!(
        load_and_wait(|| load_svg(&file.0, 8.0)),
        LoadState::Failed(ImageError::Corrupt)
    );
}

#[test]
fn svg_bytes_render_what_the_same_document_renders_from_a_file() {
    let file = TestImageFile::new(SVG);
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let (from_file, from_bytes) = in_app(&mut harness, || {
        (load_svg(&file.0, 8.0), load_svg_bytes(SVG, 8.0))
    });
    assert_eq!(from_bytes.state(), LoadState::Loading);
    wait_for_images(
        &mut harness,
        &done,
        &[from_file.clone(), from_bytes.clone()],
    );
    let (from_file, from_bytes) = (
        from_file.image().expect("the file rendered"),
        from_bytes.image().expect("the bytes rendered"),
    );
    assert_eq!(
        (from_bytes.width(), from_bytes.height()),
        (from_file.width(), from_file.height())
    );
    assert_eq!(from_bytes.pixels(), from_file.pixels());
    assert_eq!(&from_bytes.pixels()[..4], &[128, 0, 0, 128]);
}

#[test]
fn a_broken_svg_from_bytes_reports_corrupt() {
    assert_eq!(
        load_and_wait(|| load_svg_bytes(b"<svg", 8.0)),
        LoadState::Failed(ImageError::Corrupt)
    );
}

#[test]
fn invalid_svg_bytes_size_is_reported_without_decoding() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            in_app(&mut harness, || load_svg_bytes(SVG, size)).state(),
            LoadState::Failed(ImageError::InvalidSize)
        );
    }
    assert_eq!(
        in_app(&mut harness, || load_svg_bytes(SVG, 16_385.0)).state(),
        LoadState::Failed(ImageError::TooLarge)
    );
}

#[test]
fn svg_bytes_respect_the_four_mib_cap() {
    let mut svg = SVG.to_vec();
    svg.resize(4 * 1024 * 1024 + 1, b' ');
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let parent = in_app(&mut harness, Owner::new);
    let load = super::tests::effect_loader(&parent, move |_| load_svg_bytes(svg.as_slice(), 8.0));
    let ambient = Owner::root();
    let rejected = ambient.with(|| load(1));
    assert_eq!(rejected.state(), LoadState::Failed(ImageError::TooLarge));
    parent.cleanup();
    assert_eq!(rejected.state(), LoadState::Failed(ImageError::NoApp));
}

#[test]
fn invalid_svg_size_is_reported_without_opening_the_file() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            in_app(&mut harness, || load_svg("missing.svg", size)).state(),
            LoadState::Failed(ImageError::InvalidSize)
        );
    }
    assert_eq!(
        in_app(&mut harness, || load_svg("missing.svg", 16_385.0)).state(),
        LoadState::Failed(ImageError::TooLarge)
    );
}

const SVG_ROOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">"#;

#[test]
fn svg_caps_group_nesting_at_64_levels() {
    for depth in [64, 65, 20_000] {
        let svg = [
            SVG_ROOT,
            &"<g>".repeat(depth),
            &"</g>".repeat(depth),
            "</svg>",
        ]
        .concat();
        let result = crate::svg::render(svg.as_bytes(), 8);
        if depth == 64 {
            assert!(result.is_ok());
        } else {
            assert_eq!(result, Err(ImageError::TooLarge));
        }
    }
}

#[test]
fn svg_caps_xml_nodes_before_conversion() {
    let svg = [SVG_ROOT, &"<g/>".repeat(99_999), "</svg>"].concat();
    assert_eq!(
        crate::svg::render(svg.as_bytes(), 8),
        Err(ImageError::TooLarge)
    );
}

#[test]
fn svg_caps_encoded_input_at_four_mib() {
    let mut svg = SVG.to_vec();
    svg.resize(4 * 1024 * 1024 + 1, b' ');
    assert_eq!(crate::svg::render(&svg, 8), Err(ImageError::TooLarge));
    let file = TestImageFile::new(&svg);
    assert_eq!(
        load_and_wait(|| load_svg(&file.0, 8.0)),
        LoadState::Failed(ImageError::TooLarge)
    );
}

#[test]
fn svg_rejects_xml_document_types() {
    let dtd = b"<!DOCTYPE svg [<!ENTITY color 'red'>]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><rect width=\"8\" height=\"8\" fill=\"&color;\"/></svg>";
    assert_eq!(
        crate::svg::render(dtd, 8),
        Err(ImageError::UnsupportedFormat)
    );
}

#[test]
fn obsolete_svg_delivery_cannot_replace_the_active_image() {
    let mut harness = Harness::new(4.0, 4.0, 1.0, panel);
    let source = in_app(&mut harness, || {
        let root = Owner::app_root().expect("app owner");
        let source = Source::new(&root, None);
        let obsolete = Arc::new(());
        let send = source.receiver();
        Waiter {
            send: send.clone(),
            live: source.live.clone(),
        }
        .deliver(Ok(Arc::new(Decoded::from(
            Image::from_straight_rgba(2, 1, vec![255; 8]).expect("valid pixels"),
        ))));
        Waiter {
            send,
            live: Arc::downgrade(&obsolete),
        }
        .deliver(Ok(Arc::new(Decoded::from(
            Image::from_straight_rgba(1, 1, vec![255; 4]).expect("valid pixels"),
        ))));
        drop(obsolete);
        ImageSource(Some(source))
    });
    harness.frame();
    assert_eq!(
        source.image().expect("the current request arrived").width(),
        2
    );
}

#[test]
fn svg_skips_embedded_and_local_image_references() {
    let nested = TestImageFile::with_extension(SVG, "svg");
    let data = "data:image/svg+xml,%3Csvg%20xmlns=%27http://www.w3.org/2000/svg%27%20width=%278%27%20height=%278%27%3E%3Crect%20width=%278%27%20height=%278%27/%3E%3C/svg%3E";
    for href in [data, nested.0.to_str().expect("UTF-8 fixture path")] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><image href="{href}" width="8" height="8"/></svg>"#
        );
        let image = crate::svg::render(svg.as_bytes(), 8).expect("SVG with a skipped image");
        assert!(image.pixels().iter().all(|&byte| byte == 0));
    }
}

#[test]
fn svg_bytes_follow_scale_changes_and_reuse_the_previous_raster() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let source = in_app(&mut harness, || load_svg_bytes(SVG, 8.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    let first = source.image().expect("SVG bytes rendered");
    assert_eq!((first.width(), first.height()), (8, 4));

    harness.app().set_viewport(
        Size {
            width: 20.0,
            height: 20.0,
        },
        2.0,
    );
    harness.frame();
    assert_eq!(source.state(), LoadState::Loading);
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    let second = source.image().expect("SVG bytes rendered at the new scale");
    assert_eq!((second.width(), second.height()), (16, 8));
    assert_eq!(&second.pixels()[..4], &[128, 0, 0, 128]);
    assert_ne!(second.id(), first.id());

    harness.app().set_viewport(
        Size {
            width: 20.0,
            height: 20.0,
        },
        1.0,
    );
    harness.frame();
    assert_eq!(
        source.image().expect("cached initial scale").id(),
        first.id()
    );
}

#[test]
fn the_web_queue_renders_one_svg_per_frame_and_caches_its_pixels() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let (first, second) = in_app(&mut harness, || {
        let root = Owner::app_root().expect("inside the app");
        let cache = app_cache(&root);
        let sources = [8, 16].map(|pixels| {
            let source = Source::new(&root, None);
            let key = Key::SvgBytes(cache.hash(SVG), SVG.len(), pixels, LoadResolution::Full);
            assert!(matches!(
                cache.request(&key, source.waiter()),
                Request::Decode
            ));
            web::submit(
                &root,
                Job::SvgBytes(
                    Arc::clone(&cache),
                    key,
                    SVG.to_vec(),
                    pixels,
                    LoadResolution::Full,
                ),
            );
            ImageSource(Some(source))
        });
        let [first, second] = sources;
        (first, second)
    });
    assert_eq!(first.state(), LoadState::Loading);
    assert_eq!(second.state(), LoadState::Loading);
    harness.frame();
    assert_eq!(first.state(), LoadState::Loading);
    assert_eq!(second.state(), LoadState::Loading);
    harness.frame();
    let rendered = first
        .image()
        .expect("first SVG delivered before the second");
    assert_eq!((rendered.width(), rendered.height()), (8, 4));
    assert_eq!(&rendered.pixels()[..4], &[128, 0, 0, 128]);
    assert_eq!(second.state(), LoadState::Loading);
    harness.frame();
    let next = second
        .image()
        .expect("second SVG delivered in the next frame");
    assert_eq!((next.width(), next.height()), (16, 8));
    assert_eq!(&next.pixels()[..4], &[128, 0, 0, 128]);
    let cached = in_app(&mut harness, || load_svg_bytes(SVG, 8.0));
    assert_eq!(
        cached.image().expect("queued render ready from cache").id(),
        rendered.id()
    );
}

#[test]
fn svg_text_is_skipped_without_affecting_vector_artwork() {
    let with_text = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4"><rect width="8" height="4" fill="#ff0000" opacity=".5"/><text x="0" y="4" font-size="4">A</text></svg>"##;
    let image = crate::svg::render(with_text, 32).expect("SVG with text renders vectors");
    let vectors = crate::svg::render(SVG, 32).expect("vector-only SVG");
    assert_eq!(image.pixels(), vectors.pixels());
    assert!(
        image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [128, 0, 0, 128])
    );
}

#[test]
fn a_preview_svg_renders_at_the_largest_fitted_raster() {
    let image = crate::svg::render_preview(SVG, 16_384).expect("fitted preview");
    assert_eq!(image.natural_size(), (16_384, 8_192));
    assert_eq!((image.width(), image.height()), (5_792, 2_896));
    assert_eq!(&image.pixels()[..4], &[128, 0, 0, 128]);
    assert_eq!(image.pixels().len(), 5_792 * 2_896 * 4);
}

#[test]
fn the_full_svg_loader_refuses_what_the_retained_budget_cannot_hold() {
    assert_eq!(
        load_and_wait(|| load_svg_bytes(SVG, 16_384.0)),
        LoadState::Failed(ImageError::TooLarge)
    );
    assert_eq!(crate::svg::render(SVG, 16_384), Err(ImageError::TooLarge));
}

#[test]
fn a_preview_load_reports_the_requested_natural_size() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let source = in_app(&mut harness, || load_svg_bytes_preview(SVG, 16_384.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&source));
    let image = source.image().expect("the preview rendered");
    assert_eq!(image.natural_size(), (16_384, 8_192));
    assert_eq!((image.width(), image.height()), (5_792, 2_896));
    assert_eq!(&image.pixels()[..4], &[128, 0, 0, 128]);
}

#[test]
fn a_preview_raster_has_its_own_cache_entry() {
    let mut harness = Harness::new(20.0, 20.0, 1.0, panel);
    let done = wake_when_done(&mut harness);
    let preview = in_app(&mut harness, || load_svg_bytes_preview(SVG, 8.0));
    wait_for_images(&mut harness, &done, std::slice::from_ref(&preview));
    let preview = preview.image().expect("the preview rendered");
    assert_eq!(preview.natural_size(), (8, 4));
    let full = in_app(&mut harness, || load_svg_bytes(SVG, 8.0));
    assert_eq!(
        full.state(),
        LoadState::Loading,
        "another resolution renders again"
    );
    wait_for_images(&mut harness, &done, std::slice::from_ref(&full));
    let full = full.image().expect("the full render");
    assert_eq!(full.natural_size(), (8, 4));
    assert_eq!((full.width(), full.height()), (8, 4));
    assert_eq!(full.pixels(), preview.pixels());
    assert_ne!(full.id(), preview.id());
    let again = in_app(&mut harness, || load_svg_bytes_preview(SVG, 8.0));
    assert_eq!(again.image(), Some(preview));
}
