//! Behavior tests for the per-thread text system.
//!
//! Every test installs a bundled-only system first, so no layout depends on
//! the fonts installed on the machine running the tests. A test that reads the
//! host's fonts says so in its name and gates on them.

use crate::layout::TextLayout;
use crate::style::TextStyle;
#[cfg(feature = "bundled-fonts")]
use crate::system::FontError;
use crate::system::TextSystem;
use parley::FontFamily;
use parley::FontWeight;
use parley::GenericFamily;
use smudge_core::geometry::Color;
use smudge_core::geometry::Point;
use smudge_core::paint::FontBlob;
use smudge_core::reactive::Owner;

/// Installs a bundled-only system on this test thread and makes a new owner
/// current, mirroring what the frame loop provides.
fn setup() -> Owner {
    TextSystem::bundled_only().install();
    let owner = Owner::new();
    owner.set();
    owner
}

#[test]
fn standalone_editors_leave_the_font_notifier_uninitialized() {
    use smudge_core::reactive::RwSignal;

    let editor = crate::Editor::new(RwSignal::new(String::new()));
    editor.set_style(&TextStyle::default());
    assert_eq!(TextSystem::font_generation_untracked(), 0);
    assert!(super::FONT_NOTIFIER.with(|signal| signal.get().is_none()));
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_late_font_observer_sees_earlier_changes_and_tracks_later_ones() {
    use smudge_core::reactive::{RenderEffect, flush};
    use std::{cell::RefCell, rc::Rc};

    let mut system = TextSystem::bundled_only();
    let mono = system
        .register_font(crate::fonts::MONO_REGULAR)
        .expect("the bundled mono is a font");
    system
        .prefer_family(GenericFamily::SansSerif, &mono[0])
        .expect("the registered family is known");
    assert_eq!(TextSystem::font_generation_untracked(), 2);
    assert!(super::FONT_NOTIFIER.with(|signal| signal.get().is_none()));

    let seen = Rc::new(RefCell::new(Vec::new()));
    let reads = Rc::clone(&seen);
    let _effect = RenderEffect::new(move || reads.borrow_mut().push(TextSystem::font_generation()));
    assert_eq!(*seen.borrow(), [2]);
    system
        .register_font(crate::fonts::SANS_REGULAR)
        .expect("the bundled sans is a font");
    flush();
    assert_eq!(TextSystem::font_generation_untracked(), 3);
    system
        .prefer_family(GenericFamily::SansSerif, "Noto Sans")
        .expect("the bundled sans is known");
    flush();
    assert_eq!(TextSystem::font_generation_untracked(), 4);
    assert_eq!(*seen.borrow(), [2, 3, 4]);
}

#[test]
fn bundled_layout_is_identical_across_runs() {
    let _owner = setup();

    let style = TextStyle::default();
    let text = "The quick brown fox jumps over the lazy dog and keeps \
                running until the sentence wraps onto several lines.";
    let first = TextLayout::new(text, &style, Some(200.0));
    let second = TextLayout::new(text, &style, Some(200.0));

    assert_eq!(
        first.size(),
        second.size(),
        "the same text and style must lay out to the same size"
    );
    assert_eq!(first.line_count(), second.line_count());
    assert!(
        first.line_count() > 1,
        "the paragraph must wrap at 200 px, found {} lines",
        first.line_count()
    );

    insta::assert_snapshot!(format!(
        "{} lines, {:.2} x {:.2} px",
        first.line_count(),
        first.size().width,
        first.size().height
    ));
}

#[test]
fn runs_lay_out_in_visual_order_across_directions() {
    let _owner = setup();

    // "abc " is left-to-right, the Hebrew word for peace is right-to-left.
    let text = "abc \u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    let style = TextStyle::default();
    let layout = TextLayout::new(text, &style, None);

    let runs: Vec<_> = layout.glyph_runs().collect();
    assert_eq!(runs.len(), 2, "the direction change splits the line");

    assert!(
        !runs[0].run().is_rtl(),
        "the latin run comes first and runs left to right"
    );
    assert_eq!(runs[0].run().text_range(), 0..4);

    assert!(runs[1].run().is_rtl(), "the hebrew run runs right to left");
    assert_eq!(runs[1].run().text_range(), 4..12);

    assert!(
        runs[1].offset() > runs[0].offset(),
        "runs are ordered along the line, found offsets {} and {}",
        runs[0].offset(),
        runs[1].offset()
    );
    assert_eq!(layout.line_count(), 1);
}

/// The font the first run of `layout` paints with, or `None` when it paints
/// no runs.
fn first_font(layout: &TextLayout) -> Option<FontBlob> {
    layout
        .glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK)
        .into_iter()
        .next()
        .map(|run| run.font)
}

