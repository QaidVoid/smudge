//! The devtools panel, driven through the headless harness.

use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Checked, Role};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_devtools::Tools;
use smudge_test::Harness;
use smudge_text::TextSystem;

/// A harness that shows the overlay in a window of 800 by 600.
fn overlay() -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(800.0, 600.0, 1.0, || {
        smudge_devtools::overlay(&smudge_devtools::Tools::new(), || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    harness
}

/// The rectangle of the panel, the root's last child, after the tab order
/// numbers.
fn panel_rect(harness: &mut Harness) -> Rect {
    let mut found = None;
    harness.app().visit_nodes(|depth, _, rect| {
        if depth == 1 {
            found = Some(rect);
        }
    });
    found.expect("the root holds the panel")
}

#[test]
fn a_drag_on_the_title_bar_moves_the_panel_with_the_pointer() {
    let mut harness = overlay();
    let before = panel_rect(&mut harness);
    let grab = Point {
        x: before.x0 + 20.0,
        y: before.y0 + 10.0,
    };
    harness.button_down(grab);
    harness.move_to(Point {
        x: grab.x + 100.0,
        y: grab.y + 60.0,
    });
    harness.move_to(Point {
        x: grab.x + 200.0,
        y: grab.y + 120.0,
    });
    harness.button_up(Point {
        x: grab.x + 200.0,
        y: grab.y + 120.0,
    });
    harness.frame();
    let after = panel_rect(&mut harness);
    assert_eq!(
        (after.x0 - before.x0, after.y0 - before.y0),
        (200.0, 120.0),
        "the point grabbed stays under the pointer"
    );
}

#[test]
fn the_button_collapses_the_panel_to_its_title_bar_and_opens_it_again() {
    let mut harness = overlay();
    let open = panel_rect(&mut harness);
    let button = Point {
        x: open.x1 - 20.0,
        y: open.y0 + 14.0,
    };
    harness.click(button);
    harness.frame();
    let collapsed = panel_rect(&mut harness);
    assert!(
        collapsed.height() < open.height() - 100.0,
        "the body is gone: {collapsed:?} from {open:?}"
    );
    harness.click(button);
    harness.frame();
    assert_eq!(panel_rect(&mut harness), open);
}

#[test]
fn a_drag_past_the_top_or_left_leaves_the_title_bar_in_reach() {
    let mut harness = overlay();
    let before = panel_rect(&mut harness);
    let grab = Point {
        x: before.x0 + 20.0,
        y: before.y0 + 10.0,
    };
    harness.button_down(grab);
    harness.move_to(Point {
        x: -600.0,
        y: -300.0,
    });
    harness.button_up(Point {
        x: -600.0,
        y: -300.0,
    });
    harness.frame();
    let pinned = panel_rect(&mut harness);
    assert_eq!(
        (pinned.x0, pinned.y0),
        (0.0, 0.0),
        "the panel stops at the window's corner"
    );

    let middle = Point { x: 20.0, y: 20.0 };
    harness.button_down(middle);
    harness.move_to(Point { x: 120.0, y: 70.0 });
    harness.button_up(Point { x: 120.0, y: 70.0 });
    harness.frame();
    let moved = panel_rect(&mut harness);
    assert_eq!(
        (moved.x0, moved.y0),
        (100.0, 50.0),
        "the middle of the title bar grabs the panel again"
    );
}

#[test]
fn the_panel_stays_inside_the_window_past_its_right_and_bottom_edges() {
    TextSystem::bundled_only().install();
    let viewport = RwSignal::new(Size {
        width: 800.0,
        height: 600.0,
    });
    let read = viewport.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        let read = read.clone();
        smudge_devtools::overlay(&smudge_devtools::Tools::new(), move || read.get())
    });
    harness.frame();
    let before = panel_rect(&mut harness);
    let grab = Point {
        x: before.x0 + 20.0,
        y: before.y0 + 10.0,
    };
    harness.button_down(grab);
    harness.move_to(Point {
        x: 2000.0,
        y: 2000.0,
    });
    harness.button_up(Point {
        x: 2000.0,
        y: 2000.0,
    });
    harness.frame();
    let pinned = panel_rect(&mut harness);
    assert!(pinned.x1 <= 800.0, "the right edge stays in: {pinned:?}");
    assert!(
        pinned.y0 <= 600.0 - 32.0,
        "the title bar stays above the bottom: {pinned:?}"
    );

    viewport.set(Size {
        width: 500.0,
        height: 300.0,
    });
    harness.frame();
    let shrunk = panel_rect(&mut harness);
    assert!(
        shrunk.x1 <= 500.0,
        "a smaller window pulls the panel in: {shrunk:?}"
    );
    assert!(shrunk.y0 <= 300.0 - 32.0);
}

