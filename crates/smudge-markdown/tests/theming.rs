//! Theme rules rendered through the same Markdown, code and diff entry points as an app.

use smudge_core::element::IntoElement;
use smudge_core::geometry::{Color, Point};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Checked, Role};
use smudge_core::style::{TextAlign, pct};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_markdown::{
    MarkdownOptions, MarkdownSource, code_view, default_stylesheet, diff_view,
    diff_view_from_unified, markdown, markdown_blocks,
};
use smudge_test::Harness;
use smudge_text::TextSystem;

#[test]
fn the_default_sheet_selects_all_parts_without_diagnostics() {
    let sheet = default_stylesheet();
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut subjects = Vec::new();
    for rule in include_str!("../src/default.css").split_terminator('}') {
        if rule.trim().is_empty() {
            continue;
        }
        let (selectors, declarations) = rule.split_once('{').expect("a flat rule");
        assert!(!declarations.trim().is_empty());
        for selector in selectors.split(',') {
            let mut words = selector.split_ascii_whitespace();
            let target = words.next_back().expect("a subject");
            let name = target.split(['.', ':']).next().expect("a name");
            if matches!(name, "rich-text" | "label" | "button" | "scroll-view") {
                assert!(words.next().is_some(), "{selector} needs a local ancestor");
            }
            subjects.push(name);
        }
    }
    for name in "markdown markdown-block rich-text code-block scroll-view code-header label button
        thematic-break blockquote blockquote-bar markdown-table markdown-cell footnotes
        footnote-list footnote markdown-list markdown-list-item task-item task-box task-check
        code-view diff-view diff-line diff-line-number"
        .split_ascii_whitespace()
    {
        assert!(subjects.contains(&name), "no default selects {name}");
    }
}

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

fn scene<E: IntoElement + 'static>(build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(360.0, 240.0, 1.0, build);
    let css = RwSignal::new(String::new());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.frame();
    window.settle();
    Scene { window, css }
}

fn document(text: &str) -> Scene {
    let source = MarkdownSource::new();
    source.push(text);
    scene(move || {
        markdown(
            &source,
            MarkdownOptions::default()
                .code_header(true)
                .math(|_, _| None),
        )
        .width(pct(100.0))
        .height(pct(100.0))
    })
}

impl Scene {
    fn apply(&mut self, css: impl Into<String>) {
        self.css.set(css.into());
        self.window.frame();
        self.window.settle();
        self.window.assert_matches_full_repaint();
    }

    fn marked(&self, x: u32, y: u32) -> bool {
        let [r, g, b, _] = self.window.pixel(x, y).expect("in bounds");
        r.min(b).saturating_sub(g) > 65
    }

    #[track_caller]
    fn mark(&mut self, selector: &str, property: &str) {
        self.apply(format!("{selector} {{ {property}: #ff00ff; }}"));
        assert!(
            (0..240).any(|y| (0..360).any(|x| self.marked(x, y))),
            "{selector} should paint {property}"
        );
    }

    fn glyph_sizes(&mut self) -> Vec<f32> {
        self.window
            .app()
            .display_list()
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs { run, .. }) => Some(run.size),
                _ => None,
            })
            .collect()
    }

    fn fills(&mut self, ink: Color) -> usize {
        self.window.app().display_list().items().iter().filter(|item| {
            matches!(item, DisplayItem::Op(PaintOp::FillRect {brush: smudge_core::brush::Brush::Solid(color), ..}) if *color == ink)
        }).count()
    }
}

#[test]
fn the_public_sheet_recreates_a_mounted_rule() {
    let mut rule = document("---\n");
    let mut custom = scene(|| {
        panel()
            .default_stylesheet(default_stylesheet())
            .child(panel().style_name("thematic-break").width(pct(100.0)))
    });
    let ink = Theme::light().color(ColorToken::BORDER);
    assert_eq!(rule.fills(ink), 1);
    assert_eq!(custom.fills(ink), 1);
    assert_eq!(custom.window.pixel(40, 0), rule.window.pixel(40, 4));
    assert_ne!(custom.window.pixel(40, 0), custom.window.pixel(40, 1));
}

