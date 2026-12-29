//! Styles of painted details, through the same public hooks as a custom widget.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::{Element, Placement};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{FontFamily, Length, Part, Style, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, ColorValue, Theme};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Widget, panel};
use smudge_test::Harness;

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const INSIDE: Point = Point { x: 8.0, y: 8.0 };

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("parts.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

fn fill(cx: &PaintCx<'_>, out: &mut Vec<PaintOp>, color: Color) {
    out.push(PaintOp::FillRect {
        rect: cx.rect,
        radius: Corners::ZERO,
        brush: color.into(),
    });
}

struct Details;

impl Widget for Details {
    fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        let part = cx.part(Part::Selection);
        assert_eq!(part.text.size, Some(21.0));
        assert_eq!(part.text.weight, Some(700));
        assert_eq!(part.text.line_height, Some(1.5));
        assert_eq!(part.text.italic, Some(true));
        assert_eq!(part.text.family.as_deref(), Some(&[FontFamily::Serif][..]));
        assert_eq!(part.text.color, Some(RED.into()));
        assert_eq!(
            part.paint.background,
            Some(Color::rgba(0, 95, 204, 96).into())
        );
        assert_eq!(part.paint.border_color, None);
        assert_eq!(part.layout, Style::default().layout);
        assert_eq!(
            cx.part(Part::Code).text.family.as_deref(),
            Some(&[FontFamily::Monospace][..])
        );
        assert_eq!(cx.part(Part::Code).paint, Style::default().paint);
        assert_eq!(
            cx.part(Part::Placeholder).text.color,
            Some(cx.theme.color(ColorToken::TEXT_MUTED).into())
        );
        assert_eq!(
            cx.part(Part::Link).text.color,
            Some(cx.theme.color(ColorToken::LINK).into())
        );
        assert!(cx.part(Part::Link).paint.underline);
        assert_eq!(cx.style.paint.background, Some(BLUE.into()));
        assert!(!cx.style.paint.underline);
        assert_eq!(cx.text().color, RED);
    }
}

#[test]
fn default_details_inherit_only_text_and_match_the_synthetic_painter() {
    let mut h = Harness::new(80.0, 40.0, 1.0, || {
        panel()
            .font_size(21.0)
            .font_weight(700)
            .italic(true)
            .font_family(FontFamily::Serif)
            .line_height(1.5)
            .text_color(RED)
            .child(
                Element::new(Details)
                    .width(px(40.))
                    .height(px(30.))
                    .background(BLUE),
            )
    });
    assert!(h.frame().nodes_painted >= 2);
    let mut style = Style::default();
    style.text.color = Some(RED.into());
    style.text.family = Some(FontFamily::Serif.into());
    style.text.size = Some(21.0);
    style.text.weight = Some(700);
    style.text.line_height = Some(1.5);
    style.text.italic = Some(true);
    style.paint.background = Some(BLUE.into());
    let rect = Rect::new(0., 0., 40., 30.);
    let theme = Theme::light();
    let table = RefCell::default();
    let cx = PaintCx::synthetic(rect, rect, &style, &theme, 0., false, &table);
    Details.paint(&cx, &mut Vec::new());
}

struct Swatch(Part);

impl Widget for Swatch {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let part = cx.part(self.0);
        let value = part
            .paint
            .background
            .or(part.text.color)
            .expect("computed part ink");
        fill(cx, out, value.resolve(cx.theme));
    }
}

fn swatch(part: Part) -> Element<Swatch> {
    Element::new(Swatch(part))
        .style_name("sample")
        .width(px(30.))
        .height(px(24.))
}