/// A style that names the generic system interface family at `weight`.
fn system_ui(weight: FontWeight) -> TextStyle {
    TextStyle {
        family: FontFamily::from(GenericFamily::SystemUi),
        weight,
        ..TextStyle::default()
    }
}

/// Without system fonts, SystemUi resolves to the bundled sans, in both of
/// its weights, as the default style does.
#[cfg(feature = "bundled-fonts")]
#[test]
fn system_ui_falls_back_to_the_bundled_sans() {
    let _owner = setup();
    for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
        let bundled = TextStyle {
            weight,
            ..TextStyle::default()
        };
        let expected = first_font(&TextLayout::new("Smudge", &bundled, None));
        assert!(expected.is_some(), "the bundled sans lays text out");
        assert_eq!(
            first_font(&TextLayout::new("Smudge", &system_ui(weight), None)),
            expected,
            "SystemUi at {weight:?} resolves to the bundled sans"
        );
    }
}

/// Whether `font` has variation axes, so that one file carries every
/// weight.
#[cfg(feature = "system-fonts")]
fn is_variable(font: &FontBlob) -> bool {
    use skrifa::MetadataProvider;
    let data: &[u8] = (*font.data).as_ref();
    skrifa::FontRef::from_index(data, font.index).is_ok_and(|font| !font.axes().is_empty())
}

/// A machine with fonts of its own resolves SystemUi to them, and the
/// weights it carries pick the faces that carry them, with the bundled sans
/// staying the last resort.
///
/// A machine where SystemUi resolves to the bundled sans has nothing to
/// check, so the test leaves early there. So does one where SystemUi is a
/// variable font, whose weights all come from one file and draw at its
/// default instance.
#[cfg(feature = "system-fonts")]
#[test]
fn system_ui_resolves_to_the_system_faces_that_carry_its_weights() {
    TextSystem::with_system_fonts().install();

    let picks = |weight| first_font(&TextLayout::new("Smudge", &system_ui(weight), None));
    let bundled = first_font(&TextLayout::new("Smudge", &TextStyle::default(), None));

    let Some(regular) = picks(FontWeight::NORMAL) else {
        return;
    };
    let Some(bundled) = bundled else {
        return;
    };
    if regular == bundled {
        return;
    }

    let medium = picks(FontWeight::MEDIUM);
    let semi_bold = picks(FontWeight::SEMI_BOLD);
    let bold = picks(FontWeight::BOLD);

    if bold.as_ref() == Some(&regular) && is_variable(&regular) {
        eprintln!(
            "skipped: SystemUi resolves to a variable font, which carries every weight in one \
             file and draws at its default instance"
        );
        return;
    }

    assert_ne!(
        bold.as_ref(),
        Some(&bundled),
        "SystemUi answers bold with a system face"
    );
    assert_ne!(
        bold.as_ref(),
        Some(&regular),
        "the system resolves the weights apart"
    );
    assert_eq!(
        picks(FontWeight::NORMAL).as_ref(),
        Some(&regular),
        "a weight is stable"
    );
    // Where the system carries a face for a lighter weight, it is a system
    // face too, and not the bundled fallback.
    if medium.as_ref() != Some(&regular) {
        assert_ne!(
            medium.as_ref(),
            Some(&bundled),
            "the medium face is the system's"
        );
    }
    if semi_bold != bold {
        assert_ne!(
            semi_bold.as_ref(),
            Some(&bundled),
            "the semibold face is the system's"
        );
    }
}

#[cfg(feature = "bundled-fonts")]
/// A style that names the family `name`.
fn named(name: &str) -> TextStyle {
    TextStyle {
        family: FontFamily::named(name).into_owned(),
        ..TextStyle::default()
    }
}

