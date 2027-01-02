//! Working examples from the theming guide.

use smudge::core::input::{InputEvent, PointerButton};
use smudge::core::{AppConfig, RepaintMode};

fn config() -> AppConfig {
    AppConfig {
        viewport: smudge::prelude::Size { width: 120.0, height: 48.0 },
        scale: 1.0,
        clear_color: smudge::prelude::ColorToken::WINDOW.into(),
        repaint: RepaintMode::Damage,
    }
}

fn background(app: &smudge::core::App) -> smudge::prelude::Color {
    let mut root = None;
    app.visit_tree(|node| {
        if node.depth == 0 {
            root = Some(node.id);
        }
    });
    app.node_details(root.expect("the sample mounted its root"))
        .expect("the sample root remains mounted")
        .resolved
        .paint
        .background
        .expect("the sheet gives the root a background")
        .resolve(app.root_theme())
}

#[test]
fn the_inbox_reacts_to_its_unread_class() {
    use smudge::core::{App, stylesheet::Stylesheet};
    use smudge::prelude::*;

    fn inbox(unread: RwSignal<bool>) -> Element<Panel> {
        button("Inbox").class("inbox").class_if("unread", move || unread.get())
    }

    fn configure(app: &mut App) {
        let sheet = Stylesheet::parse(
            "mail.css",
            "button.inbox { background: var(--surface); }
             button.inbox.unread { background: #23558e; color: white; }
             button.inbox.unread:hover { background: #2a67ad; }
             button.inbox.unread:active { background: #173b66; }",
        );
        app.add_stylesheet(sheet);
    }

    TextSystem::bundled_only().install();
    let unread = RwSignal::new(false);
    let mut app = App::new(config(), || inbox(unread.clone()));
    configure(&mut app);
    app.frame();
    assert_eq!(background(&app), app.root_theme().color(ColorToken::SURFACE));
    let check_unread = |app: &App, fill| {
        assert_eq!(background(app), fill);
        let mut caption = None;
        app.visit_tree(|node| {
            let styles = app.node_details(node.id).expect("the node is mounted").styles;
            if styles.name == Some("label") && styles.classes.contains(&"caption") {
                caption = Some(styles.text.color);
            }
        });
        assert_eq!(caption, Some(Color::WHITE));
    };
    unread.set(true);
    app.frame();
    check_unread(&app, Color::rgb(35, 85, 142));

    let position = Point { x: 60.0, y: 24.0 };
    app.handle_event(InputEvent::pointer_moved(position));
    app.frame();
    check_unread(&app, Color::rgb(42, 103, 173));
    app.handle_event(InputEvent::pointer_down(position, PointerButton::Primary));
    app.frame();
    check_unread(&app, Color::rgb(23, 59, 102));
}

#[test]
fn the_badge_registers_a_default_that_the_app_can_override() {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    fn badge() -> Element<Panel> {
        thread_local! {
            static SHEET: Stylesheet = Stylesheet::parse_default(
                "mail/badge.css",
                "mail-badge { padding: 4px; background: #23558e; color: white; }
                 mail-badge label { font-weight: bold; }",
            );
        }
        panel()
            .style_name("mail-badge")
            .default_stylesheet(SHEET.with(Clone::clone))
            .child(label("New"))
    }

    TextSystem::bundled_only().install();
    let mut app = smudge::core::App::new(config(), badge);
    app.frame();
    assert_eq!(background(&app), Color::rgb(35, 85, 142));
    app.add_stylesheet(Stylesheet::parse("change.css", "mail-badge { background: red; }"));
    app.frame();
    assert_eq!(background(&app), Color::rgb(255, 0, 0));
}

#[test]
fn a_widget_of_the_app_follows_the_stroke_of_a_sheet() {
    use std::sync::Arc;
    use smudge::core::paint::PaintOp;
    use smudge::core::path::{Path, PathPaint, Stroke};
    use smudge::core::widget::{PaintCx, Widget};
    use smudge::prelude::*;

    struct Underscore;

    impl Widget for Underscore {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            let area = cx.content;
            let y = (area.y0 + area.y1) / 2.0;
            let line = Path::line(Point { x: area.x0, y }, Point { x: area.x1, y });
            let own = Stroke::new(1.0, cx.text().color);
            let stroke = cx.style.paint.styled_stroke(own);
            out.push(PaintOp::Path(Arc::new(PathPaint::stroked(line, stroke))));
        }
    }

    let underscore = Element::new(Underscore)
        .style_name("mail-underscore")
        .width(px(40.0))
        .height(px(8.0));

    let sheet = smudge::core::stylesheet::Stylesheet::parse(
        "lines.css",
        "mail-underscore { stroke-width: 3px; }",
    );
    let mut app = smudge::core::App::new(config(), || underscore);
    app.add_stylesheet(sheet);
    app.frame();
    let widths: Vec<f32> = app
        .display_list()
        .items()
        .iter()
        .filter_map(|item| match item {
            smudge::core::paint::DisplayItem::Op(PaintOp::Path(path)) => path.stroke.as_ref(),
            _ => None,
        })
        .map(|stroke| stroke.width)
        .collect();
    assert_eq!(widths, [3.0]);
}

/// Shows `view` in a window of 400 by 300 pixels with the rules of `css` and
/// returns the window after its first frame.
fn sized<E: smudge::prelude::IntoElement + 'static>(
    css: &str,
    view: impl Fn() -> E + 'static,
) -> smudge::core::App {
    let sheet = smudge::core::stylesheet::Stylesheet::parse("sizes.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut app = smudge::core::App::new(config(), view);
    app.set_viewport(smudge::prelude::Size::new(400.0, 300.0), 1.0);
    app.add_stylesheet(sheet);
    app.frame();
    app
}

#[test]
fn a_slider_takes_the_sizes_of_a_sheet() {
    use smudge::core::semantics::Role;
    use smudge::prelude::*;
    use smudge::widgets::range_slider;

    let app = sized(
        "slider, range-slider { height: 32px; }
        slider-track { height: 8px; border-radius: 4px; }
        slider-thumb { width: 24px; height: 24px; border-radius: 12px; }",
        || range_slider(RwSignal::new(0.0), RwSignal::new(1.0), 0.0..=1.0),
    );
    let thumbs: Vec<Size> = app
        .semantics_nodes()
        .iter()
        .filter(|node| node.role == Role::Slider)
        .map(|node| node.bounds.size())
        .collect();
    assert_eq!(thumbs, [Size::new(24.0, 24.0); 2]);
}

#[test]
fn a_split_divider_is_a_line_that_shows_up_under_the_pointer() {
    use smudge::core::input::InputEvent;
    use smudge::core::semantics::Role;
    use smudge::prelude::*;

    let mut app = sized(
        "split-divider { flex-basis: 1px; border-width: 0; }
        split-divider.hover { background: var(--accent); }",
        || split(Direction::Row, panel(), panel()),
    );
    let divider = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Splitter)
        .expect("the divider");
    assert_eq!(divider.bounds.width(), 1.0);
    let accent = app.root_theme().color(ColorToken::ACCENT);
    app.handle_event(InputEvent::pointer_moved(Point {
        x: divider.bounds.x0 - 2.0,
        y: 100.0,
    }));
    app.frame();
    let shown = app.node_details(divider.id).expect("the divider is mounted");
    let ink = shown.resolved.paint.background.expect("a color");
    assert_eq!(ink.resolve(app.root_theme()), accent);
}

#[test]
fn a_scrollbar_takes_its_width_and_its_shortest_thumb_from_a_sheet() {
    use smudge::prelude::*;

    let mut app = sized(
        ":root { --scrollbar-width: 14px; }
        scrollbar.vertical { padding: 0 3px; }
        scrollbar.vertical > scrollbar-thumb { min-height: 40px; }",
        || scroll(panel().height(px(30_000.0)).shrink(0.0)).height(px(300.0)),
    );
    app.frame();
    let mut thumb = None;
    app.visit_tree(|node| {
        let details = app.node_details(node.id).expect("the node is mounted");
        if details.styles.name == Some("scrollbar-thumb") && node.rect.height() > 0.0 {
            thumb = Some((node.rect.width(), node.rect.height()));
        }
    });
    assert_eq!(thumb, Some((8.0, 40.0)));
}

#[test]
fn a_table_draws_its_lines_below_a_higher_header() {
    use smudge::prelude::*;
    use std::rc::Rc;

    let mut app = sized(
        "table-header { height: 40px; border-bottom-width: 2px; }
        table-row { border-width: 0 0 1px; }
        table-header-cell, table-cell { border-width: 0 1px 0 0; }",
        || {
            let rows: Rc<[u32]> = Rc::from([1, 2, 3]);
            table(
                [Column::new("Lap", 120.0, 60.0, Align::Start, false)],
                move || Rc::clone(&rows),
                |row| *row,
                |row, _| label(row.to_string()),
            )
            .height(px(300.0))
        },
    );
    app.frame();
    let mut parts = Vec::new();
    app.visit_tree(|node| {
        let details = app.node_details(node.id).expect("the node is mounted");
        let (rect, content) = (details.boxes.border, details.boxes.content);
        match details.styles.name {
            Some("table-header") => {
                parts.push((rect.y0, rect.y1, rect.y1 - content.y1));
            }
            Some("table-row") if parts.len() < 3 => {
                parts.push((rect.y0, rect.y1, rect.y1 - content.y1));
            }
            _ => {}
        }
    });
    assert_eq!(parts, [(0.0, 40.0, 2.0), (40.0, 68.0, 1.0), (68.0, 96.0, 1.0)]);
}

#[test]
fn a_dock_has_a_lower_strip_and_a_thinner_frame() {
    use smudge::core::semantics::Role;
    use smudge::prelude::*;
    use smudge::widgets::dock::{DockLayout, DockPanel, dock};

    let mut app = sized(
        "dock-strip { height: 28px; }
        dock-floating { padding: 2px; border-width: 2px; }",
        || {
            let mut layout = DockLayout::default();
            layout.add("files", &[]).expect("a new panel");
            layout.add("log", &[]).expect("a new panel");
            layout
                .float("log", Rect::new(100.0, 60.0, 340.0, 240.0))
                .expect("a floating panel");
            dock(RwSignal::new(layout), |key| DockPanel::new(key.to_owned(), panel))
                .height(px(300.0))
        },
    );
    app.frame();
    let tops: Vec<f32> = app
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::TabPanel)
        .map(|node| node.bounds.y0)
        .collect();
    assert_eq!(tops, [28.0, 60.0 + 4.0 + 28.0]);
}