#[test]
fn paint_only_widgets_follow_part_origins_layers_and_important_without_node_changes() {
    let mut h = Harness::new(80., 40., 1., || {
        panel()
            .row()
            .child(swatch(Part::Link).class("watch"))
            .child(swatch(Part::Code).text_color(Color::BLACK))
    });
    h.app().set_desktop_stylesheets(vec![sheet(
        ".watch::link {color:red} sample:hover::link{color:green}",
    )]);
    h.app().add_stylesheet(sheet(
        "::link {color:blue} .watch::link, .watch::link {color:red; color:purple} ::link {color:yellow}",
    ));
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([128, 0, 128, 255]));
    assert_eq!(h.pixel(38, 8), Some([0, 0, 0, 255]));
    h.move_to(INSIDE);
    let frame = h.frame();
    assert!(!frame.layout_ran);
    assert_eq!(frame.nodes_painted, 1);
    assert_eq!(h.pixel(8, 8), Some([0, 128, 0, 255]));
    h.app()
        .add_stylesheet(sheet("::link {color:blue !important}"));
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
    h.app()
        .set_desktop_stylesheets(vec![sheet("::link {color:red !important}")]);
    let frame = h.frame();
    assert!(!frame.layout_ran);
    assert_eq!(frame.nodes_painted, 1);
    assert_eq!(h.pixel(8, 8), Some([255, 0, 0, 255]));
    h.app().set_desktop_stylesheets(vec![]);
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn replacing_part_scopes_reaches_an_overlay_without_leaking_to_the_node() {
    let selected = RwSignal::new(true);
    let class = selected.clone();
    let mut h = Harness::new(100., 100., 1., move || {
        panel().child(
            panel()
                .class_if("hot", move || class.get())
                .width(px(50.))
                .height(px(24.))
                .text_color(RED)
                .overlay(RwSignal::new(true), Placement::Below, || swatch(Part::Code)),
        )
    });
    h.app().add_stylesheet(sheet(
        ".hot { --chip: blue; } .hot sample::code { background: var(--chip); }
        @media (prefers-color-scheme:dark) { .hot sample::code { --chip:lime; } }",
    ));
    for (on, scheme, expected) in [
        (true, ColorScheme::Light, [0, 0, 255, 255]),
        (true, ColorScheme::Dark, [0, 255, 0, 255]),
        (false, ColorScheme::Dark, [255, 0, 0, 255]),
        (true, ColorScheme::Dark, [0, 255, 0, 255]),
        (true, ColorScheme::Light, [0, 0, 255, 255]),
    ] {
        selected.set(on);
        h.app().set_color_scheme(Some(scheme));
        h.frame();
        assert_eq!(h.pixel(8, 28), Some(expected));
        assert_eq!(h.pixel(8, 8), Some([255; 4]));
        h.assert_matches_full_repaint();
    }
}

struct Ruler(f32);

impl Widget for Ruler {
    fn measured_parts(&self) -> &'static [Part] {
        &[Part::Code]
    }

    fn part_changed(&mut self, part: Part, style: &Style) -> Dirty {
        assert_eq!(part, Part::Code);
        let scale = if style.text.family.as_deref() == Some(&[FontFamily::Serif][..]) {
            2.
        } else {
            1.
        };
        let width = match style.layout.width {
            Length::Px(width) => width,
            _ => style.text.size.expect("computed font size") * scale,
        };
        if self.0 != width {
            self.0 = width;
            Dirty::Layout
        } else {
            Dirty::Clean
        }
    }

    fn measure(&mut self, _: MeasureInput) -> Option<Size> {
        Some(Size {
            width: self.0,
            height: 20.,
        })
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let code = cx.part(Part::Code);
        fill(
            cx,
            out,
            code.paint
                .background
                .map_or(RED, |color| color.resolve(cx.theme)),
        );
    }
}