#[test]
fn hovering_a_bar_describes_its_frame() {
    TextSystem::bundled_only().install();
    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    for painted in [3, 7] {
        tools.record(smudge_devtools::FrameRecord {
            layout: std::time::Duration::from_millis(4),
            presented: true,
            nodes_painted: painted,
            ..smudge_devtools::FrameRecord::default()
        });
    }
    harness.frame();
    let mut timeline = None;
    harness.app().visit_nodes(|_, type_name, rect| {
        if type_name.ends_with("TimelineView") {
            timeline = Some(rect);
        }
    });
    let timeline = timeline.expect("the panel shows the timeline");
    harness.move_to(Point {
        x: timeline.x1 - 0.5,
        y: timeline.y0 + 20.0,
    });
    harness.frame();
    let described = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .any(|text| text.starts_with("7 nodes painted"));
    assert!(described, "the newest frame is described");

    tools.record(smudge_devtools::FrameRecord {
        presented: true,
        nodes_painted: 11,
        ..smudge_devtools::FrameRecord::default()
    });
    harness.frame();
    let followed = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .any(|text| text.starts_with("11 nodes painted"));
    assert!(followed, "a new frame under the still pointer is described");
}

/// The center of the text node that reads `text`.
fn text_at(harness: &mut Harness, text: &str) -> Option<Point> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(text))
        .map(|node| Point {
            x: (node.bounds.x0 + node.bounds.x1) / 2.0,
            y: (node.bounds.y0 + node.bounds.y1) / 2.0,
        })
}

/// Whether the switch named `name` reads as on.
fn switch_on(harness: &mut Harness, name: &str) -> bool {
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Switch && node.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the panel shows the {name} switch"));
    node.checked == Some(Checked::True)
}

/// Presses the overlay's text that reads `text`.
fn press(harness: &mut Harness, text: &str) {
    let at = text_at(harness, text).unwrap_or_else(|| panic!("the panel shows {text:?}"));
    harness.click(at);
    harness.frame();
}

#[test]
fn the_panels_switches_turn_on_and_off_and_say_so() {
    TextSystem::bundled_only().install();
    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    press(&mut harness, "Overlays");
    for name in ["Damage tint", "Paint flashing", "Layout bounds"] {
        assert!(!switch_on(&mut harness, name), "{name} starts off");
        press(&mut harness, name);
        assert!(switch_on(&mut harness, name), "{name} reads as on");
    }
    press(&mut harness, "Full repaint");
    assert!(switch_on(&mut harness, "Full repaint"));
    let switches = tools.switches();
    assert!(
        switches.damage_tint
            && switches.paint_flashing
            && switches.layout_bounds
            && switches.full_repaint
    );

    press(&mut harness, "Damage tint");
    assert!(!tools.switches().damage_tint);
    assert!(!switch_on(&mut harness, "Damage tint"));
}

