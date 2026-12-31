//! Mounted controls and their parts, as a theme sees them.

use std::rc::Rc;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Key, PointerButton};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, TextAlign, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label, text_input};
use smudge_widgets::{
    ButtonExt, Column, ContextMenuExt, FieldExt, Toast, ToastKind, Toasts, button, checkbox,
    collapsible, column, default_stylesheet, dropdown, field, hyperlink, menu, menu_bar,
    menu_check_item, menu_item, menu_separator, modal, number_field, progress, radio_group,
    range_slider, scroll, separator, slider, spinner, submenu, switch, table, tabs, title_area,
    toast_host, tree_view,
};

const NAMES: &str = "
    button label hyperlink separator field
    checkbox checkbox-box mark switch switch-track switch-thumb
    radio-group radio radio-circle radio-dot
    slider slider-track slider-fill slider-thumb range-slider
    number-field text-input number-editor number-divider number-steppers number-stepper
    progress spinner dropdown listbox option
    collapsible collapsible-header disclosure collapsible-content backdrop dialog
    menu-bar menu-title menu menu-item menu-shortcut menu-check-space menu-arrow menu-separator
    tabs tab-scroll tab-list tab tab-panel toast-host toast
    scroll-view scrollbar scrollbar-thumb drop-indicator split split-divider
    table table-header table-header-cell table-heading table-sort-arrow table-resize-handle
    table-row table-cell tree tree-item
    color-picker color-swatch color-popup color-square color-gradient color-marker
    dock dock-strip dock-tab dock-close dock-panel dock-drag-preview dock-drop-zone
    dock-floating dock-grip";

#[test]
fn the_default_sheet_selects_every_control_and_part_without_diagnostics() {
    let sheet = default_stylesheet();
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let css = include_str!("../src/default.css");
    let plain: String = css
        .split("/*")
        .map(|part| part.split_once("*/").map_or(part, |(_, rest)| rest))
        .collect();
    let mut subjects = Vec::new();
    for rule in plain.split_terminator('}') {
        if rule.trim().is_empty() {
            continue;
        }
        let (selectors, declarations) = rule.split_once('{').expect("a flat rule");
        assert!(!declarations.trim().is_empty() && !declarations.contains('{'));
        for selector in selectors.split(',') {
            let target = selector
                .split_ascii_whitespace()
                .next_back()
                .expect("a target");
            let name = target.split(['.', ':']).next().expect("a name");
            if matches!(name, "label" | "text-input") {
                assert!(
                    selector.split_ascii_whitespace().count() > 1,
                    "{selector} needs a widget ancestor"
                );
            }
            subjects.push(name);
        }
    }
    for name in NAMES.split_ascii_whitespace() {
        assert!(subjects.contains(&name), "no default selects {name}");
    }
}

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

fn scene<E: IntoElement + 'static>(build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(build())
    });
    window.app().set_reduced_motion(true);
    let css = RwSignal::new(String::new());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.frame();
    Scene { window, css }
}

impl Scene {
    fn apply(&mut self, css: String) {
        self.css.set(css);
        self.window.frame();
        self.window.assert_matches_full_repaint();
    }

    /// Detects magenta even where glyph coverage or disabled opacity blends it.
    fn marked(&self, x: u32, y: u32) -> bool {
        let [r, g, b, _] = self.window.pixel(x, y).expect("inside the test surface");
        r.min(b).saturating_sub(g) > 48
    }

    #[track_caller]
    fn background(&mut self, selector: &str, x: u32, y: u32) {
        self.apply(format!("{selector} {{ background: #ff00ff; }}"));
        assert!(self.marked(x, y), "{selector} at ({x}, {y})");
    }

    #[track_caller]
    fn ink(&mut self, selector: &str, [left, top, right, bottom]: [u32; 4]) {
        self.apply(format!("{selector} {{ color: #ff00ff; }}"));
        assert!(
            (top..bottom).any(|y| (left..right).any(|x| self.marked(x, y))),
            "expected {selector} ink inside ({left}, {top}) to ({right}, {bottom})"
        );
    }
}