#[test]
fn headings_keep_both_classes_and_their_level_in_both_views() {
    let source = MarkdownSource::new();
    source.push("# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n");
    for blocks in [false, true] {
        let shown = source.clone();
        let mut view = scene(move || {
            if blocks {
                markdown_blocks(&shown, MarkdownOptions::default())
            } else {
                markdown(&shown, MarkdownOptions::default())
            }
            .width(pct(100.0))
            .height(pct(100.0))
        });
        let levels = [2.0, 1.6, 1.3, 1.15, 1.0, 0.9];
        assert_eq!(view.glyph_sizes(), levels.map(|scale| 14.0 * scale));
        for n in 1..=6 {
            view.mark(&format!("markdown rich-text.heading.h{n}"), "color");
        }
        view.apply("rich-text.heading { font-size: 12px; }");
        assert_eq!(view.glyph_sizes(), [12.0; 6]);
    }
}

#[test]
fn heading_code_and_unrendered_math_accept_part_overrides() {
    let mut view = document("## `title` and $formula$\n\n`body`\n");
    view.apply("rich-text.h2::code { font-size: 19px; background: #ff00ff; }");
    assert_eq!(view.fills(Color::rgb(255, 0, 255)), 2);
    assert_eq!(view.glyph_sizes().iter().filter(|&&s| s == 19.0).count(), 2);
    assert!(view.glyph_sizes().contains(&(14.0 * 0.9)));
}

#[test]
fn inline_chips_stop_at_the_fence_and_the_header_has_its_own_ink() {
    let mut view = document("`chip`\n\n```plain\nplain\n```\n");
    let background = Theme::light().color(ColorToken::SURFACE_HOVER);
    assert_eq!(view.fills(background), 2);
    view.apply("rich-text.code-chips::code { background: #ff00ff; font-size: 17px; }");
    assert_eq!(view.fills(Color::rgb(255, 0, 255)), 1);
    assert_eq!(view.fills(background), 1);
    assert_eq!(view.glyph_sizes().iter().filter(|&&s| s == 17.0).count(), 1);
    view.mark("code-block", "background");
    view.mark("code-block scroll-view rich-text", "color");
    view.mark("code-block code-header", "background");
    view.mark("code-header > label", "color");
    view.mark("code-header > button", "background");
}

#[test]
fn checked_boxes_follow_their_own_read_only_task() {
    let mut view = document("- [x] done\n  - [ ] nested\n- [ ] open\n");
    let rows: Vec<_> = view
        .window
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::CheckBox)
        .collect();
    assert_eq!(rows.len(), 3);
    let accent = Theme::light().color(ColorToken::ACCENT);
    assert_eq!(view.fills(accent), 1);
    for row in &rows {
        assert!(!row.pressable && !row.focusable);
    }
    view.mark("task-item:checked > * > task-box", "background");
    for row in &rows {
        let (x, y) = (row.bounds.x0 as u32 + 4, row.bounds.y0 as u32 + 4);
        assert_eq!(view.marked(x, y), row.checked == Some(Checked::True));
    }
    view.mark("task-item:checked task-box task-check", "color");
    view.mark("task-item", "background");
    let mut flat = document("- [x] done\n- [ ] open\n");
    flat.mark("task-item:checked task-box", "background");
    assert_eq!(flat.fills(Color::rgb(255, 0, 255)), 1);
}