#[cfg(feature = "bundled-fonts")]
/// Installs a system with no fonts on this test thread and makes a new
/// owner current.
fn setup_empty() -> Owner {
    TextSystem::empty().install();
    let owner = Owner::new();
    owner.set();
    owner
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_registered_font_lays_text_out_by_its_family_name() {
    let _owner = setup_empty();
    assert_eq!(
        first_font(&TextLayout::new("Smudge", &named("Noto Sans Mono"), None)),
        None,
        "the empty system has no face for the text"
    );

    let families =
        TextSystem::with(|system| system.register_font(crate::fonts::MONO_REGULAR.to_vec()));

    assert_eq!(families, Ok(vec!["Noto Sans Mono".to_owned()]));
    assert!(
        first_font(&TextLayout::new("Smudge", &named("Noto Sans Mono"), None)).is_some(),
        "the registered face lays the text out"
    );
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn data_without_a_font_is_refused() {
    let _owner = setup_empty();
    let refused = TextSystem::with(|system| system.register_font(b"not a font".as_slice()));
    assert_eq!(refused, Err(FontError::NoFace));
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_preferred_family_serves_sans_serif() {
    let _owner = setup();
    let sans_serif = TextStyle {
        family: FontFamily::from(GenericFamily::SansSerif),
        ..TextStyle::default()
    };
    let mono = first_font(&TextLayout::new("Smudge", &named("Noto Sans Mono"), None));
    assert_ne!(
        first_font(&TextLayout::new("Smudge", &sans_serif, None)),
        mono,
        "sans serif starts at the bundled sans"
    );

    TextSystem::with(|system| {
        assert_eq!(
            system.prefer_family(GenericFamily::SansSerif, "No Such Family"),
            Err(FontError::UnknownFamily)
        );
        for _ in 0..2 {
            system
                .prefer_family(GenericFamily::SansSerif, "Noto Sans Mono")
                .expect("the family is bundled");
        }
    });

    assert_eq!(
        first_font(&TextLayout::new("Smudge", &sans_serif, None)),
        mono,
        "sans serif text reaches the preferred family first"
    );
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_registered_face_joins_its_family_behind_the_earlier_faces() {
    let _owner = setup();
    let bundled = first_font(&TextLayout::new("Smudge", &TextStyle::default(), None));

    let families =
        TextSystem::with(|system| system.register_font(crate::fonts::SANS_REGULAR.to_vec()));

    assert_eq!(families, Ok(vec!["Noto Sans".to_owned()]));
    assert_eq!(
        first_font(&TextLayout::new("Smudge", &TextStyle::default(), None)),
        bundled,
        "the bundled face still comes first for the text it covers"
    );
}

#[cfg(feature = "bundled-fonts")]
/// A style that names the generic family `generic`.
fn generic(generic: GenericFamily) -> TextStyle {
    TextStyle {
        family: FontFamily::from(generic),
        ..TextStyle::default()
    }
}

#[cfg(feature = "bundled-fonts")]
/// The font the first glyph of "Smudge" in `style` draws with.
fn first_pick(style: &TextStyle) -> Option<FontBlob> {
    first_font(&TextLayout::new("Smudge", style, None))
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn the_first_registered_font_serves_text_no_other_font_serves() {
    let _owner = setup_empty();
    assert_eq!(
        first_pick(&TextStyle::default()),
        None,
        "the empty system has no face for text in the default style"
    );

    TextSystem::with(|system| system.register_font(crate::fonts::MONO_REGULAR.to_vec()))
        .expect("the bundled mono is a font");

    let mono = first_pick(&named("Noto Sans Mono"));
    assert!(mono.is_some(), "the registered face lays the text out");
    let generics = [
        ("sans serif", generic(GenericFamily::SansSerif)),
        ("system UI", generic(GenericFamily::SystemUi)),
        ("monospace", generic(GenericFamily::Monospace)),
    ];
    let app_fonts_default = TextStyle {
        family: crate::style::default_family(false),
        ..TextStyle::default()
    };
    for (name, style) in [(
        "the default family of an app-fonts build",
        app_fonts_default,
    )]
    .into_iter()
    .chain(generics.clone())
    {
        assert_eq!(
            first_pick(&style),
            mono,
            "text in {name} draws in the registered family"
        );
    }

    TextSystem::with(|system| system.register_font(crate::fonts::SANS_REGULAR.to_vec()))
        .expect("the bundled sans is a font");
    for (name, style) in generics {
        assert_eq!(
            first_pick(&style),
            mono,
            "text in {name} keeps the first registered family"
        );
    }
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_generic_family_with_a_font_keeps_it_after_a_registration() {
    let _owner = setup();
    let sans = first_pick(&generic(GenericFamily::SansSerif));
    let mono = first_pick(&generic(GenericFamily::Monospace));
    assert_ne!(sans, mono, "the bundled sans and mono are different faces");

    TextSystem::with(|system| system.register_font(crate::fonts::MONO_REGULAR.to_vec()))
        .expect("the bundled mono is a font");

    assert_eq!(
        first_pick(&generic(GenericFamily::SansSerif)),
        sans,
        "sans serif keeps the bundled sans"
    );
    assert_eq!(
        first_pick(&generic(GenericFamily::SystemUi)),
        sans,
        "system UI keeps the bundled sans"
    );
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn spans_keep_their_weight_in_the_default_family_of_an_app_fonts_build() {
    use crate::layout::{RichLayout, SpanFont};

    let _owner = setup_empty();
    TextSystem::with(|system| system.register_font(crate::fonts::MONO_REGULAR.to_vec()))
        .expect("the bundled mono is a font");

    let text = "plain bold";
    let plain = SpanFont {
        weight: None,
        italic: None,
        monospace: false,
        underline: false,
        size: None,
        inline_box: None,
        inline_descent: 0.0,
    };
    let bold = SpanFont {
        weight: Some(FontWeight::BOLD),
        ..plain
    };
    let style = TextStyle {
        family: crate::style::default_family(false),
        ..TextStyle::default()
    };
    let layout = RichLayout::new(
        text,
        &style,
        &[(0..6, plain), (6..text.len(), bold)],
        None,
        Default::default(),
    );
    let (runs, _) = crate::glyphs::rich_glyph_runs(&layout, Point { x: 0.0, y: 0.0 }, &[]);

    let first = runs.first().expect("the plain span draws");
    let last = runs.last().expect("the bold span draws");
    assert_eq!(first.embolden, 0.0, "the plain span draws the regular face");
    assert!(
        last.embolden > 0.0,
        "the bold span draws emboldened, since the registered font has no bold face"
    );
}

/// Counts the glyphs in `layout` that drew the missing-glyph box.
fn missing_glyphs(layout: &TextLayout) -> usize {
    layout
        .glyph_runs()
        .flat_map(|run| run.glyphs().collect::<Vec<_>>())
        .filter(|glyph| glyph.id == 0)
        .count()
}

/// The family every fallback test lays its text out in.
const PRIMARY: &str = "Noto Sans";

/// The style of the fallback tests, which names [`PRIMARY`] alone.
fn primary_style() -> TextStyle {
    TextStyle {
        family: FontFamily::named(PRIMARY).into_owned(),
        ..TextStyle::default()
    }
}

/// Whether a family of `system` other than [`PRIMARY`] has a loadable default
/// face that maps `symbol`, read from the faces and not from a layout.
fn another_family_maps(system: &mut TextSystem, symbol: char) -> bool {
    let collection = &mut system.fonts.collection;
    let names: Vec<String> = collection.family_names().map(str::to_owned).collect();
    names.iter().filter(|name| *name != PRIMARY).any(|name| {
        let family = system.fonts.collection.family_by_name(name);
        family
            .and_then(|family| family.default_font().cloned())
            .and_then(|font| {
                let blob = font.load(Some(&mut system.fonts.source_cache))?;
                let face = skrifa::FontRef::from_index(blob.as_ref(), font.index()).ok()?;
                skrifa::MetadataProvider::charmap(&face).map(symbol)
            })
            .is_some()
    })
}

/// Installs a system that holds [`PRIMARY`] and `others` and no font of the
/// host.
fn install_primary_and(others: &[&'static [u8]]) {
    let mut system = TextSystem::empty();
    let primary: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
    for font in std::iter::once(&primary).chain(others) {
        system.register_font(*font).expect("the fixture is a font");
    }
    system.install();
}

/// The bundled mono, which maps an arrow the bundled sans lacks.
const MONO: &[u8] = include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf");

#[test]
fn a_symbol_the_primary_family_lacks_draws_from_the_family_that_maps_it() {
    let style = primary_style();
    let cases: [(&str, char, &'static [u8]); 2] = [
        ("1.0 \u{2192} 2.0", '\u{2192}', MONO),
        ("with \u{2764} inside", '\u{2764}', smudge_test::COLR_FONT),
    ];
    for (text, symbol, secondary) in cases {
        install_primary_and(&[]);
        assert!(!TextSystem::with(|system| another_family_maps(
            system, symbol
        )));
        assert_eq!(
            missing_glyphs(&TextLayout::new(text, &style, None)),
            1,
            "{symbol:?} is missing from the primary family alone"
        );

        install_primary_and(&[MONO, smudge_test::COLR_FONT]);
        assert!(TextSystem::with(|system| another_family_maps(
            system, symbol
        )));
        let layout = TextLayout::new(text, &style, None);
        assert_eq!(missing_glyphs(&layout), 0, "{text:?} draws every glyph");
        let fonts: Vec<FontBlob> = layout
            .glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK)
            .into_iter()
            .map(|run| run.font)
            .collect();
        let data = |font: &FontBlob| -> Vec<u8> { (*font.data).as_ref().to_vec() };
        assert_eq!(fonts.len(), 3, "the symbol splits the text into three runs");
        assert!(
            data(&fonts[1]) == secondary,
            "{symbol:?} draws from its face"
        );
        assert_eq!(fonts[0], fonts[2], "the text around it keeps one face");
        assert!(data(&fonts[0]) != secondary, "and that face is the primary");
    }
}

#[test]
fn one_available_symbol_says_nothing_about_the_others() {
    install_primary_and(&[MONO]);
    let style = primary_style();
    for (text, symbol, available) in [
        ("1.0 \u{2192} 2.0", '\u{2192}', true),
        ("done \u{2713}", '\u{2713}', false),
        ("warning \u{26a0}", '\u{26a0}', false),
        ("\u{27a4} go", '\u{27a4}', false),
    ] {
        assert_eq!(
            TextSystem::with(|system| another_family_maps(system, symbol)),
            available,
            "{symbol:?}"
        );
        assert_eq!(
            missing_glyphs(&TextLayout::new(text, &style, None)),
            usize::from(!available),
            "{text:?}"
        );
    }
}

/// A symbol the bundled sans lacks draws from an installed font that has
/// it, even beside Latin text, whose script the symbol takes on.
///
/// Each symbol is checked only when a face other than the primary maps it. The
/// test prints the ones this machine has no face for.
#[cfg(feature = "system-fonts")]
#[test]
fn a_symbol_the_bundled_sans_lacks_falls_back_to_a_system_font() {
    TextSystem::with_system_fonts().install();
    let style = TextStyle::default();
    for (text, symbol) in [
        ("1.0 \u{2192} 2.0", '\u{2192}'),
        ("done \u{2713}", '\u{2713}'),
        ("warning \u{26a0}", '\u{26a0}'),
        ("Output \u{25be}", '\u{25be}'),
        ("\u{27a4} go", '\u{27a4}'),
    ] {
        if !TextSystem::with(|system| another_family_maps(system, symbol)) {
            eprintln!("skipped {symbol:?}: no available face maps it");
            continue;
        }
        let layout = TextLayout::new(text, &style, None);
        assert_eq!(
            missing_glyphs(&layout),
            0,
            "{text:?} draws no missing glyph"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn font_diagnostic_subprocess_probe() {
    use crate::layout::{RichLayout, RichLayoutOptions};
    use smudge_core::style::WritingDirection;

    let Ok(mode) = std::env::var("SMUDGE_TEST_FONT_DIAGNOSTICS") else {
        return;
    };
    let mut system = TextSystem::empty();
    let mut style = TextStyle::default();
    if mode == "unknown"
        || mode == "defaults"
        || mode == "explicit_noto"
        || mode == "explicit_label"
    {
        let _ = system
            .register_font(include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf"))
            .expect("the non-Noto-Sans fixture font registers");
        if mode == "unknown" {
            style.family =
                FontFamily::Source("Smudge Diagnostic Missing, smudge diagnostic missing".into());
        } else if mode == "explicit_noto" {
            style.family = FontFamily::named("Noto Sans");
        }
    }
    system.install();
    if mode == "explicit_label" {
        use crate::label;
        use smudge_core::{
            app::{App, AppConfig, RepaintMode},
            geometry::Size,
        };
        let mut app = App::new(
            AppConfig {
                viewport: Size {
                    width: 100.0,
                    height: 36.0,
                },
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            || {
                label("explicit family")
                    .font_family(smudge_core::style::FontFamily::named("Noto Sans"))
            },
        );
        app.frame();
        return;
    }
    if mode == "defaults" {
        for built_in in [true, false] {
            style.family = crate::style::default_family(built_in);
            assert!(first_font(&TextLayout::new("hello", &style, None)).is_some());
        }
        return;
    }
    if mode == "empty" {
        let _ = TextLayout::new("", &style, None);
    } else if mode == "rich" {
        for text in ["", "first", "second"] {
            let _ = RichLayout::new(
                text,
                &style,
                &[],
                None,
                RichLayoutOptions {
                    direction: WritingDirection::LeftToRight,
                    ..Default::default()
                },
            );
        }
    } else {
        let _ = TextLayout::new("", &style, None);
        let _ = TextLayout::new("first", &style, None);
        let _ = TextLayout::new("second", &style, None);
    }
    if mode == "plain" || mode == "rich" {
        TextSystem::with(|system| {
            let _ = system
                .register_font(include_bytes!("../assets/fonts/NotoSans-Regular.ttf"))
                .expect("the fixture font registers");
        });
        let after = TextLayout::new("after registration", &style, None);
        assert!(
            first_font(&after).is_some(),
            "text draws after registration"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
fn diagnostic_stderr(mode: &str) -> String {
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "system::tests::font_diagnostic_subprocess_probe",
            "--nocapture",
        ])
        .env("SMUDGE_TEST_FONT_DIAGNOSTICS", mode)
        .output()
        .expect("the font diagnostic probe can run");
    assert!(
        output.status.success(),
        "the font diagnostic probe succeeded"
    );
    String::from_utf8(output.stderr).expect("the diagnostic is UTF-8")
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn composing_plain_or_rich_text_warns_once_with_no_fonts() {
    assert!(
        diagnostic_stderr("empty").is_empty(),
        "empty text does not warn"
    );
    for mode in ["plain", "rich"] {
        let stderr = diagnostic_stderr(mode);
        assert!(stderr.contains("TextSystem::register_font"), "{stderr}");
        assert_eq!(
            stderr
                .lines()
                .filter(|line| line.starts_with("smudge:"))
                .count(),
            1,
            "the {mode} layout reports exactly one registration warning: {stderr}"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn an_explicit_unknown_family_warns_once_when_other_fonts_exist() {
    let stderr = diagnostic_stderr("unknown");
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.starts_with("smudge:")
                && line
                    .to_ascii_lowercase()
                    .contains("smudge diagnostic missing"))
            .count(),
        1,
        "the named fallback warns once: {stderr}"
    );
    assert!(
        !stderr.contains("TextSystem::register_font"),
        "some fonts were registered"
    );
    for mode in ["explicit_noto", "explicit_label"] {
        let stderr = diagnostic_stderr(mode);
        assert!(
            stderr.contains("unknown font family \"Noto Sans\""),
            "{mode}: {stderr}"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn framework_defaults_are_not_warned_about_as_explicit_families() {
    let stderr = diagnostic_stderr("defaults");
    assert!(
        stderr.is_empty(),
        "usable fonts and default styles emit no warning: {stderr}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_unwritable_stderr_does_not_interrupt_text_layout() {
    use std::{
        fs::File,
        process::{Command, Stdio},
    };

    let full = File::options()
        .write(true)
        .open("/dev/full")
        .expect("Linux provides an always-full output sink");
    let status = Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "system::tests::font_diagnostic_subprocess_probe",
            "--nocapture",
        ])
        .env("SMUDGE_TEST_FONT_DIAGNOSTICS", "plain")
        .stdout(Stdio::null())
        .stderr(full)
        .status()
        .expect("the font diagnostic probe can run");
    assert!(
        status.success(),
        "text layout still works when stderr rejects the warning: {status}"
    );
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn an_updated_emoji_font_draws_before_the_one_it_updates() {
    let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../smudge-test/assets/fonts");
    for (file, expected) in [
        ("missing.ttf", smudge_test::CBDT_FONT),
        ("SmudgeColrTest.ttf", smudge_test::COLR_FONT),
    ] {
        let mut system = TextSystem::bundled_only();
        let names = system
            .register_font(smudge_test::CBDT_FONT)
            .expect("the test font has a face");
        system
            .prefer_family(GenericFamily::Emoji, &names[0])
            .expect("the family is registered");
        system.prefer_emoji_font(&std::path::Path::new(fonts).join(file), 0);
        system.install();
        let layout = TextLayout::new("\u{1f600}", &TextStyle::default(), None);
        let font = first_font(&layout).expect("the emoji has a font");
        assert!((*font.data).as_ref() == expected, "{file}");
    }
}

/// Puts fonts into one collection file.
#[cfg(feature = "bundled-fonts")]
fn collection_of(fonts: &[&[u8]]) -> Vec<u8> {
    let mut file = b"ttcf\0\x01\0\0".to_vec();
    file.extend((fonts.len() as u32).to_be_bytes());
    file.resize(12 + 4 * fonts.len(), 0);
    for (face, font) in fonts.iter().enumerate() {
        file.resize(file.len().next_multiple_of(4), 0);
        let start = file.len();
        file[12 + 4 * face..][..4].copy_from_slice(&(start as u32).to_be_bytes());
        file.extend(*font);
        for table in 0..usize::from(u16::from_be_bytes([font[4], font[5]])) {
            let place = start + 12 + 16 * table + 8;
            let offset = u32::from_be_bytes(file[place..][..4].try_into().expect("four bytes"));
            file[place..][..4].copy_from_slice(&(offset + start as u32).to_be_bytes());
        }
    }
    file
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn an_updated_emoji_font_draws_with_the_face_that_was_asked_for() {
    let file = collection_of(&[smudge_test::COLR_FONT, smudge_test::CBDT_FONT]);
    let path = std::env::temp_dir().join(format!("smudge-emoji-{}.ttc", std::process::id()));
    std::fs::write(&path, file).expect("the directory for temporary files is writable");
    let faces: Vec<_> = (0..2)
        .map(|face| {
            let mut system = TextSystem::bundled_only();
            system.prefer_emoji_font(&path, face);
            system.install();
            let layout = TextLayout::new("\u{1f600}", &TextStyle::default(), None);
            first_font(&layout).expect("the emoji has a font").index
        })
        .collect();
    std::fs::remove_file(&path).expect("the file was written before");
    assert_eq!(faces, [0, 1]);
}

/// Without the bundled fonts, text in the default style draws from the sans
/// serif font of the machine, whatever font a symbol before it needed.
#[cfg(not(feature = "bundled-fonts"))]
#[test]
fn a_symbol_from_another_font_leaves_later_text_in_the_sans_serif_font() {
    const SANS: &[u8] = include_bytes!("../tests/assets/SmudgeWordsOnly.ttf");
    let mut system = TextSystem::empty();
    for font in [SANS, MONO] {
        system.register_font(font).expect("the fixture is a font");
    }
    let collection = &mut system.fonts.collection;
    let sans = collection
        .generic_families(GenericFamily::SansSerif)
        .next()
        .expect("the first font serves sans serif");
    let latin = fontique::Script::from_bytes(*b"Latn");
    collection.append_fallbacks(latin, std::iter::once(sans));
    system.install();
    let font = |text: &str| {
        let layout = TextLayout::new(text, &TextStyle::default(), None);
        first_font(&layout).expect("the text draws")
    };
    let before = font("word");
    let symbol = font("\u{2192}");
    assert_ne!(symbol, before, "the arrow needs the other font");
    assert_eq!(font("word"), before);
}

/// Installs a system that starts with the faces `files` holds, by name and
/// contents, and reads the bundled ones on a thread. Answers whether it did.
#[cfg(feature = "bundled-fonts")]
fn start_while_scanning(name: &str, files: &[(&str, &[u8])]) -> bool {
    let dir = std::env::temp_dir().join(format!("smudge-scan-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder for the fonts");
    for (name, data) in files {
        std::fs::write(dir.join(name), data).expect("a font file");
    }
    let system = TextSystem::while_scanning(&dir, "First", &["Noto Sans"], || {
        TextSystem::bundled_only().fonts
    });
    let started = system.is_some();
    if let Some(system) = system {
        assert!(system.scan.is_some());
        system.install();
        SCAN_FONTS.set(Some(Fonts(dir)));
    } else {
        std::fs::remove_dir_all(&dir).expect("the folder for the fonts");
    }
    started
}

/// The folder of a test's fonts, removed when the test's thread ends.
#[cfg(feature = "bundled-fonts")]
struct Fonts(std::path::PathBuf);

#[cfg(feature = "bundled-fonts")]
impl Drop for Fonts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(feature = "bundled-fonts")]
thread_local! {
    static SCAN_FONTS: std::cell::RefCell<Option<Fonts>> = const { std::cell::RefCell::new(None) };
}

#[cfg(feature = "bundled-fonts")]
const REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");

/// Whether the installed system is still reading fonts on its thread.
#[cfg(feature = "bundled-fonts")]
fn is_scanning() -> bool {
    TextSystem::with(|system| system.scan.is_some())
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn text_in_the_default_font_waits_for_no_other_font() {
    assert!(start_while_scanning("covered", &[("First.ttf", REGULAR)]));
    for text in [
        "",
        "Hello",
        "two\nlines",
        "a\ttab",
        "Grüße,\ndéjà vu",
        "Привет",
    ] {
        let layout = TextLayout::new(text, &TextStyle::default(), None);
        assert!(is_scanning(), "{text:?} waited");
        assert_eq!(first_font(&layout).is_some(), !text.is_empty(), "{text:?}");
    }
}

/// The name of a case and what it does.
#[cfg(feature = "bundled-fonts")]
type Case = (&'static str, Box<dyn Fn()>);

#[cfg(feature = "bundled-fonts")]
#[test]
fn text_that_needs_another_font_waits_for_all_of_them() {
    use crate::layout::{RichLayout, RichLayoutOptions, SpanFont};

    let plain = TextStyle::default();
    let monospace = TextStyle {
        family: GenericFamily::Monospace.into(),
        ..TextStyle::default()
    };
    let named = TextStyle {
        family: FontFamily::named("Noto Sans Mono"),
        ..TextStyle::default()
    };
    let layout = |text: &'static str, style: &TextStyle| {
        let style = style.clone();
        Box::new(move || drop(TextLayout::new(text, &style, None))) as Box<dyn Fn()>
    };
    let cases: [Case; 8] = [
        ("arabic", layout("Hello مرحبا", &plain)),
        ("emoji", layout("Done \u{1f389}", &plain)),
        ("presentation", layout("\u{a9}\u{fe0f}", &plain)),
        ("monospace", layout("fn main()", &monospace)),
        ("named", layout("fn main()", &named)),
        (
            "span",
            Box::new(move || {
                let code = SpanFont {
                    monospace: true,
                    ..SpanFont::default()
                };
                let options = RichLayoutOptions::default();
                drop(RichLayout::new(
                    "a b",
                    &plain,
                    &[(0..1, code)],
                    None,
                    options,
                ));
            }),
        ),
        (
            "register",
            Box::new(|| {
                let register = |system: &mut TextSystem| system.register_font(REGULAR);
                TextSystem::with(register).expect("the font registers");
            }),
        ),
        (
            "prefer",
            Box::new(|| {
                let sans = GenericFamily::SansSerif;
                let prefer = |system: &mut TextSystem| system.prefer_family(sans, "Noto Sans Mono");
                TextSystem::with(prefer).expect("the family is there once all are read");
            }),
        ),
    ];
    for (name, case) in cases {
        assert!(start_while_scanning(name, &[("First.ttf", REGULAR)]));
        case();
        assert!(!is_scanning(), "{name} did not wait");
    }
    assert!(start_while_scanning("names", &[("First.ttf", REGULAR)]));
    assert!(TextSystem::family_names().contains(&String::from("Noto Sans Mono")));
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn every_font_is_read_at_once_without_a_usable_default_font() {
    assert!(!start_while_scanning("missing", &[]));
    assert!(!start_while_scanning("other", &[("Second.ttf", REGULAR)]));
    assert!(!start_while_scanning(
        "damaged",
        &[("First.ttf", b"no font")]
    ));
    assert!(!start_while_scanning(
        "cut",
        &[("First.ttf", &REGULAR[..400])]
    ));
    let both = [("First.ttf", REGULAR), ("NotoSans-Regular.ttf", REGULAR)];
    assert!(!start_while_scanning("named-first", &both));
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn a_character_that_one_face_lacks_waits_for_every_font() {
    let italic = include_bytes!("../assets/fonts/NotoSans-Italic.ttf");
    let faces: [(&str, &[u8]); 2] = [("First.ttf", REGULAR), ("First-Italic.ttf", italic)];
    assert!(start_while_scanning("faces", &faces));
    let style = TextStyle {
        italic: true,
        ..TextStyle::default()
    };
    let _ = TextLayout::new("10 \u{20ac}", &style, None);
    assert!(is_scanning(), "both faces have the euro sign");
    let _ = TextLayout::new("10 \u{20c0}", &style, None);
    assert!(!is_scanning(), "only the upright face has the som sign");
}
