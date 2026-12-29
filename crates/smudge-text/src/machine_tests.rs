//! Behavior tests for the search for fonts of the machine.
//!
//! Each test makes the fonts that it needs in a folder of its own, so no
//! result depends on the fonts that are installed.

use std::cell::Cell;
use std::fs;
use std::time::{Duration, Instant};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_test::MadeFont;

use super::*;
use crate::layout::SHAPES;
use crate::{
    FontFamily, Span, TextInputExt, TextLayout, TextStyle, label, rich_text, text_area, text_input,
};

/// A character that the bundled fonts lack and the made ones have.
const HAN: char = '\u{4e2d}';

/// A folder that goes away with the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("smudge-fonts-{}-{count}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).expect("the folder for temporary files is writable");
        Folder(folder)
    }

    fn with(self, name: &str, font: &MadeFont) -> Folder {
        self.write(name, &font.file());
        self
    }

    fn write(&self, name: &str, data: &[u8]) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().expect("it is in the folder")).expect("it is writable");
        fs::write(path, data).expect("it is writable");
    }

    /// Installs a system with the bundled fonts that looks in this folder.
    fn install(&self, locale: &str) {
        self.install_for(TextSystem::bundled_only(), locale);
    }

    fn install_for(&self, mut system: TextSystem, locale: &str) {
        let folders = vec![self.0.clone()];
        system.machine = Some(Box::new(MachineFonts::new(
            folders,
            Some(locale.to_owned()),
        )));
        system.install();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn style() -> TextStyle {
    TextStyle::default()
}

fn named(family: &str) -> TextStyle {
    TextStyle {
        family: FontFamily::named(family).into_owned(),
        ..style()
    }
}

/// Whether a search was started.
fn searched() -> bool {
    TextSystem::with(|system| {
        let machine = system.machine.as_ref().expect("the test installed it");
        machine.search.is_some() || machine.catalog.is_some()
    })
}

/// Waits until no search runs.
fn wait() {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        TextSystem::take_found();
        let runs = |system: &mut TextSystem| {
            let machine = system.machine.as_ref().expect("the test installed it");
            machine.search.is_some()
        };
        if !TextSystem::with(runs) {
            return;
        }
        assert!(Instant::now() < end, "the search does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Returns the widths of the characters of `text` at a size of 1000, once the
/// fonts for them were looked for. The made fonts differ in them.
fn widths(text: &str, style: &TextStyle) -> Vec<f32> {
    TextLayout::new(text, style, None);
    wait();
    let layout = TextLayout::new(text, style, None);
    let mut widths = Vec::new();
    for line in layout.layout.lines() {
        for run in line.runs() {
            widths.extend(run.clusters().map(|c| c.advance() * 1000.0 / style.size));
        }
    }
    widths.iter().map(|width| width.round()).collect()
}

/// Returns fonts for Chinese characters whose names tell the language. The
/// width of their characters is 100 for `JP`, 200 for `SC`, 300 for `TC`, 400
/// for `HK` and 500 for `KR`.
fn han_fonts() -> Folder {
    let fonts = ["JP", "SC", "TC", "HK", "KR"];
    let mut folder = Folder::new();
    for (index, language) in fonts.into_iter().enumerate() {
        let font = MadeFont::new(&format!("Made {language}"), &['\u{4e00}', HAN]);
        let font = font.advance(100 * (index as u16 + 1));
        folder = folder.with(&format!("{language}.ttf"), &font);
    }
    folder
}

fn app(
    build: impl FnOnce() -> smudge_core::element::Element<smudge_core::widget::Panel> + 'static,
) -> App {
    let config = AppConfig {
        viewport: Size {
            width: 400.0,
            height: 300.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    App::new(config, build)
}

fn span(text: &str, monospace: bool) -> Span {
    let style = crate::SpanStyle {
        monospace,
        ..Default::default()
    };
    Span::new(text, style)
}

/// Paints a frame, and counts the glyphs that stand for
/// a missing one, and all of them.
fn painted(app: &mut App) -> (usize, usize) {
    let frame = app.frame();
    let glyphs = frame.list.items().iter().filter_map(|item| match item {
        DisplayItem::Op(PaintOp::Glyphs { run, .. }) => Some(&run.glyphs),
        _ => None,
    });
    let ids: Vec<u32> = glyphs
        .flat_map(|glyphs| glyphs.iter().map(|glyph| glyph.id))
        .collect();
    (ids.iter().filter(|id| **id == 0).count(), ids.len())
}

/// Runs frames until `done`, and lets nobody but the app take what was found.
fn frames_until(app: &mut App, done: impl Fn() -> bool) -> (usize, usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "the app never gets there");
        std::thread::sleep(Duration::from_millis(1));
        app.frame();
    }
    painted(app)
}

fn joined(name: &str) -> bool {
    TextSystem::with(|system| system.fonts.collection.family_id(name).is_some())
}

#[test]
fn text_that_lacks_nothing_starts_no_search() {
    let folder = han_fonts();
    folder.install("ja_JP.UTF-8");
    for text in [
        "Grüße, žluťoučký\nkůň\t",
        "a\u{ad}b\u{200b}c\u{200d}\u{fe0f}\u{fffc}",
        "Привет",
    ] {
        TextLayout::new(text, &style(), None);
    }
    assert!(!searched());
}

#[test]
fn a_character_that_shows_nothing_starts_no_search() {
    let mut system = TextSystem::empty();
    let own = MadeFont::new("Own", &['a']).file();
    system.register_font(own).expect("it is a font");
    Folder::new().install_for(system, "");
    TextLayout::new("a\u{200b}a\na\u{2060}a\u{ad}a\u{fffc}", &style(), None);
    assert!(!searched());
    TextLayout::new("é", &style(), None);
    assert!(searched());
}

#[test]
fn a_text_does_not_wait_and_changes_once_the_font_is_found() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Made", &[HAN]).advance(700));
    folder.install("");
    let first = TextLayout::new("中", &style(), None);
    assert!(first.waits);
    assert_eq!(widths("中", &style()), [700.0]);
    assert!(!TextLayout::new("中", &style(), None).waits);
}

#[test]
fn a_character_that_no_font_has_is_looked_for_once() {
    let folder = Folder::new();
    folder.install("");
    TextLayout::new("中", &style(), None);
    wait();
    let generation = TextSystem::font_generation_untracked();
    let again = TextLayout::new("中", &style(), None);
    assert!(!again.waits);
    TextSystem::with(|system| {
        let machine = system.machine.as_ref().expect("the test installed it");
        assert!(machine.search.is_none());
    });
    assert_eq!(TextSystem::font_generation_untracked(), generation);
}

#[test]
fn the_locale_chooses_the_font_of_a_han_character() {
    let folder = han_fonts();
    for (locale, width) in [
        ("ja_JP.UTF-8", 100.0),
        ("zh_CN.UTF-8", 200.0),
        ("zh_SG", 200.0),
        ("zh_TW.UTF-8", 300.0),
        ("zh_HK.UTF-8", 400.0),
        ("ko_KR.UTF-8@x", 500.0),
        ("en_US.UTF-8", 200.0),
        ("C", 200.0),
        ("", 200.0),
    ] {
        folder.install(locale);
        assert_eq!(widths("中", &style()), [width], "{locale}");
    }
}

#[test]
fn fonts_tell_their_language_by_a_translated_name_or_their_character_set() {
    let han = ['\u{4e00}', HAN];
    let folder = Folder::new()
        .with("0.ttf", &MadeFont::new("A", &han).advance(900))
        .with(
            "1.ttf",
            &MadeFont::new("B", &han).advance(100).named(0x0411, "日"),
        )
        .with(
            "2.ttf",
            &MadeFont::new("C", &han).advance(200).named(0x0804, "简"),
        )
        .with(
            "3.ttf",
            &MadeFont::new("D", &han)
                .advance(300)
                .code_pages(1 << 20 | 1),
        )
        .with(
            "4.ttf",
            &MadeFont::new("E", &han)
                .advance(500)
                .code_pages(1 << 19 | 1 << 21),
        )
        .with(
            "5.ttf",
            &MadeFont::new("F", &han)
                .advance(600)
                .code_pages(1 << 17 | 1 << 18),
        );
    for (locale, width) in [
        ("ja", 100.0),
        ("zh", 200.0),
        ("zh_TW", 300.0),
        ("ko", 500.0),
    ] {
        folder.install(locale);
        assert_eq!(widths("中", &style()), [width], "{locale}");
    }
}

#[test]
fn han_characters_keep_their_language_beside_other_scripts() {
    let folder = han_fonts().with("a.ttf", &MadeFont::new("A KR", &['한', HAN]).advance(900));
    folder.install("ja_JP.UTF-8");
    assert_eq!(widths("한", &style()), [900.0]);
    assert_eq!(widths("中", &style()), [100.0]);
}

#[test]
fn the_app_language_goes_before_the_locale_and_can_change() {
    let folder = han_fonts();
    folder.install("ko_KR.UTF-8");
    let chosen = RwSignal::new(Some(String::from("ja")));
    let mut app = app(|| panel().child(label("中")));
    app.set_languages(["en", "ja", "zh-Hant"]);
    let language = chosen.clone();
    app.bind_language(move || language.get());
    app.frame();
    frames_until(&mut app, || joined("Made JP"));
    assert_eq!(widths("中", &style()), [100.0]);
    chosen.set(Some(String::from("zh-Hant")));
    app.frame();
    frames_until(&mut app, || joined("Made TC"));
    assert_eq!(widths("中", &style()), [300.0]);
    chosen.set(Some(String::from("en")));
    app.frame();
    frames_until(&mut app, || joined("Made KR"));
    assert_eq!(widths("中", &style()), [500.0]);
}

#[test]
fn a_language_that_changes_during_the_search_still_chooses_the_font() {
    let folder = han_fonts();
    folder.install("ja");
    TextLayout::new("中", &style(), None);
    TextSystem::with(|system| {
        let machine = system.machine.as_mut().expect("the test installed it");
        machine.locale = Some(String::from("ko"));
    });
    wait();
    assert_eq!(widths("中", &style()), [500.0]);
}

#[test]
fn an_emoji_prefers_a_font_for_emoji_and_a_symbol_one_for_symbols() {
    let folder = Folder::new()
        .with("a.ttf", &MadeFont::new("A Sans", &['😀', '⟰']).advance(100))
        .with(
            "b.ttf",
            &MadeFont::new("B Emoji", &['😀', '⟰']).advance(200),
        )
        .with(
            "c.ttf",
            &MadeFont::new("C Symbols", &['😀', '⟰']).advance(300),
        );
    folder.install("");
    assert_eq!(widths("😀", &style()), [200.0]);
    folder.install("");
    assert_eq!(widths("⟰", &style()), [300.0]);
}

#[test]
fn only_text_that_lacked_something_is_laid_out_again() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Made", &[HAN]));
    folder.install("");
    let mut app = app(|| {
        panel()
            .child(label("plain"))
            .child(label("中"))
            .child(rich_text(Rc::from([span("plain too", false)])))
            .child(rich_text(Rc::from([span("rich 中", false)])))
            .child(text_input(RwSignal::new(String::from("input"))))
            .child(text_area(RwSignal::new(String::from("area"))))
    });
    app.frame();
    let before = SHAPES.with(Cell::get);
    let (_, counts) = TextSystem::frame_counts(|| frames_until(&mut app, || joined("Made")));
    app.frame();
    let labels = SHAPES.with(Cell::get) - before;
    assert_eq!(labels, 1, "the label shapes once");
    assert_eq!(counts.shapes, 2, "so does the rich text");
}

#[test]
fn every_text_widget_shows_what_was_found() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Made", &[HAN]));
    folder.install("");
    let mut app = app(|| {
        panel()
            .child(label("中"))
            .child(label("中"))
            .child(label("中"))
            .child(rich_text(Rc::from([span("中", false), span("中", true)])))
            .child(text_input(RwSignal::new(String::from("中"))))
            .child(text_input(RwSignal::new(String::new())).placeholder("中"))
            .child(text_area(RwSignal::new(String::from("中"))))
    });
    assert_eq!(painted(&mut app), (8, 8));
    let after = frames_until(&mut app, || joined("Made"));
    assert_eq!(after, (0, 8));
}