#[test]
fn measured_parts_reflow_before_paint_and_a_paint_change_alone_skips_layout() {
    let zoom = RwSignal::new(false);
    let class = zoom.clone();
    let mut h = Harness::new(120., 24., 1., move || {
        panel()
            .row()
            .font_size(20.)
            .child(Element::new(Ruler(0.)).class_if("zoom", move || class.get()))
    });
    h.frame();
    assert_eq!(h.pixel(19, 8), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(21, 8), Some([255; 4]));
    h.app().add_stylesheet(sheet(
        "::code { font-size: 1.5em } .zoom::code { font-family: serif }
        .zoom:hover::code { background: blue }",
    ));
    assert!(h.frame().layout_ran);
    assert_eq!(h.pixel(29, 8), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(31, 8), Some([255; 4]));
    zoom.set(true);
    assert!(h.frame().layout_ran);
    assert_eq!(h.pixel(59, 8), Some([255, 0, 0, 255]));
    h.move_to(INSIDE);
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(59, 8), Some([0, 0, 255, 255]));
    zoom.set(false);
    assert!(h.frame().layout_ran);
    assert_eq!(h.pixel(59, 8), Some([255; 4]));
    assert_eq!(h.pixel(29, 8), Some([255, 0, 0, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn a_hovered_part_that_shrinks_its_node_stays_hovered_until_the_pointer_moves() {
    let mut h = Harness::new(120., 24., 1., || {
        panel().row().child(Element::new(Ruler(0.)).class("word"))
    });
    h.app().add_stylesheet(sheet(
        ".word::code { font-size:80px } .word:hover::code {font-size:20px; background:blue}",
    ));
    h.frame();
    assert_eq!(h.pixel(50, 8), Some([255, 0, 0, 255]));
    h.move_to(Point { x: 50., y: 8. });
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(50, 8), Some([255; 4]));
    h.move_to(Point { x: 105., y: 8. });
    h.frame();
    assert_eq!(h.pixel(50, 8), Some([255, 0, 0, 255]));
}

#[test]
fn current_color_in_a_part_tracks_the_hosts_sample_without_a_second_spring() {
    let active = RwSignal::new(false);
    let source = active.clone();
    let mut h = Harness::new(100., 40., 1., move || {
        panel()
            .row()
            .text_color(move || {
                if source.get() {
                    BLUE.into()
                } else {
                    RED.into()
                }
            })
            .transition(Spring::SMOOTH)
            .child(swatch(Part::Selection))
            .child(panel().class("comparison").width(px(30.)).height(px(24.)))
    });
    h.app().add_stylesheet(sheet(
        ".comparison { background:currentColor } ::selection { background:currentColor }",
    ));
    h.frame();
    active.set(true);
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([255, 0, 0, 255]));
    h.advance(Duration::from_millis(48));
    assert_ne!(h.pixel(8, 8), Some([255, 0, 0, 255]));
    assert_ne!(h.pixel(8, 8), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(8, 8), h.pixel(38, 8));
    h.assert_matches_full_repaint();
    h.advance(Duration::from_secs(3));
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
}

struct CaptureFamily(Rc<RefCell<Option<Weak<[FontFamily]>>>>);

impl Widget for CaptureFamily {
    fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        self.0
            .replace(cx.part(Part::Code).text.family.as_ref().map(Rc::downgrade));
    }
}

#[test]
fn removing_a_part_reader_releases_its_computed_family_and_remount_starts_fresh() {
    let captured = Rc::new(RefCell::new(None));
    let record = captured.clone();
    let mut h = Harness::new(40., 40., 1., move || Element::new(CaptureFamily(record)));
    h.app().add_stylesheet(sheet(
        "::code { --face: 'Local face'; font-family:var(--face); }",
    ));
    h.frame();
    let prior = captured
        .borrow_mut()
        .take()
        .expect("paint requested the face");
    assert_eq!(
        prior.upgrade().as_deref(),
        Some(&[FontFamily::named("Local face")][..])
    );
    h.app().remount(|| swatch(Part::Link));
    h.frame();
    assert!(prior.upgrade().is_none());
    assert_eq!(h.pixel(8, 8), Some([11, 87, 208, 255]));
}

#[test]
fn invalid_part_names_report_the_nearby_spelling_and_recover_at_the_next_rule() {
    let parsed = Stylesheet::parse(
        "names.css",
        "sample::cdoe{color:red} sample::code {color:blue}",
    );
    assert_eq!(parsed.diagnostics().len(), 1);
    let error = &parsed.diagnostics()[0];
    assert!(error.message.contains("code"), "{error}");
    let mut h = Harness::new(40., 40., 1., || swatch(Part::Code));
    h.app().add_stylesheet(parsed);
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
}