#[test]
fn the_public_sheet_gives_a_custom_button_the_registered_look() {
    let real = scene(|| button("Save").primary());
    let custom = scene(|| {
        panel()
            .style_name("button")
            .class("primary")
            .default_stylesheet(default_stylesheet())
            .child(label("Save").class("caption"))
    });
    let plain = scene(|| panel().child(label("Save")));
    assert!(real.window.png() != plain.window.png());
    assert!(real.window.png() == custom.window.png());
}

#[test]
fn a_scoped_thumb_rule_leaves_nested_scrollbars_alone() {
    let mut views = scene(|| {
        scroll(
            column()
                .child(
                    scroll(panel().height(px(300.0)))
                        .width(px(80.0))
                        .height(px(100.0)),
                )
                .child(panel().height(px(300.0))),
        )
        .class("files")
        .width(px(120.0))
        .height(px(150.0))
    });
    views
        .window
        .app()
        .set_color_scheme(Some(ColorScheme::Light));
    views.window.settle();
    let border = Theme::light().color(ColorToken::BORDER);
    let idle = Some([border.r, border.g, border.b, border.a]);
    assert_eq!(views.window.pixel(116, 10), idle);
    assert_eq!(views.window.pixel(76, 10), idle);

    views.apply(
        "scroll-view.files > scrollbar.vertical > scrollbar-thumb { background-color: #1764b0; }"
            .into(),
    );
    assert_eq!(views.window.pixel(116, 10), Some([0x17, 0x64, 0xb0, 255]));
    assert_eq!(views.window.pixel(76, 10), idle);
    views.apply(String::new());
    assert_eq!(views.window.pixel(116, 10), idle);
}

#[test]
fn buttons_links_and_separators_take_app_rules() {
    let mut primary = scene(|| {
        column()
            .child(button("Save").primary())
            .child(button("Other"))
    });
    primary.background("button", 8, 48);
    primary.background("button.primary", 8, 14);
    assert!(!primary.marked(8, 48));
    primary.ink("button.primary label", [10, 7, 56, 28]);
    scene(|| hyperlink("Read more", || {})).ink("hyperlink", [0, 0, 82, 20]);
    scene(separator).background("separator", 0, 15);
}

#[test]
fn fields_expose_the_heading_and_message_only_under_their_owner() {
    let mut form = scene(|| {
        column()
            .child(field("Email", text_input(RwSignal::new("wrong".to_owned()))).error("Try again"))
            .child(label("Not in field").class("message"))
    });
    form.background("field", 2, 20);
    form.ink("field.error label.name", [0, 0, 42, 18]);
    form.ink("field.error label.message", [0, 43, 64, 64]);
    assert!(!(65..84).any(|y| (0..88).any(|x| form.marked(x, y))));
}

#[test]
fn checked_controls_expose_their_boxes_marks_and_labels() {
    let mut check = scene(|| {
        column()
            .child(checkbox("On", RwSignal::new(true)))
            .child(checkbox("Off", RwSignal::new(false)))
    });
    check.background("checkbox", 24, 14);
    check.background("checkbox:checked checkbox-box", 8, 9);
    assert!(!check.marked(8, 35));
    check.ink("checkbox-box mark", [5, 5, 19, 21]);
    check.ink("checkbox label", [28, 4, 55, 22]);
    let mut toggle = scene(|| switch("Grid", RwSignal::new(true)));
    toggle.background("switch", 40, 12);
    toggle.background("switch:checked switch-track", 10, 13);
    toggle.background("switch-track switch-thumb", 26, 13);
    toggle.ink("switch label", [42, 2, 75, 24]);
    let mut group = scene(|| {
        radio_group(RwSignal::new(0))
            .option(0, "One")
            .option(1, "Two")
            .horizontal()
    });
    group.background("radio-group.horizontal", 65, 13);
    group.background("radio", 24, 13);
    group.background("radio:checked radio-circle", 6, 12);
    group.background("radio-circle radio-dot", 12, 13);
    group.ink("radio label", [27, 3, 63, 22]);
}