#[test]
fn a_binding_that_measures_text_runs_again_only_when_it_lacked_something() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Made", &[HAN]));
    folder.install("");
    let runs = Rc::new([Cell::new(0), Cell::new(0)]);
    let counted = Rc::clone(&runs);
    let mut app = app(move || {
        let measured = |index: usize, text: &'static str| {
            let counted = Rc::clone(&counted);
            label(move || {
                counted[index].set(counted[index].get() + 1);
                TextLayout::new(text, &style(), None);
                String::from("x")
            })
        };
        panel().child(measured(0, "plain")).child(measured(1, "中"))
    });
    app.frame();
    frames_until(&mut app, || joined("Made"));
    app.frame();
    assert_eq!([runs[0].get(), runs[1].get()], [1, 2]);
}

#[test]
fn a_named_family_is_found_with_all_of_its_weights() {
    let made = MadeFont::new("Inter", &['a']);
    let folder = Folder::new()
        .with("a.ttf", &made.clone().advance(700))
        .with("deep/er/b.ttf", &made.weight(700).advance(900));
    folder.install("");
    let regular = named("inter");
    let first = TextLayout::new("a", &regular, None);
    assert!(first.waits);
    assert_eq!(widths("a", &regular), [700.0]);
    let bold = TextStyle {
        weight: crate::FontWeight::BOLD,
        ..regular
    };
    assert_eq!(widths("a", &bold), [900.0]);
}