#[test]
fn the_caret_of_a_field_is_two_pixels_wide() {
    use smudge::core::paint::{DisplayItem, PaintOp};
    use smudge::prelude::*;

    let mut app = sized("text-caret { width: 2px; }", || {
        text_input(RwSignal::new(String::new())).autofocus()
    });
    app.frame();
    let carets = app
        .display_list()
        .items()
        .iter()
        .filter(|item| {
            matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. })
                if rect.width() == 2.0 && rect.height() > 10.0)
        })
        .count();
    assert_eq!(carets, 1);
}

#[test]
fn a_theme_brings_its_own_check_mark_and_close_sign() {
    use smudge::core::paint::{DisplayItem, PaintOp};
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;
    use smudge::widgets::checkbox;
    use smudge::widgets::dock::{DockLayout, DockNode, DockPanel, dock};

    let theme = Stylesheet::parse(
        "theme.css",
        r#"checkbox mark, menu-item mark, task-check {
            mark-path: path("M2 6.5L5 9.5 10.5 3");
            stroke-width: 2px;
            stroke-linecap: butt;
            stroke-linejoin: miter;
        }
        disclosure { mark-path: path("M4 2l4 4-4 4") stroke; }
        collapsible-header:expanded > disclosure { mark-path: path("M2 4l4 4 4-4") stroke; }
        window-button.close mark { mark-path: path("M3 3l6 6m0-6L3 9"); }
        dock-close > label { content: "\2715"; }"#,
    );
    assert!(theme.diagnostics().is_empty(), "{:?}", theme.diagnostics());

    TextSystem::bundled_only().install();
    let layout = DockLayout::new(DockNode::Group {
        panels: vec!["Mail".into()],
        active: "Mail".into(),
    });
    let layout = RwSignal::new(layout.expect("one panel is a layout"));
    let mut app = smudge::core::App::new(config(), move || {
        let mail = |key: &str| DockPanel::new(key.to_owned(), || label("Mail"));
        column()
            .child(checkbox("Unread", RwSignal::new(true)))
            .child(dock(layout.clone(), mail).width(px(120.0)).height(px(48.0)))
    });
    app.frame();
    let shown = |app: &smudge::core::App| {
        let (mut shapes, mut glyphs) = (Vec::new(), Vec::new());
        for item in app.display_list().items() {
            match item {
                DisplayItem::Op(PaintOp::Path(path)) => {
                    let stroke = path.stroke.as_ref().map(|stroke| stroke.width);
                    shapes.push((path.path.bounds().width(), stroke));
                }
                DisplayItem::Op(PaintOp::Glyphs { run, .. }) => {
                    glyphs.extend(run.glyphs.iter().map(|glyph| glyph.id));
                }
                _ => {}
            }
        }
        (shapes, glyphs)
    };
    let names = |app: &mut smudge::core::App| -> Vec<_> {
        let nodes = app.semantics_nodes().into_iter();
        nodes.map(|node| (node.label, node.value)).collect()
    };
    let (own, said) = (shown(&app), names(&mut app));
    app.set_desktop_stylesheets(vec![theme]);
    app.frame();
    let (shapes, glyphs) = shown(&app);
    assert_eq!(shapes, [(8.5, Some(2.0))]);
    assert_ne!(glyphs, own.1, "the close sign differs");
    assert_eq!(names(&mut app), said);
}