#[test]
fn checked_switch_thumb_stands_out_when_the_accent_matches_the_surface() {
    TextSystem::bundled_only().install();
    let mut thumbs = Vec::new();
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let on = RwSignal::new(false);
        let mut h = Harness::with_clear_color(120.0, 40.0, 1.0, ColorToken::SURFACE, || {
            panel()
                .align_items(Align::Start)
                .child(switch("Grid", on.clone()))
        });
        h.app().set_color_scheme(Some(scheme));
        h.frame();
        let off = h.png();
        let surface = h.app().root_theme().color(ColorToken::SURFACE);
        h.app().set_system_accent(Some(surface));
        assert!(!h.frame().layout_ran);
        assert!(h.png() == off);
        h.click(Point { x: 10.0, y: 13.0 });
        h.frame();
        assert!(on.get());
        assert_eq!(
            h.pixel(10, 13),
            Some([surface.r, surface.g, surface.b, 255])
        );
        thumbs.push(h.pixel(26, 13));
        h.assert_matches_full_repaint();
        let geometry = h.layout_dump();
        h.app().set_system_accent(None);
        assert!(!h.frame().layout_ran);
        h.app().add_stylesheet(Stylesheet::parse(
            "app.css",
            "switch-thumb { background: #ff00ff; }",
        ));
        h.frame();
        assert_eq!(h.pixel(26, 13), Some([255, 0, 255, 255]));
        assert_eq!(h.layout_dump(), geometry);
        h.assert_matches_full_repaint();
    }
    assert_eq!(thumbs, [Some([0, 0, 0, 255]), Some([255; 4])]);
}

#[test]
fn sliders_share_track_and_thumb_names_but_keep_their_own_states() {
    let disabled = RwSignal::new(true);
    let bound = disabled.clone();
    let mut single = scene(move || {
        let state = bound.clone();
        slider(RwSignal::new(0.5), 0.0..=1.0, 0.1)
            .width(px(204.0))
            .disabled(move || state.get())
    });
    single.background("slider", 7, 5);
    single.background("slider slider-track", 150, 10);
    single.background("slider-track slider-fill", 50, 10);
    single.background("slider:disabled slider-thumb", 102, 10);
    disabled.set(false);
    single.window.frame();
    assert!(!single.marked(102, 10));
    let mut range = scene(|| {
        column().width(px(204.0)).child(range_slider(
            RwSignal::new(0.25),
            RwSignal::new(0.75),
            0.0..=1.0,
        ))
    });
    range.background("range-slider", 7, 5);
    range.background("range-slider slider-track", 32, 10);
    range.background("range-slider slider-track slider-fill", 102, 10);
    range.background("range-slider slider-thumb.low", 56, 10);
    assert!(!range.marked(148, 10));
    range.background("range-slider slider-thumb.high", 148, 10);
    assert!(!range.marked(56, 10));
}

#[test]
fn numbers_expose_the_editor_and_each_stepper() {
    let mut number = scene(|| {
        column()
            .width(px(164.0))
            .child(number_field("Width", RwSignal::new(12.0), 0.0..=20.0, 1.0))
    });
    number.background("number-field", 73, 3);
    number.background("number-editor", 4, 12);
    number.background("number-field text-input", 48, 12);
    number.background("number-divider", 145, 12);
    number.background("number-steppers", 148, 12);
    number.background("number-stepper.up", 148, 5);
    number.background("number-stepper.down", 148, 21);
    number.ink("number-stepper mark", [150, 3, 161, 12]);
}

#[test]
fn progress_and_spinner_paint_with_the_app_color() {
    scene(|| progress(Some(0.5)).width(px(100.0))).ink("progress", [4, 0, 48, 4]);
    scene(|| progress(None).width(px(100.0))).ink("progress.indeterminate", [0, 0, 25, 4]);
    scene(spinner).ink("spinner", [0, 0, 20, 20]);
}