#[test]
fn the_live_tab_shows_a_build_failure_and_a_patch_outcome() {
    TextSystem::bundled_only().install();
    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    press(&mut harness, "Live");
    tools.record_hot(smudge_devtools::HotEvent::Building);
    tools.record_hot(smudge_devtools::HotEvent::BuildFailed(String::from(
        "error[E0308]: mismatched types",
    )));
    tools.record_hot(smudge_devtools::HotEvent::Building);
    tools.record_hot(smudge_devtools::HotEvent::Applied {
        took: std::time::Duration::from_millis(12),
        remounted: Some(smudge_core::app::Remounted::default()),
    });
    harness.frame();
    let texts: Vec<String> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .collect();
    let at = |text: &str| texts.iter().position(|shown| shown == text);
    let applied = at("Patch applied in 12.0 ms").expect("the patch shows");
    let failed = at("Build failed").expect("the failure shows");
    assert!(applied < failed, "the newest step comes first: {texts:?}");
    assert!(
        at("error[E0308]: mismatched types").is_some(),
        "the compiler's message shows: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.starts_with("Remounted, focus not restored")),
        "{texts:?}"
    );
    assert!(
        at("Building a patch").is_none(),
        "a finished build shows how it ended: {texts:?}"
    );
}

#[test]
fn a_watched_stylesheet_applies_edits_and_shows_diagnostics() {
    use smudge_core::geometry::Color;
    use smudge_core::theme::ColorToken;

    TextSystem::bundled_only().install();
    let dir = std::env::temp_dir().join(format!("smudge-theme-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the directory is made");
    let path = dir.join("theme.css");
    std::fs::write(&path, ":root { --accent: #e07a3a; bogus: 2px; }")
        .expect("the stylesheet fixture is written");

    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let sheet = RwSignal::new(Stylesheet::new());
    let watching = path.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.app().configure(move |app| {
        let bound = sheet.clone();
        app.bind_stylesheet(move || bound.get());
        smudge_devtools::watch_stylesheet(watching, sheet).detach();
    });
    harness.frame();
    press(&mut harness, "Live");
    harness.advance(std::time::Duration::from_millis(300));
    harness.frame();
    assert_eq!(
        harness.app().root_theme().color(ColorToken::ACCENT),
        Color::rgb(0xe0, 0x7a, 0x3a)
    );
    let reported = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .any(|text| text.contains("unknown property 'bogus'"));
    assert!(reported, "the invalid declaration shows in the panel");

    std::fs::write(&path, ":root { --accent: #1234de; }")
        .expect("the stylesheet fixture is written");
    harness.advance(std::time::Duration::from_millis(300));
    harness.frame();
    assert_eq!(
        harness.app().root_theme().color(ColorToken::ACCENT),
        Color::rgb(0x12, 0x34, 0xde)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn live_follows_the_newest_running_stylesheet_watch() {
    use smudge_core::reactive::Owner;
    use smudge_core::timer::TimerHandle;
    use std::path::Path;

    const IDLE: &str = "Call smudge::devtools::watch_stylesheet";

    fn watch(harness: &mut Harness, path: &Path, sheet: &RwSignal<Stylesheet>) -> TimerHandle {
        let mut handle = None;
        harness.app().configure(|_| {
            handle = Some(smudge_devtools::watch_stylesheet(path, sheet.clone()));
        });
        handle.expect("the app starts the watch")
    }

    /// Draws a frame and checks that the panel shows only the `shown` texts.
    fn check(harness: &mut Harness, shown: &[&str]) {
        harness.frame();
        let values: Vec<_> = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .filter_map(|node| node.value)
            .collect();
        for text in [
            IDLE,
            "first.css",
            "second.css",
            "first-a",
            "first-longer",
            "second-a",
        ] {
            assert_eq!(
                values.iter().any(|value| value.contains(text)),
                shown.contains(&text),
                "{text}: {values:?}"
            );
        }
    }

    TextSystem::bundled_only().install();
    let dir = std::env::temp_dir().join(format!("smudge-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the directory is made");
    let (first, second) = (dir.join("first.css"), dir.join("second.css"));
    std::fs::write(&first, ":root { first-a: 1px; }").expect("the fixture is written");
    std::fs::write(&second, ":root { second-a: 1px; }").expect("the fixture is written");
    let sheets = [(); 2].map(|()| RwSignal::new(Stylesheet::new()));
    let poll = std::time::Duration::from_millis(300);

    let tools = smudge_devtools::Tools::new();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&tools, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    drop(watch(&mut harness, &first, &sheets[0]));
    press(&mut harness, "Live");
    check(&mut harness, &[IDLE]);

    let older = watch(&mut harness, &first, &sheets[0]);
    check(&mut harness, &["first.css"]);
    harness.advance(poll);
    check(&mut harness, &["first.css", "first-a"]);
    let newer = watch(&mut harness, &second, &sheets[1]);
    check(&mut harness, &["second.css"]);
    harness.advance(poll);
    check(&mut harness, &["second.css", "second-a"]);
    std::fs::write(&first, ":root { first-longer: 1px; }").expect("the fixture is written");
    harness.advance(poll);
    check(&mut harness, &["second.css", "second-a"]);

    drop(newer);
    check(&mut harness, &["first.css", "first-longer"]);
    std::fs::write(&second, ":root { --accent: red; }").expect("the fixture is written");
    harness.advance(poll);
    check(&mut harness, &["first.css", "first-longer"]);
    assert_eq!(sheets[1].with(|sheet| sheet.diagnostics().len()), 1);

    let newest = watch(&mut harness, &second, &sheets[1]);
    harness.advance(poll);
    check(&mut harness, &["second.css"]);
    drop(older);
    check(&mut harness, &["second.css"]);
    drop(newest);
    check(&mut harness, &[IDLE]);

    for detached in [false, true] {
        let mut owner = None;
        harness.app().configure(|_| owner = Some(Owner::new()));
        let owner = owner.expect("the app creates the owner");
        let handle = owner.with(|| smudge_devtools::watch_stylesheet(&first, sheets[0].clone()));
        let held = if detached {
            handle.detach();
            None
        } else {
            Some(handle)
        };
        harness.advance(poll);
        check(&mut harness, &["first.css", "first-longer"]);
        owner.cleanup();
        check(&mut harness, &[IDLE]);
        assert_eq!(harness.app().next_deadline(), None);
        drop(held);
    }
    std::fs::remove_dir_all(&dir).expect("the fixtures are removed");
}

#[test]
fn a_panel_in_its_own_app_follows_the_app_it_inspects() {
    fn shows(harness: &mut Harness, text: &str) -> bool {
        harness.frame();
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .filter_map(|node| node.value)
            .any(|value| value.contains(text))
    }

    TextSystem::bundled_only().install();
    let dir = std::env::temp_dir().join(format!("smudge-host-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the directory is made");
    let path = dir.join("host.css");
    std::fs::write(&path, ":root { bogus: 1px; }").expect("the fixture is written");
    let mut panels = overlay();
    let mut inspected = Harness::new(100.0, 100.0, 1.0, panel);
    inspected.app().set_frame_inspector(panels.app());
    let mut handle = None;
    inspected.app().configure(|_| {
        let sheet = RwSignal::new(Stylesheet::new());
        handle = Some(smudge_devtools::watch_stylesheet(&path, sheet));
    });
    press(&mut panels, "Live");
    assert!(shows(&mut panels, "host.css"));
    inspected.advance(std::time::Duration::from_millis(300));
    assert!(shows(&mut panels, "'bogus'"));

    drop(inspected);
    assert!(!shows(&mut panels, "host.css"));
    assert!(!shows(&mut panels, "'bogus'"));
    drop(handle);
    std::fs::remove_dir_all(&dir).expect("the fixture is removed");
}

/// Returns the projected node that holds the focus, if any.
fn focused(harness: &mut Harness) -> Option<smudge_core::semantics::SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.focused)
}

#[test]
fn the_keyboard_reaches_the_tabs_and_the_switches() {
    TextSystem::bundled_only().install();
    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();

    harness.press_key(smudge_core::input::Key::Tab);
    harness.press_key(smudge_core::input::Key::Tab);
    let tab = focused(&mut harness).expect("Tab reaches the tab bar");
    assert_eq!(
        (tab.role, tab.label.as_deref(), tab.selected),
        (Role::Tab, Some("Frames"), Some(true)),
        "at the shown tab"
    );
    harness.press_key(smudge_core::input::Key::ArrowRight);
    harness.press_key(smudge_core::input::Key::Enter);
    harness.frame();
    assert_eq!(
        focused(&mut harness).and_then(|node| node.label).as_deref(),
        Some("Overlays")
    );

    let switch = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Switch && node.label.as_deref() == Some("Damage tint"))
        .expect("Enter showed the overlays tab");
    assert!(switch.description.is_some(), "a switch says what it does");
    assert!(harness.app().request_focus(switch.id));
    harness.press_key(smudge_core::input::Key::Space);
    harness.frame();
    assert!(tools.switches().damage_tint, "Space turns a switch on");
}

#[test]
fn a_collapsed_panel_asks_the_window_for_no_tab_data() {
    TextSystem::bundled_only().install();
    let tools = smudge_devtools::Tools::new();
    let shown = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    harness.frame();
    press(&mut harness, "Inspector");
    assert!(tools.is_inspecting());

    press(&mut harness, "Hide");
    assert!(!tools.is_inspecting(), "nothing shows the tree");
    press(&mut harness, "Show");
    assert!(tools.is_inspecting());
}

#[test]
fn a_narrow_window_holds_the_whole_panel() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(320.0, 360.0, 1.0, || {
        smudge_devtools::overlay(&smudge_devtools::Tools::new(), || Size {
            width: 320.0,
            height: 360.0,
        })
    });
    harness.frame();
    let panel = panel_rect(&mut harness);
    assert!(
        panel.x0 >= 0.0 && panel.x1 <= 320.0,
        "the panel fits the window: {panel:?}"
    );
}

#[test]
fn the_inspector_lists_fonts_and_updates_after_a_registration() {
    let mut harness = overlay();
    press(&mut harness, "Inspector");

    let shown = |harness: &mut Harness, name: &str| {
        harness.app().semantics_nodes().into_iter().any(|node| {
            node.value
                .is_some_and(|text| text.lines().any(|line| line == name))
        })
    };
    assert!(
        shown(&mut harness, "Noto Sans"),
        "shows a bundled family without a selected node"
    );
    let registered = TextSystem::with(|system| {
        system
            .register_font(include_bytes!(
                "../../smudge-text/tests/assets/SmudgeWordsOnly.ttf"
            ))
            .expect("the fixture font registers")
    });
    assert_eq!(registered.len(), 1);
    harness.frame();
    assert!(
        shown(&mut harness, &registered[0]),
        "shows a family registered while the inspector is open"
    );
    TextSystem::bundled_only().install();
    harness.frame();
    assert!(
        shown(&mut harness, "Noto Sans"),
        "keeps bundled fonts in a replacement"
    );
    assert!(
        !shown(&mut harness, &registered[0]),
        "no longer shows fonts from the replaced system"
    );
}

fn inspector() -> (Tools, Harness) {
    TextSystem::bundled_only().install();
    let tools = Tools::new();
    let shown = tools.clone();
    let mut inspector = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    inspector.frame();
    press(&mut inspector, "Inspector");
    (tools, inspector)
}

fn shown(inspector: &mut Harness) -> String {
    inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_inspector_explains_the_cascade_and_inherited_values_of_the_selected_row() {
    use smudge_core::style::px;

    let (tools, mut inspector) = inspector();
    let mut app = Harness::new(120.0, 120.0, 1.0, || {
        panel().child(
            panel()
                .style_name("tile")
                .style_slot("card")
                .class("chosen")
                .default_stylesheet(Stylesheet::parse(
                    "library.css",
                    "tile { font-size: 12px; padding: 4px 8px; }",
                ))
                .width(px(80.0))
                .height(px(80.0))
                .font_size(14.0),
        )
    });
    app.app().set_desktop_stylesheets(vec![Stylesheet::parse(
        "desktop.css",
        "card { font-size: 13px; font-size: 19px !important; }\n\
         tile:hover { font-size: 17px; }",
    )]);
    app.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root { --gap: 9px; color: #123456; font-family: serif; }\n  \
         tile.chosen { font-size: 16px; font-weight: 700; font-style: italic; \
         line-height: 1.5; padding-left: 5px; --local: 7px; font-size: 18px !important; }",
    ));
    app.frame();
    app.move_to(Point { x: 20.0, y: 20.0 });
    app.frame();
    let mut tree = Vec::new();
    app.app().visit_tree(|entry| tree.push(entry));
    let child = tree[1].id;
    tools.show_tree(tree);
    inspector.frame();
    inspector.settle();
    let row = inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::ListItem && node.label.as_deref() == Some("Row 2: Panel"))
        .expect("the child is in the numbered tree");
    assert!(inspector.app().request_focus(row.id));
    inspector.press_key(Key::Enter);
    assert_eq!(tools.selected(), Some(child));
    tools.show_details(app.app().node_details(child));
    inspector.frame();
    let text = shown(&mut inspector);
    assert!(text.contains("Styles\n"), "{text}");
    assert!(
        text.contains("Name: tile\nSlot: card\nClasses: .chosen"),
        "{text}"
    );
    let groups: Vec<_> = text.lines().filter(|line| line.contains(" / ")).collect();
    assert_eq!(
        groups,
        [
            "base / default",
            "base / desktop",
            "base / app",
            "base / inline",
            "hover / desktop",
            "base / app !important",
            "base / desktop !important",
        ],
        "{text}"
    );
    for expected in [
        "tile  library.css:1:1",
        "tile.chosen  app.css:2:3",
        "tile:hover  desktop.css:2:1",
        "font-size: 14px (overridden)",
        "font-size: 18px (overridden)",
        "padding: 4px 8px (partly overridden: padding-left)",
        "Computed text\ncolor: #123456\nfont-family: serif\nfont-size: 19px\nfont-weight: 700\nfont-style: italic\nline-height: 1.5\nletter-spacing: 0px\ntext-align: start",
        "--gap: 9px (row #1)",
        "--local: 7px (row #2)",
    ] {
        assert!(text.contains(expected), "missing {expected}: {text}");
    }
    assert!(
        text.lines().any(|line| line == "  font-size: 19px"),
        "{text}"
    );
    app.move_to(Point { x: 110.0, y: 110.0 });
    app.frame();
    tools.show_details(app.app().node_details(child));
    inspector.frame();
    assert!(!shown(&mut inspector).contains("hover / desktop"));
    inspector.assert_matches_full_repaint();
}