struct CaptureSelection(Rc<Cell<Option<ColorValue>>>);

impl Widget for CaptureSelection {
    fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
        self.0.set(cx.part(Part::Selection).paint.background);
    }
}

#[test]
fn selection_follows_live_accent_then_scoped_and_local_token_overrides() {
    let captured = Rc::new(Cell::new(None));
    let record = captured.clone();
    let active = RwSignal::new(false);
    let scope = active.clone();
    let mut h = Harness::new(100., 100., 1., move || {
        panel().child(
            panel()
                .width(px(50.))
                .height(px(24.))
                .class_if("override", move || scope.get())
                .overlay(RwSignal::new(true), Placement::Below, move || {
                    Element::new(CaptureSelection(record.clone()))
                        .style_name("edit")
                        .width(px(50.))
                        .height(px(24.))
                        .text_color(BLUE)
                }),
        )
    });
    let sheet_index = RwSignal::new(0);
    let read = sheet_index.clone();
    h.app().bind_stylesheet(move || match read.get() {
        0 => sheet(":root { --accent:red }"),
        1 => sheet(":root { --accent:#00ff0080 }"),
        2 => sheet(":root { --selection: #11223344 }"),
        3 => Stylesheet::new().tokens(|tokens| {
            tokens.color(ColorToken::SELECTION, RED);
        }),
        _ => sheet("edit::selection { --selection: currentColor }"),
    });
    h.app().add_stylesheet(sheet(
        ".override { --chip:purple; --selection:var(--chip) }",
    ));
    for (index, scoped, expected) in [
        (0, false, Color::rgba(255, 0, 0, 96)),
        (1, false, Color::rgba(0, 255, 0, 48)),
        (2, false, Color::rgba(17, 34, 51, 68)),
        (3, false, RED),
        (3, true, Color::rgb(128, 0, 128)),
        (4, true, BLUE),
        (2, true, Color::rgb(128, 0, 128)),
        (2, false, Color::rgba(17, 34, 51, 68)),
    ] {
        sheet_index.set(index);
        active.set(scoped);
        h.frame();
        assert_eq!(captured.get(), Some(expected.into()));
    }
    h.app()
        .set_desktop_stylesheets(vec![sheet(":root { --selection: red !important }")]);
    h.frame();
    assert_eq!(captured.get(), Some(RED.into()));
    h.app().set_desktop_stylesheets(vec![]);
    h.frame();
    assert_eq!(captured.get(), Some(Color::rgba(17, 34, 51, 68).into()));
}

#[test]
fn an_invalid_local_selection_token_warns_once_and_keeps_the_host_value() {
    const CHILD: &str = "SMUDGE_PART_DIAGNOSTIC_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let mut h = Harness::new(40., 40., 1., || swatch(Part::Selection));
        h.app().add_stylesheet(sheet(
            "sample { --selection:blue } sample::selection { --selection: nonsense }",
        ));
        for scheme in [ColorScheme::Light, ColorScheme::Dark, ColorScheme::Light] {
            h.app().set_color_scheme(Some(scheme));
            h.frame();
            assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
        }
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "an_invalid_local_selection_token_warns_once_and_keeps_the_host_value",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("run child process");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches("parts.css:").count(), 1, "{stderr}");
}

const MISSING: ColorToken = ColorToken("missing-ink");

#[test]
fn a_part_can_override_a_missing_token_before_paint() {
    let mut h = Harness::new(40., 40., 1., || {
        panel().text_color(MISSING).child(swatch(Part::Code))
    });
    h.app()
        .add_stylesheet(sheet("sample::code { --missing-ink: red; color:blue; }"));
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([0, 0, 255, 255]));
}