fn check_root_ink<E: IntoElement>(name: &str, token: ColorToken, build: impl FnOnce() -> E) {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(120.0, 24.0, 1.0, build);
    window.app().set_reduced_motion(true);
    let check = |window: &mut Harness, ink: [u8; 4]| {
        window.frame();
        window.assert_matches_full_repaint();
        assert!(
            (0..24).any(|y| (0..120).any(|x| window.pixel(x, y) == Some(ink))),
            "expected {name} at the root to paint with {ink:?}"
        );
    };
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        window.app().set_color_scheme(Some(scheme));
        let ink = theme.color(token);
        check(&mut window, [ink.r, ink.g, ink.b, ink.a]);
    }
    window.app().add_stylesheet(Stylesheet::parse(
        "tokens.css",
        &format!(":root {{ --{}: #123456; --text: #112233; }}", token.0),
    ));
    check(&mut window, [0x12, 0x34, 0x56, 255]);
    window.app().set_desktop_stylesheets(vec![Stylesheet::parse(
        "desktop.css",
        &format!("{name} {{ color: #007733; }}"),
    )]);
    check(&mut window, [0, 0x77, 0x33, 255]);
    window.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        &format!("{name} {{ color: #ff00ff; }}"),
    ));
    check(&mut window, [255, 0, 255, 255]);
}

#[test]
fn root_progress_uses_the_accent_until_overridden() {
    check_root_ink("progress", ColorToken::ACCENT, || progress(0.5));
    check_root_ink("progress", ColorToken::ACCENT, || progress(None));
}

#[test]
fn root_spinner_uses_the_accent_until_overridden() {
    check_root_ink("spinner", ColorToken::ACCENT, spinner);
}

#[test]
fn root_hyperlink_uses_the_link_ink_until_overridden() {
    check_root_ink("hyperlink", ColorToken::LINK, || hyperlink("Help", || {}));
}

#[test]
fn dropdown_rows_and_the_popup_take_app_rules() {
    let mut picker = scene(|| dropdown(|| vec!["One".into(), "Two".into()], RwSignal::new(0)));
    picker.background("dropdown", 60, 12);
    picker.ink("dropdown label", [8, 4, 50, 24]);
    picker.ink("dropdown mark", [96, 6, 110, 24]);
    picker.window.press_key(Key::Tab);
    picker.window.frame();
    picker.window.press_key(Key::Enter);
    picker.window.frame();
    picker.window.press_key(Key::ArrowDown);
    picker.window.frame();
    picker.background("dropdown:expanded", 61, 13);
    picker.background("listbox", 4, 49);
    picker.background("listbox option:selected", 90, 44);
}

#[test]
fn collapsible_parts_include_the_label_supplied_by_the_caller() {
    let mut fold = scene(|| collapsible(RwSignal::new(true), label("Header"), || label("Body")));
    fold.background("collapsible", 50, 31);
    fold.background("collapsible-header:expanded", 18, 11);
    fold.ink("collapsible-header disclosure", [2, 2, 16, 21]);
    fold.ink("collapsible-header label", [19, 1, 74, 21]);
    fold.ink("collapsible-content", [0, 23, 40, 44]);
}

#[test]
fn a_modal_keeps_the_backdrop_and_dialog_distinct() {
    let mut dialog = scene(|| {
        modal(RwSignal::new(true), || {
            panel().width(px(120.0)).height(px(60.0))
        })
    });
    dialog.background("backdrop", 20, 30);
    dialog.background("dialog", 157, 92);
}

#[test]
fn dialog_ink_keeps_the_progress_fill_distinct_from_its_track() {
    let mut bar = scene(|| modal(RwSignal::new(true), || progress(0.5).width(px(100.0))));
    bar.apply("backdrop { color: #172839; --accent: #ff00ff; }".into());
    assert!(bar.marked(135, 100));
    assert!(!bar.marked(185, 100));
}

#[test]
fn dialog_ink_keeps_the_spinner_arc_in_the_accent_color() {
    let mut arc = scene(|| modal(RwSignal::new(true), spinner));
    arc.apply("backdrop { color: #172839; --accent: #ff00ff; }".into());
    assert!((90..110).any(|y| (150..170).any(|x| arc.marked(x, y))));
    assert!(!arc.marked(160, 100));
}

#[test]
fn dialog_ink_keeps_the_link_color_for_a_hyperlink() {
    let mut link = scene(|| modal(RwSignal::new(true), || hyperlink("Help", || {})));
    link.apply("backdrop { color: #172839; --link: #ff00ff; }".into());
    assert!((92..108).any(|y| (145..175).any(|x| link.marked(x, y))));
    assert!(!link.marked(130, 100));
}