#[test]
fn desktop_files_and_diagnostics_follow_reloads_even_without_a_selection() {
    let (tools, mut inspector) = inspector();
    let mut app = Harness::new(90.0, 90.0, 1.0, panel);
    let long_name = format!("{}.css", "x".repeat(180));
    app.app().set_desktop_theme_files(
        vec!["desktop.css".into(), long_name.clone().into()],
        vec![Ok(Stylesheet::parse("desktop.css", "* { bogus: 2px; }"))],
    );
    app.frame();
    let status = app.app().desktop_theme_status();
    let diagnostic = status.diagnostics[0].to_string();
    tools.show_desktop_theme(status.clone());
    inspector.frame();
    inspector.settle();
    let expected = format!("desktop.css\n{long_name}\nDiagnostics\n{diagnostic}");
    let report = inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(&expected))
        .expect("the full status is readable before a pick");
    assert!(report.text_runs.len() > 4);
    assert!(
        report
            .text_runs
            .iter()
            .all(|run| run.bounds.width() <= report.bounds.width() + 1.0)
    );
    tools.show_desktop_theme(status);
    assert!(!inspector.woken(), "no redraw for identical status");
    app.app().set_desktop_stylesheets(Vec::new());
    app.frame();
    tools.show_desktop_theme(app.app().desktop_theme_status());
    inspector.frame();
    let text = shown(&mut inspector);
    assert!(text.contains("No desktop files loaded.\nNo diagnostics."));
    assert!(!text.contains("desktop.css") && !text.contains("bogus"));
    inspector.assert_matches_full_repaint();
}