#[test]
fn a_list_of_contacts_has_lines_between_its_rows() {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    let sheet = Stylesheet::parse(
        "contacts.css",
        ".contact:not(:last-child) { border-bottom-width: 1px; border-color: var(--border); }
        .contact:first-child { border-radius: 8px 8px 0 0; }
        .contact:last-child { border-radius: 0 0 8px 8px; }
        .contact:focus-within { background: var(--surface-selected); }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let names = RwSignal::new(vec!["Ada", "Ben", "Cleo"]);
    let shown = names.clone();
    let mut app = smudge::core::App::new(config(), move || {
        let shown = shown.clone();
        let contact = |_| panel().height(px(10.0)).class("contact").focusable();
        column().child(for_each(move || shown.get(), |name| *name, contact))
    });
    app.add_stylesheet(sheet);
    let lines = |app: &mut smudge::core::App| {
        app.frame();
        let mut lines = Vec::new();
        app.visit_tree(|node| {
            let details = app.node_details(node.id).expect("the node is mounted");
            if details.styles.classes.contains(&"contact") {
                let widths = details.resolved.layout.border_width;
                lines.push(widths.resolve(WritingDirection::LeftToRight).bottom);
            }
        });
        lines
    };
    assert_eq!(lines(&mut app), [1.0, 1.0, 0.0]);
    names.set(vec!["Cleo", "Ada"]);
    assert_eq!(lines(&mut app), [1.0, 0.0]);
}

#[test]
fn a_theme_sets_how_controls_move() {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;
    use smudge::widgets::spinner;

    let theme = Stylesheet::parse(
        "theme.css",
        "spinner { animation-duration: 2s; }
        progress { animation-duration: 3s; }
        text-caret { animation-duration: 0s; }
        switch-thumb { transition: spring(snappy); }
        menu, listbox, tooltip, toast { fade: spring(snappy); }
        menu, listbox, tooltip { fade-transform: translate(0, -6px) scale(0.97); }",
    );
    assert!(theme.diagnostics().is_empty(), "{:?}", theme.diagnostics());
    let mut app = smudge::core::App::new(config(), || panel().child(spinner()));
    app.set_desktop_stylesheets(vec![theme]);
    app.frame();
    assert!(app.is_animating());
    let still = Stylesheet::parse("still.css", "spinner { animation-duration: 0s; }");
    app.set_desktop_stylesheets(vec![still]);
    app.frame();
    assert!(!app.is_animating());
}