#[test]
fn an_unknown_family_is_reported_once_the_search_is_over() {
    let folder = Folder::new();
    folder.install("");
    let warnings = || TextSystem::with(|system| system.has_reported("Nowhere"));
    TextLayout::new("a", &named("Nowhere"), None);
    assert!(!warnings());
    wait();
    assert!(!TextLayout::new("a", &named("Nowhere"), None).waits);
    assert!(warnings());
}

#[test]
fn a_family_of_the_program_gets_no_face_of_the_machine() {
    let bundled = "Noto Sans";
    let folder = Folder::new()
        .with("a.ttf", &MadeFont::new(bundled, &['a', HAN]).weight(500))
        .with("b.ttf", &MadeFont::new("Other", &[HAN]).advance(300));
    folder.install("");
    assert_eq!(widths("中", &style()), [300.0]);
    TextSystem::with(|system| {
        let family = system.fonts.collection.family_by_name(bundled);
        let faces = family.expect("it is bundled").fonts().len();
        assert_eq!(faces, 4);
    });
}

#[test]
fn a_font_of_the_app_takes_the_place_of_the_one_of_the_machine() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Inter", &['a', 'b']).advance(700));
    folder.install("");
    assert_eq!(widths("a", &named("Inter")), [700.0]);
    let own = MadeFont::new("Inter", &['a']).advance(300).file();
    TextSystem::with(|system| system.register_font(own)).expect("it is a font");
    assert_eq!(widths("a", &named("Inter")), [300.0]);
    assert_ne!(widths("b", &named("Inter")), [700.0]);
}