#[test]
fn the_inspector_details_scroll_by_keyboard_only_while_focused() {
    let (tools, mut inspector) = inspector();
    let mut app = Harness::new(90.0, 90.0, 1.0, panel);
    app.frame();
    let root = app.app().node_at(Point { x: 1.0, y: 1.0 }).expect("root");
    tools.show_details(app.app().node_details(root));
    inspector.frame();
    inspector.settle();
    let scroll = inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.role == Role::ScrollView && node.label.as_deref() == Some("Inspector details")
        })
        .expect("the details pane is named");
    assert!(scroll.description.is_some());
    let position = |h: &mut Harness| text_at(h, "Styles").expect("the Styles section").y;
    let step = |h: &mut Harness, key| {
        h.press_key(key);
        h.frame();
        h.settle();
        position(h)
    };
    let top = position(&mut inspector);
    assert_eq!(step(&mut inspector, Key::End), top, "the tab holds focus");
    let copy = inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Button && node.label.as_deref() == Some("Copy as test"))
        .expect("the copy button");
    assert!(inspector.app().request_focus(copy.id));
    inspector.press_key(Key::Tab);
    inspector.frame();
    assert_eq!(focused(&mut inspector).map(|node| node.id), Some(scroll.id));
    inspector.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(step(&mut inspector, Key::ArrowUp), top);
    let line = step(&mut inspector, Key::ArrowDown);
    assert!(line < top);
    assert_eq!(step(&mut inspector, Key::ArrowUp), top);
    let page = step(&mut inspector, Key::PageDown);
    assert!(page < line && top - page <= scroll.bounds.height());
    assert_eq!(step(&mut inspector, Key::PageUp), top);
    let end = step(&mut inspector, Key::End);
    assert!(end < page);
    assert_eq!(step(&mut inspector, Key::PageDown), end);
    assert_eq!(step(&mut inspector, Key::Home), top);
    assert_eq!(step(&mut inspector, Key::Escape), top);
    inspector.press_key(Key::Tab);
    inspector.frame();
    assert_ne!(focused(&mut inspector).map(|node| node.id), Some(scroll.id));
    inspector.assert_matches_full_repaint();
}