#[test]
fn the_check_of_a_task_follows_its_size_and_its_stroke() {
    let mut view = document("- [x] done\n");
    let area = |view: &Scene| {
        let mut rows = Vec::new();
        let mut columns = Vec::new();
        for (x, y) in (0..240).flat_map(|y| (0..360).map(move |x| (x, y))) {
            if view.marked(x, y) {
                rows.push(y);
                columns.push(x);
            }
        }
        let size = |at: &[u32]| at.iter().max().unwrap() - at.iter().min().unwrap() + 1;
        (size(&columns), size(&rows))
    };
    let ink = "task-check { color: #ff00ff !important; }";
    view.apply(ink);
    let own = area(&view);
    assert!(own.0 <= 12 && own.1 <= 12, "{own:?}");

    let mut css = format!(
        "{ink} task-box {{ width: 80px; height: 80px; }}
         task-check {{ width: 60px; height: 60px; }}"
    );
    view.apply(&css);
    let large = area(&view);
    assert!(large.0 >= 40 && large.1 >= 30, "{large:?}");

    let mut shown = vec![view.window.png()];
    let mut height = Vec::new();
    for stroke in [
        "stroke-width: 12px",
        "stroke-linejoin: bevel",
        "stroke-linejoin: miter",
        "stroke-linecap: butt",
        "stroke-linecap: square",
    ] {
        css.push_str(&format!("task-check {{ {stroke}; }}"));
        view.css.set(css.clone());
        let report = view.window.frame();
        assert!(!report.layout_ran, "{stroke}");
        assert_eq!(report.nodes_painted, 1, "{stroke}");
        view.window.assert_matches_full_repaint();
        let picture = view.window.png();
        assert!(!shown.contains(&picture), "{stroke}");
        shown.push(picture);
        height.push(area(&view).1);
    }
    assert!(height[0] > large.1, "the line is wider");
    assert!(height[1] < height[0], "a bevel cuts the corner off");
    assert!(height[2] > height[0], "a miter reaches further");
}

#[test]
fn a_stylesheet_replaces_the_check_of_a_task() {
    let mut view = document("- [x] done\n- [ ] open\n");
    let ink = "task-check { color: #ff00ff !important; stroke-width: 2px; stroke-linecap: butt;";
    view.apply(format!("{ink} mark-path: path('M6 0V12'); }}"));
    let count = |view: &Scene| {
        let all = (0..240).flat_map(|y| (0..360).map(move |x| (x, y)));
        all.filter(|&(x, y)| view.marked(x, y)).count()
    };
    assert_eq!(count(&view), 24, "a line in the done task alone");
    view.css
        .set(format!("{ink} mark-path: path('M0 0H12V3H0Z') fill; }}"));
    assert!(!view.window.frame().layout_ran);
    view.window.assert_matches_full_repaint();
    assert_eq!(count(&view), 36);
}

#[test]
fn a_stylesheet_replaces_the_bullet_and_not_the_numbers() {
    let mut view = document("- Item\n\n1. First\n");
    let said = |view: &mut Scene| -> Vec<_> {
        let nodes = view.window.app().semantics_nodes();
        nodes.into_iter().map(|node| node.value).collect()
    };
    let before = said(&mut view);
    assert!(before.contains(&Some("\u{2022}".to_owned())));
    let glyphs = |view: &mut Scene| -> usize {
        let items = view.window.app().display_list().items();
        items
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs { run, .. }) => Some(run.glyphs.len()),
                _ => None,
            })
            .sum()
    };
    let own = glyphs(&mut view);
    view.apply("markdown-list-item label { content: '-->'; }");
    assert_eq!(glyphs(&mut view), own + 2, "one bullet of three glyphs");
    assert_eq!(said(&mut view), before);
    view.apply("markdown-list-item label { content: ''; }");
    assert_eq!(glyphs(&mut view), own - 1);
    assert_eq!(said(&mut view), before);
}

#[test]
fn a_replaced_back_link_reads_and_works_as_before() {
    let mut view = document("Item[^a]\n\n[^a]: Note\n");
    let link = |view: &mut Scene| {
        let nodes = view.window.app().semantics_nodes();
        let node = nodes
            .into_iter()
            .find(|node| node.value.as_deref() == Some("^"));
        let node = node.expect("the link reads as before");
        assert_eq!(node.links.as_slice(), std::slice::from_ref(&(0..1)));
        let stop = view.window.app().focus_stop_rect(node.id, 0);
        (node.bounds, stop.expect("the link takes the focus"))
    };
    let (own, _) = link(&mut view);
    for (content, wider) in [("back", true), ("", false)] {
        view.apply(format!("footnote rich-text {{ content: '{content}'; }}"));
        let (bounds, stop) = link(&mut view);
        assert_eq!(bounds.width() > own.width(), wider, "{content}");
        assert!(!stop.is_empty(), "{content}");
    }
}