#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "the theme defines no color token named \"missing-ink\"")
)]
fn a_part_reading_inherited_ink_checks_the_winner_even_if_magenta_did_not_change() {
    let missing = RwSignal::new(false);
    let read = missing.clone();
    let mut h = Harness::new(40., 40., 1., move || {
        panel()
            .text_color(move || {
                if read.get() {
                    MISSING.into()
                } else {
                    Color::rgb(255, 0, 255).into()
                }
            })
            .child(swatch(Part::Code))
    });
    h.app().add_stylesheet(sheet(
        "sample::code { --missing-ink: red; color: currentColor }",
    ));
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([255, 0, 255, 255]));
    missing.set(true);
    h.frame();
    assert_eq!(h.pixel(8, 8), Some([255, 0, 255, 255]));
}

fn check_hovered_part(css: &str) {
    let mut h = Harness::new(120., 24., 1., || {
        panel()
            .row()
            .font_family(FontFamily::Serif)
            .font_size(20.)
            .child(Element::new(Ruler(0.)).class("word"))
    });
    h.app().add_stylesheet(sheet(css));
    h.frame();
    assert_eq!(h.pixel(39, 8), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(40, 8), Some([255; 4]));
    for x in [30., 8., 30.] {
        h.move_to(Point { x, y: 8. });
        assert!(h.frame().layout_ran);
        assert_eq!(h.pixel(19, 8), Some([0, 0, 255, 255]));
        assert_eq!(h.pixel(20, 8), Some([255; 4]));
        h.assert_matches_full_repaint();
        h.move_to(Point { x: 90., y: 8. });
        assert!(h.frame().layout_ran);
        assert_eq!(h.pixel(39, 8), Some([255, 0, 0, 255]));
        assert_eq!(h.pixel(40, 8), Some([255; 4]));
    }
}

#[test]
fn a_hovered_part_can_reset_an_inherited_font_family_without_losing_hover() {
    check_hovered_part(
        ".word::code { font-family:inherit }
         .word:hover::code { font-family:initial; background:blue }",
    );
}

#[test]
fn a_hovered_part_can_shrink_its_measured_width_without_losing_hover() {
    check_hovered_part(
        ".word::code { width:40px }
         .word:hover::code { width:20px; background:blue }",
    );
}

#[test]
fn a_paint_difference_alone_does_not_hold_a_measured_parts_hover() {
    let mut h = Harness::new(120., 24., 1., || {
        panel().row().child(Element::new(Ruler(0.)).class("word"))
    });
    h.app().add_stylesheet(sheet(
        ".word::code { font-size:40px }
         .word:hover::code { font-size:20px; background:blue }",
    ));
    h.frame();
    h.move_to(Point { x: 30., y: 8. });
    h.frame();
    assert_eq!(h.pixel(19, 8), Some([0, 0, 255, 255]));
    h.app()
        .add_stylesheet(sheet(".word::code { font-size:20px }"));
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(19, 8), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(20, 8), Some([255; 4]));
}

#[test]
fn shared_part_rules_follow_overlay_hosts_and_merge_with_conditional_owners() {
    let host = Stylesheet::parse(
        "a-host.css",
        "host { opacity: 1; }
         host sample::code { background: green; }
         host:hover sample::code { background: blue; }",
    );
    let owner = Stylesheet::parse(
        "z-sample.css",
        "sample { opacity: 1; }
         host sample::code { background: red; }
         @media (prefers-color-scheme: dark) {
             host.active sample::code { background: white; }
         }",
    );
    assert!(host.diagnostics().is_empty());
    assert!(owner.diagnostics().is_empty());
    for (first, second) in [(host.clone(), owner.clone()), (owner, host)] {
        let mut h = Harness::new(100., 100., 1., move || {
            panel().child(
                panel()
                    .style_name("host")
                    .class("active")
                    .default_stylesheet(first)
                    .default_stylesheet(second)
                    .width(px(50.))
                    .height(px(24.))
                    .overlay(RwSignal::new(true), Placement::Below, || swatch(Part::Code)),
            )
        });
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([0, 128, 0, 255]));
        h.move_to(INSIDE);
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([0, 0, 255, 255]));
        h.move_to(Point { x: 80., y: 80. });
        h.app().set_color_scheme(Some(ColorScheme::Dark));
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([255; 4]));
        let red = sheet("::code { background: red !important; }");
        h.app().set_desktop_stylesheets(vec![red.clone()]);
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([255, 0, 0, 255]));
        h.app().add_stylesheet(red);
        h.app()
            .add_stylesheet(sheet("::code { background: blue !important; }"));
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([255, 0, 0, 255]));
        h.app().set_desktop_stylesheets(Vec::new());
        h.frame();
        assert_eq!(h.pixel(8, 28), Some([0, 0, 255, 255]));
        h.assert_matches_full_repaint();
    }
}