#[test]
fn embedding_the_panel_in_an_app_applies_that_apps_sheets() {
    let mut harness = overlay();
    assert!(harness.ink_bounds().is_some());
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("app.css", "* { opacity: 0 !important; }"));
    harness.frame();
    assert!(harness.ink_bounds().is_none());
    harness.assert_matches_full_repaint();
}

#[test]
fn the_inspector_marks_long_reports_without_expanding_every_shared_selector() {
    let (tools, mut inspector) = inspector();
    let mut app = Harness::new(90.0, 90.0, 1.0, panel);
    app.app()
        .add_stylesheet(Stylesheet::parse("shared.css", "* { color: red; }"));
    app.frame();
    let root = app.app().node_at(Point { x: 1.0, y: 1.0 }).expect("root");
    let mut details = app.app().node_details(root).expect("the root is live");
    let mut rule = details
        .styles
        .rules
        .iter()
        .find(|rule| rule.origin == "app")
        .expect("the app rule matches")
        .clone();
    rule.selector = "é".repeat(1024).into();
    details.styles.rules = vec![rule; 40];
    tools.show_details(Some(details));
    inspector.frame();
    let report = inspector
        .app()
        .semantics_nodes()
        .into_iter()
        .filter_map(|node| node.value)
        .find(|text| text.starts_with("base / app\né"))
        .expect("a prefix is displayed");
    assert!(report.len() <= 64 * 1024);
    assert!(report.matches("shared.css:1:1").count() >= 2);
    assert!(report.ends_with("[Display limited to 64 KiB. 40 cascade steps in full report.]"));
}