#[test]
fn a_press_on_a_replaced_back_link_jumps_back() {
    let text = format!("[^a] item\n\n{}[^a]: Note\n", "Filler\n\n".repeat(40));
    let mut view = document(&text);
    view.apply("footnote rich-text { content: 'back'; }");
    let bounds = |view: &mut Scene, text: &str| {
        let nodes = view.window.app().semantics_nodes();
        let node = nodes
            .into_iter()
            .find(|node| node.value.as_deref() == Some(text));
        node.map(|node| node.bounds)
            .filter(|at| at.y0 >= 0.0 && at.y1 <= 240.0)
    };
    let press = |view: &mut Scene, x: f32, y: f32| {
        view.window.click(Point { x, y });
        view.window.settle();
    };
    let item = bounds(&mut view, "\u{b9} item").expect("the reference shows");
    press(&mut view, item.x0 + 2.0, (item.y0 + item.y1) / 2.0);
    let back = bounds(&mut view, "^").expect("the note shows");
    assert_eq!(bounds(&mut view, "\u{b9} item"), None);
    press(&mut view, back.x1 - 4.0, (back.y0 + back.y1) / 2.0);
    assert!(
        bounds(&mut view, "\u{b9} item").is_some(),
        "the end of the sign works"
    );
}

#[test]
fn lists_quotes_tables_and_footnotes_expose_their_own_parts() {
    let mut view = document("> Quote\n\n---\n\n- Item[^a]\n\n[^a]: Note\n");
    for name in [
        "markdown",
        "markdown-block.top-level",
        "markdown-list",
        "footnote-list",
    ] {
        view.mark(name, "color");
    }
    for name in [
        "markdown-list-item",
        "blockquote",
        "blockquote-bar",
        "thematic-break",
        "footnotes",
        "footnote",
    ] {
        view.mark(name, "background");
    }
    let mut table = document("| Header |\n|---|\n| Value |\n");
    table.mark("markdown-table", "color");
    table.mark("markdown-table > markdown-cell", "background");
    assert_eq!(table.fills(Color::rgb(255, 0, 255)), 2);
    table.mark("markdown-cell.header", "background");
    assert_eq!(table.fills(Color::rgb(255, 0, 255)), 1);
}

#[test]
fn code_and_diff_viewers_keep_their_own_fonts_and_addressable_rows() {
    let mut code = scene(|| code_view("Sample", ""));
    code.mark("code-view", "color");
    code.apply("code-view { font-size: 22px; }");
    assert_eq!(code.glyph_sizes(), [22.0]);
    let mut diff = scene(|| diff_view("same\nold\n", "same\nnew\n"));
    diff.mark("diff-view", "color");
    diff.mark("diff-line-number", "color");
    diff.mark("diff-view diff-line > rich-text", "color");
    let mut patch = scene(|| {
        diff_view_from_unified("--- a/note\n+++ b/note\n@@ -1,2 +1,2 @@\n same\n-old\n+new\n")
            .expect("a complete patch")
    });
    for class in ["file", "hunk", "added", "removed", "context"] {
        patch.mark(&format!("diff-view diff-line.{class}"), "background");
        assert_eq!(
            patch.fills(Color::rgb(255, 0, 255)),
            if class == "file" { 2 } else { 1 }
        );
    }
}