#[test]
fn dialog_ink_inherits_from_the_backdrop_for_a_plain_label() {
    scene(|| modal(RwSignal::new(true), || label("Help"))).ink("backdrop", [145, 92, 175, 108]);
}

#[test]
fn the_menu_bar_and_popup_expose_their_parts() {
    scene(|| menu("Edit", Vec::new)).background("menu-title", 4, 12);
    let mut bar = scene(|| {
        menu_bar().menu("Edit", || {
            vec![
                menu_item("Cut", || {}).shortcut("Ctrl+X"),
                menu_separator(),
                menu_check_item("Wrap", RwSignal::new(true)),
                submenu("More", || vec![menu_item("Paste", || {})]),
            ]
        })
    });
    bar.background("menu-bar", 1, 15);
    bar.background("menu-title", 8, 13);
    bar.ink("menu-title label", [8, 3, 42, 28]);
    bar.window.click(Point { x: 12.0, y: 12.0 });
    bar.window.move_to(Point { x: 300.0, y: 180.0 });
    bar.window.frame();
    bar.background("menu-title:expanded", 8, 13);
    bar.background("menu", 4, 58);
    bar.background("menu-item", 82, 87);
    bar.ink("menu-item:checked mark", [10, 77, 28, 97]);
    bar.ink("menu-item label", [32, 39, 80, 64]);
    bar.ink("menu-shortcut", [90, 36, 153, 60]);
    bar.apply("menu-check-space { height: 10px; background: #ff00ff; }".into());
    assert!(bar.marked(17, 49));
    bar.ink("menu-arrow", [140, 103, 160, 126]);
    bar.background("menu-separator", 80, 67);
}

#[test]
fn tabs_expose_the_list_selection_label_and_visible_panel() {
    let mut group = scene(|| {
        column().width(px(200.0)).height(px(100.0)).child(
            tabs(RwSignal::new(0))
                .tab("One", || label("First"))
                .tab("Two", || label("Second")),
        )
    });
    group.background("tabs", 150, 42);
    group.background("tab-list", 132, 20);
    group.background("tab:selected", 8, 18);
    assert!(!group.marked(60, 18));
    group.ink("tab:selected label", [9, 4, 45, 26]);
    group.background("tab-panel", 125, 43);
}

#[test]
fn toast_rules_reach_the_host_error_card_message_and_action() {
    let toasts = Toasts::new();
    let host = toasts.clone();
    let mut alerts = scene(move || toast_host(&host));
    toasts.show_toast(
        Toast::new("Problem")
            .kind(ToastKind::Error)
            .action("Undo", || {}),
    );
    alerts.window.settle();
    alerts.ink("toast-host", [149, 144, 220, 166]);
    alerts.background("toast.error", 159, 137);
    alerts.ink("toast.error label", [149, 144, 220, 166]);
    alerts.background("toast button", 230, 150);
    let notices = Toasts::new();
    let host = notices.clone();
    let mut plain = scene(move || toast_host(&host));
    notices.show_toast(
        Toast::new("Notice")
            .kind(ToastKind::Info)
            .action("Undo", || {}),
    );
    plain.window.settle();
    plain.background("toast", 159, 137);
    plain.apply("toast.error { background: #ff00ff; }".into());
    assert!(!plain.marked(159, 137));
}

/// Text that wraps in the narrow window, which leaves room beside its lines.
const LONG: &str = "Keep the older one and ask again a little later";

/// Presses near the start of the control, which opens what it has.
fn press(window: &mut Harness) {
    window.click(Point { x: 20.0, y: 12.0 });
}

/// Presses there with the second button.
fn press_second(window: &mut Harness) {
    let at = Point { x: 20.0, y: 12.0 };
    window.event(InputEvent::pointer_down(at, PointerButton::Secondary));
    window.event(InputEvent::pointer_up(at, PointerButton::Secondary));
}