#[test]
fn access_names_the_core_semantics_it_counts_and_opens_their_widgets() {
    use smudge_core::app::{App, AppConfig, RepaintMode};
    use smudge_text::{Span, SpanStyle, rich_text};
    use std::rc::Rc;

    let (tools, mut inspector) = inspector();
    let link = |text: &str| {
        Span::new(
            text,
            SpanStyle {
                link: Some(Rc::new(|| {})),
                ..SpanStyle::default()
            },
        )
    };
    let spans = Rc::from([
        link("Guide"),
        Span::new(" and ", SpanStyle::default()),
        link("reference"),
    ]);
    let mut app = App::new(
        AppConfig {
            viewport: Size {
                width: 400.0,
                height: 300.0,
            },
            scale: 1.0,
            clear_color: smudge_core::geometry::Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            panel().child(rich_text(spans)).child(
                panel()
                    .width(smudge_core::style::px(20.0))
                    .height(smudge_core::style::px(20.0))
                    .role(Role::Button)
                    .focusable()
                    .on_press(|| {}),
            )
        },
    );
    app.frame();
    let nodes = app.semantics_nodes();
    assert_eq!(nodes.len(), 2, "the paragraph and the button");
    let warnings = app.accessibility_warnings();
    assert_eq!(warnings.len(), 1);
    tools.show_access(&nodes, &warnings);
    press(&mut inspector, "Access");

    let text = shown(&mut inspector);
    assert!(
        text.lines().any(|line| line == "2 core widget nodes"),
        "{text}"
    );
    assert!(
        text.lines().any(|line| line == "Core widget semantics"),
        "{text}"
    );
    assert!(text.contains("one for each link in a text"), "{text}");
    let panel_nodes = inspector.app().semantics_nodes();
    let list = panel_nodes
        .iter()
        .find(|node| {
            node.role == Role::List && node.label.as_deref() == Some("Core widget semantics")
        })
        .expect("the list is named after what it holds");
    let rows = panel_nodes
        .iter()
        .filter(|node| node.role == Role::ListItem && node.parent == Some(list.id));
    assert_eq!(rows.count(), nodes.len(), "one row for each core node");

    press(&mut inspector, "= Guide and reference");
    assert!(tools.is_inspecting());
    assert_eq!(tools.selected(), Some(nodes[0].id));
    press(&mut inspector, "Access");
    press(&mut inspector, "Focusable without a name");
    assert!(tools.is_inspecting());
    assert_eq!(tools.selected(), Some(warnings[0].id));
}