#[test]
fn diff_gutters_use_muted_ink_until_the_app_overrides_them() {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(320.0, 180.0, 1.0, || {
        diff_view("same\nold\n", "same\nnew\n")
    });
    let mut check = |scheme, gutter, body, sheet| {
        window.app().set_color_scheme(Some(scheme));
        if let Some(sheet) = sheet {
            window.app().add_stylesheet(sheet);
        }
        window.frame();
        window.settle();
        window.assert_matches_full_repaint();
        let nodes = window.app().semantics_nodes();
        let list = window.app().display_list();
        for (name, expected) in [
            ("Old line 1", gutter),
            ("New line 1", gutter),
            ("  same", body),
        ] {
            let bounds = nodes
                .iter()
                .find(|node| {
                    node.label.as_deref() == Some(name) || node.value.as_deref() == Some(name)
                })
                .expect("visible text on the context row")
                .bounds;
            let ink = list.items().iter().find_map(|item| {
                let DisplayItem::Op(PaintOp::Glyphs {
                    origin,
                    brush: smudge_core::brush::Brush::Solid(color),
                    run,
                }) = item
                else {
                    return None;
                };
                let glyph = run.glyphs.first()?;
                let at = Point {
                    x: origin.x + glyph.x,
                    y: origin.y + glyph.y,
                };
                (at.x < bounds.x1 && bounds.contains(at)).then_some(*color)
            });
            assert_eq!(ink, Some(expected), "{name} in {scheme:?}");
        }
    };
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        check(
            scheme,
            theme.color(ColorToken::TEXT_MUTED),
            theme.color(ColorToken::TEXT),
            None,
        );
    }
    check(
        ColorScheme::Dark,
        Color::rgb(255, 0, 255),
        Theme::dark().color(ColorToken::TEXT),
        Some(Stylesheet::parse(
            "app.css",
            "diff-line-number { color: #ff00ff; }",
        )),
    );
}

#[test]
fn code_stays_at_its_start_in_a_centered_page() {
    TextSystem::bundled_only().install();
    let glyphs = |part: &'static str, align| {
        let mut window = Harness::new(400.0, 200.0, 1.0, move || {
            let part = match part {
                "code view" => code_view("let n = 1;\n", "rust").into_any(),
                "diff view" => diff_view("let n = 1;\n", "let n = 2;\n").into_any(),
                text => {
                    let source = MarkdownSource::new();
                    source.push(text);
                    markdown(&source, MarkdownOptions::default())
                        .width(pct(100.0))
                        .into_any()
                }
            };
            panel()
                .column()
                .width(pct(100.0))
                .text_align(align)
                .child(part)
        });
        window.settle();
        let list = &window.app().frame().list;
        let places: Vec<f32> = list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) => {
                    run.glyphs.first().map(|glyph| origin.x + glyph.x)
                }
                _ => None,
            })
            .collect();
        assert!(!places.is_empty(), "{part} shows text");
        places
    };
    for part in ["code view", "diff view", "```\nlet n = 1;\nn\n```\n"] {
        assert_eq!(
            glyphs(part, TextAlign::Center),
            glyphs(part, TextAlign::Start)
        );
    }
    assert_ne!(
        glyphs("A paragraph.\n", TextAlign::Center),
        glyphs("A paragraph.\n", TextAlign::Start)
    );
}

#[test]
fn list_markers_stand_below_each_other_in_a_centered_page() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push("- one\n- two\n\n9. nine\n10. ten[^a]\n\n[^a]: note\n");
    let mut window = Harness::new(300.0, 300.0, 1.0, move || {
        panel()
            .column()
            .width(pct(100.0))
            .text_align(TextAlign::Center)
            .child(markdown(&source, MarkdownOptions::default()).width(pct(100.0)))
    });
    window.settle();
    let nodes = window.app().semantics_nodes();
    let mut markers = 0;
    for node in &nodes {
        let value = node.value.as_deref().unwrap_or_default();
        if ["•", "9.", "10.", "1."].contains(&value) {
            assert_eq!(node.text_runs[0].bounds.x0, 0.0, "{value}");
            markers += 1;
        }
    }
    assert_eq!(markers, 5);
}