/// A control, and what shows all of it.
type Control = (&'static str, fn(&mut Harness), fn() -> AnyElement);

/// Where the first glyph of each run stands when the page around `control` has
/// this alignment.
fn text_places((_, open, build): Control, align: TextAlign) -> Vec<f32> {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(130.0, 400.0, 1.0, move || {
        panel().column().text_align(align).child(build())
    });
    window.app().set_reduced_motion(true);
    window.settle();
    open(&mut window);
    window.settle();
    let list = &window.app().frame().list;
    list.items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) => {
                run.glyphs.first().map(|glyph| origin.x + glyph.x)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn controls_keep_their_text_at_the_start_in_a_centered_page() {
    let controls: [Control; 15] = [
        ("button", |_| {}, || button(LONG).into_any()),
        (
            "checkbox",
            |_| {},
            || checkbox(LONG, RwSignal::new(true)).into_any(),
        ),
        (
            "switch",
            |_| {},
            || switch(LONG, RwSignal::new(true)).into_any(),
        ),
        (
            "radio",
            |_| {},
            || radio_group(RwSignal::new(1)).option(1, LONG).into_any(),
        ),
        (
            "tab",
            |_| {},
            || tabs(RwSignal::new(0)).tab(LONG, panel).into_any(),
        ),
        (
            "toast",
            |_| {},
            || {
                let toasts = Toasts::new();
                toasts.show(format!("{LONG} and {LONG}"));
                toast_host(&toasts).into_any()
            },
        ),
        (
            "collapsible",
            |_| {},
            || collapsible(RwSignal::new(false), label(LONG).shrink(1.0), panel).into_any(),
        ),
        ("dropdown", press, || {
            let choices = || vec![String::from("Red"), String::from("A much longer one")];
            dropdown(choices, RwSignal::new(0)).into_any()
        }),
        ("menu", press, || {
            menu("Edit", || vec![menu_item("Cut", || {}).shortcut("Ctrl+X")]).into_any()
        }),
        (
            "menu bar",
            |_| {},
            || menu_bar().menu(LONG, Vec::new).into_any(),
        ),
        ("context menu", press_second, || {
            let items = || vec![menu_item("Cut", || {}).shortcut("Ctrl+X")];
            let page = panel().width(px(90.0)).height(px(30.0));
            page.context_menu(items).into_any()
        }),
        (
            "table",
            |_| {},
            || {
                let columns = [Column::new("Name", 120.0, 40.0, Align::Start, false)];
                table(columns, || Rc::from([1]), |row| *row, |_, _| label(LONG))
                    .height(px(200.0))
                    .into_any()
            },
        ),
        (
            "tree",
            |_| {},
            || {
                let none = |_: &i32| Rc::from([]);
                tree_view(|| Rc::from([1]), none, |row| *row, 60.0, |_, _| label(LONG))
                    .height(px(200.0))
                    .into_any()
            },
        ),
        (
            "field",
            |_| {},
            || {
                field(LONG, text_input(RwSignal::new(String::new())))
                    .hint("Short")
                    .into_any()
            },
        ),
        (
            "title bar",
            |_| {},
            || title_area().child(label("Notes")).into_any(),
        ),
    ];
    for control in controls {
        let places = text_places(control, TextAlign::Start);
        assert!(!places.is_empty(), "{} shows text", control.0);
        for align in [TextAlign::Center, TextAlign::End] {
            assert_eq!(text_places(control, align), places, "{}", control.0);
        }
    }
}

#[test]
fn what_a_container_shows_follows_the_page_around_it() {
    let containers: [Control; 3] = [
        (
            "tab panel",
            |_| {},
            || {
                tabs(RwSignal::new(0))
                    .tab("One", || label("Two"))
                    .into_any()
            },
        ),
        (
            "collapsible",
            |_| {},
            || collapsible(RwSignal::new(true), panel(), || label("Two")).into_any(),
        ),
        ("scroll view", |_| {}, || scroll(label("Two")).into_any()),
    ];
    for container in containers {
        let places = |align| text_places(container, align).last().copied();
        assert!(
            places(TextAlign::Center) > places(TextAlign::Start),
            "{}",
            container.0
        );
    }
}