#[test]
fn the_frame_breakdown_says_where_the_panels_own_drawing_counts() {
    use smudge_devtools::FrameRecord;
    use std::time::Duration;

    const GPU: &str = "On the GPU, Draw includes this panel.";
    const CPU: &str = "On the CPU, only the whole-frame copy it needs counts, under Present.";
    TextSystem::bundled_only().install();
    let tools = Tools::new();
    let shown_tools = tools.clone();
    let mut harness = Harness::new(800.0, 600.0, 1.0, move || {
        smudge_devtools::overlay(&shown_tools, || Size {
            width: 800.0,
            height: 600.0,
        })
    });
    let ms = Duration::from_millis;
    let cpu = FrameRecord {
        raster: ms(3),
        present: ms(2),
        presented: true,
        ..FrameRecord::default()
    };
    let gpu = FrameRecord {
        raster: ms(9),
        presented: true,
        ..FrameRecord::default()
    };
    let unpresented = FrameRecord {
        layout: ms(4),
        ..FrameRecord::default()
    };
    for record in [cpu, gpu, unpresented] {
        tools.record(record);
    }
    harness.frame();
    harness.frame();
    let text = shown(&mut harness);
    assert!(text.contains(GPU) && text.contains(CPU), "{text}");
    assert!(text.contains("0 of 2"), "an unpresented frame has no cost");
    assert!(text.contains("Average frame\n7.00 ms"), "{text}");

    let mut timeline = None;
    harness.app().visit_nodes(|_, type_name, rect| {
        if type_name.ends_with("TimelineView") {
            timeline = Some(rect);
        }
    });
    let timeline = timeline.expect("the panel shows the timeline");
    for (from_right, title, draw, present) in [
        (0.5, "presented nothing\n4.00 ms", "0.00", "0.00"),
        (1.8, "Hovered frame\n9.00 ms", "9.00", "0.00"),
        (3.0, "Hovered frame\n5.00 ms", "3.00", "2.00"),
    ] {
        harness.move_to(Point {
            x: timeline.x1 - from_right,
            y: timeline.y0 + 20.0,
        });
        harness.frame();
        let text = shown(&mut harness);
        assert!(text.contains(title), "{text}");
        assert!(text.contains(&format!("Draw\n{draw} ms")), "{text}");
        assert!(text.contains(&format!("Present\n{present} ms")), "{text}");
        assert!(text.contains(GPU) && text.contains(CPU), "{text}");
    }
}