#[test]
fn the_families_of_the_machine_are_listed_once_they_are_read() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Inter", &['a']));
    folder.install("");
    let has = || TextSystem::family_names().contains(&String::from("Inter"));
    let before = TextSystem::font_generation_untracked();
    assert!(!has());
    wait();
    assert!(has());
    assert!(TextSystem::font_generation_untracked() > before);
}

#[test]
fn a_part_of_a_family_does_not_stand_for_all_of_it() {
    let file = |fonts: &[MadeFont]| {
        let fonts: Vec<Vec<u8>> = fonts.iter().map(MadeFont::file).collect();
        let fonts: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
        smudge_test::font_collection(&fonts)
    };
    let two = MadeFont::new("Two", &['a']);
    let folder = Folder::new().with("b.ttf", &two.clone().weight(700).advance(900));
    folder.write(
        "a.ttc",
        &file(&[MadeFont::new("One", &[HAN]), two.advance(700)]),
    );
    folder.install("");
    TextLayout::new("中", &style(), None);
    wait();
    let bold = TextStyle {
        weight: crate::FontWeight::BOLD,
        ..named("Two")
    };
    assert_eq!(widths("a", &bold), [900.0]);
}

#[cfg(unix)]
#[test]
fn bad_files_and_folders_neither_stop_nor_break_the_search() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let good = MadeFont::new("Good", &[HAN]).advance(700);
    let folder = Folder::new().with("z/good.ttf", &good);
    let root = &folder.0;
    let file = MadeFont::new("Broken", &[HAN]).file();
    folder.write("empty.ttf", b"");
    folder.write("text.otf", b"this is no font");
    folder.write("half.ttf", &file[..file.len() / 2]);
    folder.write("many.ttc", b"ttcf\0\x01\0\0\xff\xff\xff\xff\0\0\0\0");
    for at in (0..file.len()).step_by(7) {
        let mut broken = file.clone();
        broken[at] ^= 0xff;
        folder.write(&format!("broken/{at}.ttf"), &broken);
    }
    let huge = fs::File::create(root.join("huge.ttf")).expect("it is writable");
    huge.set_len(1 << 40)
        .or_else(|_| huge.set_len(1 << 32))
        .expect("it has holes");
    for name in ["one", "two", "three"] {
        symlink(root, root.join(name)).expect("links work");
        symlink(root.join("z"), root.join("z").join(name)).expect("links work");
    }
    symlink(root.join("nowhere"), root.join("lost.ttf")).expect("links work");
    symlink(root.join("self.ttf"), root.join("self.ttf")).expect("links work");
    let pipe = std::process::Command::new("mkfifo")
        .arg(root.join("pipe.ttf"))
        .status();
    assert!(pipe.expect("mkfifo runs").success());
    folder.write("closed/font.ttf", &file);
    folder.write("closed.ttf", &file);
    for name in ["closed", "closed.ttf"] {
        let none = fs::Permissions::from_mode(0o000);
        fs::set_permissions(root.join(name), none).expect("it is ours");
    }

    folder.install("");
    assert_eq!(widths("中", &named("Good")), [700.0]);
    assert_eq!(widths("中", &style()).len(), 1);

    let all = fs::Permissions::from_mode(0o700);
    fs::set_permissions(root.join("closed"), all).expect("it is ours");
}