#[test]
fn part_notifications_read_the_settings_that_selected_the_style() {
    use smudge_core::window;

    struct Probe {
        calls: Rc<Cell<u32>>,
        preference: smudge_core::reactive::Memo<(bool, ColorScheme)>,
    }
    impl Widget for Probe {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}

        fn measured_parts(&self) -> &'static [Part] {
            &[Part::Code]
        }

        fn part_changed(&mut self, _: Part, style: &Style) -> Dirty {
            assert_eq!(style.layout.width == px(20.), window::reduced_motion());
            assert_eq!(
                style.layout.height == px(20.),
                window::color_scheme() == ColorScheme::Dark
            );
            assert_eq!(
                self.preference.get(),
                (window::reduced_motion(), window::color_scheme())
            );
            self.calls.set(self.calls.get() + 1);
            Dirty::Paint
        }
    }

    let calls = Rc::new(Cell::new(0));
    let mut h = Harness::new(40., 40., 1., || {
        Element::new(Probe {
            calls: calls.clone(),
            preference: smudge_core::reactive::Memo::new(|| {
                (window::reduced_motion(), window::color_scheme())
            }),
        })
        .class("probe")
    });
    h.app().add_stylesheet(sheet(
        ".probe::code { width:10px; height:10px }
         @media (prefers-reduced-motion: reduce) { .probe::code { width:20px } }
         @media (prefers-color-scheme: dark) { .probe::code { height:20px } }",
    ));
    h.frame();
    calls.set(0);
    h.app().set_system_reduced_motion(true);
    h.app().set_system_color_scheme(Some(ColorScheme::Dark));
    h.app().set_reduced_motion(false);
    h.app().set_color_scheme(Some(ColorScheme::Light));
    assert_eq!(calls.get(), 4);
    h.app().bind_color_scheme(|| None);
    h.frame();
    assert_eq!(calls.get(), 5);
}

#[test]
fn child_direction_is_notified_before_its_inherited_part_style_changes() {
    use WritingDirection::{LeftToRight, RightToLeft};
    use smudge_core::style::{EdgeValues, WritingDirection};
    use smudge_core::theme::LengthValue;

    struct Child {
        direction: WritingDirection,
        observed: Rc<RefCell<Vec<(WritingDirection, LengthValue)>>>,
    }
    impl Widget for Child {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn writing_direction_changed(&mut self, direction: WritingDirection) {
            self.direction = direction;
        }
        fn measured_parts(&self) -> &'static [Part] {
            &[Part::Code]
        }
        fn part_changed(&mut self, _: Part, style: &Style) -> Dirty {
            let left = style.layout.padding.resolve(self.direction).left;
            self.observed.borrow_mut().push((self.direction, left));
            Dirty::Paint
        }
    }
    let observed = Rc::new(RefCell::new(Vec::new()));
    let mut h = Harness::new(120., 60., 1., || {
        panel().width(px(100.)).child(
            Element::new(Child {
                direction: LeftToRight,
                observed: observed.clone(),
            })
            .class("child")
            .padding_edges(EdgeValues::Logical {
                start: 20.,
                end: 4.,
                top: 0.,
                bottom: 0.,
            }),
        )
    });
    h.app().add_stylesheet(sheet(
        ".child { width: inherit } .child::code { padding-left: inherit }",
    ));
    h.frame();
    for (direction, left) in [(RightToLeft, 4.), (LeftToRight, 20.)] {
        observed.borrow_mut().clear();
        h.app().set_writing_direction(direction);
        assert_eq!(&*observed.borrow(), &[(direction, px(left).into())]);
    }
}