#[test]
fn a_file_that_went_away_after_the_scan_changes_nothing() {
    let folder = Folder::new().with("a.ttf", &MadeFont::new("Made", &[HAN]));
    folder.install("");
    TextSystem::family_names();
    wait();
    fs::remove_file(folder.0.join("a.ttf")).expect("it is there");
    let missing = widths("中", &style());
    assert_eq!(missing.len(), 1);
    assert!(!joined("Made"));
}

#[test]
fn the_folders_follow_the_environment() {
    let folders = |set: &[(&str, &str)]| {
        let read = |name: &str| {
            let found = set.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| value.into())
        };
        let folders = font_folders(read);
        folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect::<Vec<_>>()
    };
    let shared = ["/usr/local/share/fonts", "/usr/share/fonts"];
    assert_eq!(folders(&[]), shared);
    assert_eq!(
        folders(&[("HOME", "/me")]),
        ["/me/.local/share/fonts", shared[0], shared[1], "/me/.fonts"]
    );
    assert_eq!(
        folders(&[
            ("HOME", "/me"),
            ("XDG_DATA_HOME", "/own"),
            ("XDG_DATA_DIRS", "/a:relative:/b")
        ]),
        [
            "/own/fonts",
            "/a/fonts",
            "/b/fonts",
            shared[0],
            shared[1],
            "/me/.fonts"
        ]
    );
}

#[test]
fn a_language_names_the_shapes_of_its_characters() {
    for (tag, han) in [
        ("ja", Some(Han::Japanese)),
        ("ko-KR", Some(Han::Korean)),
        ("zh", Some(Han::Simplified)),
        ("zh-Hans-HK", Some(Han::HongKong)),
        ("zh-Hant", Some(Han::Traditional)),
        ("zh_MO.UTF-8", Some(Han::HongKong)),
        ("yue", Some(Han::HongKong)),
        ("jam", None),
        ("C.UTF-8", None),
    ] {
        assert_eq!(han_of_tag(tag), han, "{tag}");
    }
}
