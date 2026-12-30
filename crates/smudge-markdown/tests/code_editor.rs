//! The code editor, driven through the harness.

use smudge_core::brush::Brush;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::{Handled, InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_markdown::{CodeEditor, code_editor};
use smudge_test::Harness;
use smudge_test::drawn::drawn_runs;
use smudge_text::{CaretRange, TextArea, TextAreaExt, TextSystem, text_area};

const LINE: Color = Color::rgb(1, 2, 3);
const NUMBER: Color = Color::rgb(4, 5, 6);
const SELECTION: Color = Color::rgb(7, 8, 9);
const SHEET: &str = "
    code-editor { --caret-line: rgb(1, 2, 3); }
    code-editor > text-gutter { color: rgb(4, 5, 6); }
    code-editor::selection { background-color: rgb(7, 8, 9); }
";
const SHIFT: Modifiers = Modifiers {
    shift: true,
    control: false,
    alt: false,
    meta: false,
};

struct Editing {
    harness: Harness,
    source: RwSignal<String>,
    selection: RwSignal<CaretRange>,
}

impl Editing {
    fn new(text: &str, build: impl FnOnce(CodeEditor) -> CodeEditor) -> Editing {
        Editing::area(text, |source| {
            build(code_editor(source, "rust")).into_area()
        })
    }

    /// Shows an area in a window of 420 by 200 between two fields, with the
    /// focus and the caret at the start.
    fn area(text: &str, build: impl FnOnce(RwSignal<String>) -> Element<TextArea>) -> Editing {
        TextSystem::bundled_only().install();
        let source = RwSignal::new(String::from(text));
        let selection = RwSignal::new(CaretRange::at(0));
        let area = build(source.clone())
            .selection(selection.clone())
            .width(px(400.0))
            .height(px(140.0))
            .autofocus();
        let mut harness = Harness::new(420.0, 200.0, 1.0, move || {
            let stop = || panel().height(px(10.0)).focusable();
            panel().column().child(stop()).child(area).child(stop())
        });
        harness.app().add_stylesheet(sheet(""));
        harness.settle();
        Editing {
            harness,
            source,
            selection,
        }
    }

    fn select(&mut self, anchor: usize, caret: usize) {
        self.selection.set(CaretRange::new(anchor, caret));
        self.harness.settle();
    }

    fn selected(&self) -> (usize, usize) {
        let range = self.selection.get();
        (range.anchor, range.caret)
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::default());
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.harness.press_key_with(key, modifiers);
        self.harness.settle();
    }

    fn undo(&mut self) {
        let modifiers = Modifiers {
            control: cfg!(not(target_os = "macos")),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        self.key_with(Key::Character("z".into()), modifiers);
    }

    fn node(&mut self) -> SemanticsNode {
        let nodes = self.harness.app().semantics_nodes();
        let mut nodes = nodes.into_iter();
        nodes
            .find(|node| node.role == Role::MultilineTextInput)
            .expect("the editor is a text field")
    }

    fn focused(&mut self) -> bool {
        let id = self.node().id;
        self.harness.app().focused() == Some(id)
    }

    /// The filled boxes of a color, in paint order.
    fn boxes(&mut self, color: Color) -> Vec<Rect> {
        let frame = self.harness.app().frame();
        let items = frame.list.items().iter();
        items
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::FillRect {
                    rect,
                    brush: Brush::Solid(filled),
                    ..
                }) if *filled == color => Some(*rect),
                _ => None,
            })
            .collect()
    }

    /// Where the numbers of the lines stand.
    fn numbers(&mut self) -> Vec<Point> {
        drawn_runs(self.harness.app().frame().list)
            .iter()
            .filter(|run| run.color() == NUMBER)
            .map(|run| run.origin)
            .collect()
    }
}

fn sheet(more: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("test.css", &format!("{SHEET}{more}"));
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

#[test]
fn tab_indents_the_line_of_the_caret_in_one_step() {
    let mut editing = Editing::new("ab\ncd", |editor| editor);
    editing.select(3, 3);
    editing.key(Key::Tab);
    assert_eq!(editing.source.get(), "ab\n    cd");
    assert_eq!(editing.selected(), (7, 7));
    editing.undo();
    assert_eq!(editing.source.get(), "ab\ncd");
    assert_eq!(editing.selected(), (3, 3));
}

#[test]
fn tab_indents_the_selected_lines_but_not_one_it_only_reaches() {
    let mut editing = Editing::new("ab\n\ncd\nef", |editor| editor.indent_width(2));
    editing.select(1, 7);
    editing.key(Key::Tab);
    assert_eq!(
        editing.source.get(),
        "  ab\n\n  cd\nef",
        "an empty line stays"
    );
    assert_eq!(editing.selected(), (3, 11));
    editing.undo();
    assert_eq!(editing.source.get(), "ab\n\ncd\nef");

    editing.select(7, 0);
    editing.key(Key::Tab);
    assert_eq!(
        editing.selected(),
        (11, 0),
        "the first indent is selected too"
    );
}

#[test]
fn shift_and_tab_takes_an_indent_or_a_tab_back() {
    let mut editing = Editing::new("  ab\n\tcd\n      ef\ngh", |editor| editor);
    editing.select(0, 20);
    editing.key_with(Key::Tab, SHIFT);
    assert_eq!(editing.source.get(), "ab\ncd\n  ef\ngh");
    assert_eq!(editing.selected(), (0, 13));
    editing.undo();
    assert_eq!(editing.source.get(), "  ab\n\tcd\n      ef\ngh");

    editing.select(1, 1);
    editing.key_with(Key::Tab, SHIFT);
    assert_eq!(editing.selected(), (0, 0), "the caret stays in its line");
    editing.key_with(Key::Tab, SHIFT);
    assert!(editing.focused(), "a line without an indent keeps the key");
}

#[test]
fn enter_keeps_the_indent_up_to_the_caret() {
    let mut editing = Editing::new("\t  word", |editor| editor);
    editing.select(7, 7);
    editing.key(Key::Enter);
    editing.harness.type_text("x");
    assert_eq!(editing.source.get(), "\t  word\n\t  x");
    editing.undo();
    editing.undo();
    assert_eq!(editing.source.get(), "\t  word");

    editing.select(1, 1);
    editing.key(Key::Enter);
    assert_eq!(
        editing.source.get(),
        "\t\n\t  word",
        "only what is before it"
    );
}

#[test]
fn home_goes_to_the_text_and_then_to_the_start_of_the_line() {
    let mut editing = Editing::new("a\n    word\n", |editor| editor);
    editing.select(8, 8);
    for at in [6, 2, 6] {
        editing.key(Key::Home);
        assert_eq!(editing.selected(), (at, at));
    }
    editing.select(8, 8);
    editing.key_with(Key::Home, SHIFT);
    assert_eq!(editing.selected(), (8, 6));
    editing.key_with(Key::Home, SHIFT);
    assert_eq!(editing.selected(), (8, 2));
}

#[test]
fn home_in_a_later_row_of_a_wrapped_line_goes_to_the_start_of_the_row() {
    let text = format!("    {}", "word ".repeat(30));
    let mut editing = Editing::new(&text, |editor| editor.wrap(true));
    editing.select(text.len() - 2, text.len() - 2);
    editing.key(Key::Home);
    let (row, _) = editing.selected();
    assert!(row > 50, "the last row begins at {row}");
    editing.key(Key::Home);
    assert_eq!(editing.selected(), (row, row));
}

#[test]
fn a_text_area_keeps_its_own_home_and_tab() {
    let mut editing = Editing::area("    word", text_area);
    editing.select(6, 6);
    editing.key(Key::Home);
    assert_eq!(editing.selected(), (0, 0));
    editing.key(Key::Tab);
    assert_eq!(editing.source.get(), "    word");
    assert!(!editing.focused());
}

#[test]
fn escape_lets_the_next_tab_leave_the_editor() {
    for modifiers in [Modifiers::default(), SHIFT] {
        let mut editing = Editing::new("ab", |editor| editor);
        editing.key(Key::Escape);
        assert!(editing.focused());
        editing.key_with(Key::Tab, modifiers);
        assert!(!editing.focused());
        assert_eq!(editing.source.get(), "ab");
    }

    let mut editing = Editing::new("ab", |editor| editor);
    editing.key(Key::Escape);
    editing.harness.type_text("x");
    editing.key(Key::Tab);
    assert!(editing.focused(), "another key takes the way out back");
    assert_eq!(editing.source.get(), "    xab");

    editing.key(Key::Escape);
    editing.select(0, 0);
    editing.key(Key::Tab);
    assert!(editing.focused(), "and so does a caret that moved");
}

#[test]
fn a_second_escape_reaches_what_is_around_the_editor() {
    TextSystem::bundled_only().install();
    let heard = RwSignal::new(0);
    let counted = heard.clone();
    let source = RwSignal::new(String::from("ab"));
    let mut harness = Harness::new(300.0, 100.0, 1.0, move || {
        panel()
            .on_key(move |event| {
                if event.pressed && event.key == Key::Escape {
                    counted.update(|count| *count += 1);
                }
                Handled::No
            })
            .child(code_editor(source, "rust").into_area().autofocus())
    });
    harness.settle();
    harness.press_key(Key::Escape);
    assert_eq!(heard.get(), 0);
    harness.event(InputEvent::Key(KeyEvent {
        key: Key::Escape,
        modifiers: Modifiers::default(),
        text: None,
        pressed: true,
        repeat: true,
    }));
    assert_eq!(heard.get(), 0, "a key that is held is one press");
    harness.press_key(Key::Escape);
    assert_eq!(heard.get(), 1);
}

#[test]
fn without_an_indent_width_tab_moves_the_focus() {
    let mut editing = Editing::new("ab", |editor| editor.indent_width(0));
    editing.key(Key::Tab);
    assert_eq!(editing.source.get(), "ab");
    assert!(!editing.focused());
}

#[test]
fn a_key_handler_of_the_app_comes_before_that_of_the_editor() {
    let mut editing = Editing::new("ab", |editor| {
        editor.on_editor_key(|editor, event| {
            if event.pressed && event.key == Key::Tab && event.modifiers.shift {
                editor.insert("!");
                return Handled::Yes;
            }
            Handled::No
        })
    });
    editing.key_with(Key::Tab, SHIFT);
    assert_eq!(editing.source.get(), "!ab");
    editing.key(Key::Tab);
    assert_eq!(editing.source.get(), "    !ab");
}

#[test]
fn the_line_of_the_caret_lies_behind_the_selection() {
    let mut editing = Editing::new("one\ntwo\nthree", |editor| editor);
    editing.select(4, 7);
    let frame = editing.harness.app().frame();
    let fills: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: Brush::Solid(color),
                ..
            }) => Some(*color),
            _ => None,
        })
        .collect();
    let at = |color| fills.iter().position(|fill| *fill == color);
    let (line, selected) = (at(LINE), at(SELECTION));
    assert!(line.expect("a caret line") < selected.expect("a selection"));

    let line = editing.boxes(LINE)[0];
    assert!((editing.numbers()[1].y - line.y0).abs() < 1.0);
    editing.select(0, 0);
    assert!(editing.boxes(LINE)[0].y0 < line.y0, "it follows the caret");
    editing.harness.assert_matches_full_repaint();

    editing.key(Key::Escape);
    editing.key(Key::Tab);
    assert!(editing.boxes(LINE).is_empty(), "it shows with the focus");
    editing.harness.assert_matches_full_repaint();
}

#[test]
fn numbers_stand_beside_the_first_row_of_their_lines() {
    let text = format!("{}\nb\n", "word ".repeat(40));
    let mut editing = Editing::new(&text, |editor| editor.wrap(true));
    let node = editing.node();
    assert_eq!(node.value.as_deref(), Some(text.as_str()));
    let rows: String = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(rows, text, "a screen reader hears the text alone");
    let help = "Press Escape and then Tab to leave the editor";
    assert_eq!(node.description.as_deref(), Some(help));
    let last = node.text_runs.iter().find(|run| run.text == "b\n");
    let last = last.expect("the second line").bounds;

    let numbers = editing.numbers();
    assert_eq!(numbers.len(), 3);
    assert!((numbers[1].y - last.y0).abs() < 1.0);
    assert!(numbers.iter().all(|number| number.x < last.x0));

    editing
        .harness
        .app()
        .add_stylesheet(sheet("code-editor > text-gutter { font-size: 9px; }"));
    editing.harness.settle();
    let small = editing.numbers();
    assert!(
        small[1].y > last.y0 + 2.0,
        "small numbers share the baseline"
    );
    editing.harness.assert_matches_full_repaint();
}

#[test]
fn numbers_are_shaped_once_while_the_text_scrolls() {
    let mut editing = Editing::new(&"let a = 1;\n".repeat(300), |editor| editor);
    let runs = |editing: &mut Editing| {
        let frame = editing.harness.app().frame();
        let mut runs = Vec::new();
        for item in frame.list.items() {
            if let DisplayItem::Op(PaintOp::Glyphs { run, brush, .. }) = item
                && *brush == Brush::Solid(NUMBER)
            {
                runs.push(run.clone());
            }
        }
        runs
    };
    let first = runs(&mut editing);
    editing.harness.move_to(Point { x: 200.0, y: 60.0 });
    editing.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 5.0 },
    });
    editing.harness.settle();
    let second = runs(&mut editing);
    let kept = second
        .iter()
        .filter(|run| first.iter().any(|old| std::sync::Arc::ptr_eq(old, run)));
    assert!(kept.count() + 1 >= first.len());
    editing.harness.assert_matches_full_repaint();
}

#[test]
fn a_press_on_a_number_selects_the_line() {
    let mut editing = Editing::new("one\ntwo\nthree", |editor| editor);
    let numbers = editing.numbers();
    for (line, range) in [(1, (4, 8)), (2, (8, 13))] {
        let at = Point {
            x: numbers[line].x + 2.0,
            y: numbers[line].y + 4.0,
        };
        editing.harness.click(at);
        editing.harness.settle();
        assert_eq!(editing.selected(), range);
    }
    assert!(editing.focused());
}

#[test]
fn an_editor_without_numbers_gives_their_room_to_the_text() {
    let mut numbered = Editing::new("one", |editor| editor);
    let mut plain = Editing::new("one", |editor| editor.line_numbers(false));
    assert!(plain.numbers().is_empty());
    let start = |editing: &mut Editing| editing.node().text_runs[0].bounds.x0;
    assert!(start(&mut plain) < start(&mut numbered) - 10.0);
}

#[test]
fn long_lines_scroll_or_wrap() {
    let text = "word ".repeat(100);
    let lines = |editing: &mut Editing| {
        let node = editing.node();
        let runs = node.text_runs.iter();
        runs.filter(|run| !run.continues_line).count()
    };
    let mut scrolls = Editing::new(&text, |editor| editor);
    assert_eq!(lines(&mut scrolls), 1);
    let mut wraps = Editing::new(&text, |editor| editor.wrap(true));
    assert!(lines(&mut wraps) > 5);
}

#[test]
fn code_reads_from_the_left_in_a_mirrored_interface() {
    TextSystem::bundled_only().install();
    let source = RwSignal::new(String::from("one"));
    let mut harness = Harness::new(300.0, 100.0, 1.0, move || {
        panel()
            .writing_direction(WritingDirection::RightToLeft)
            .column()
            .child(code_editor(source, "rust"))
    });
    harness.settle();
    let nodes = harness.app().semantics_nodes();
    let node = nodes
        .iter()
        .find(|node| node.role == Role::MultilineTextInput)
        .expect("the editor");
    assert!(node.text_runs[0].bounds.x0 < node.bounds.x0 + 80.0);
    assert!(node.text_runs[0].bounds.x1 < node.bounds.x1 - 20.0);
}

#[test]
fn an_unknown_language_edits_without_colors() {
    let mut editing = Editing::area("let a = 1;", |source| {
        code_editor(source, "no such language").into_area()
    });
    editing.harness.type_text("x");
    assert_eq!(editing.source.get(), "xlet a = 1;");
    let runs = drawn_runs(editing.harness.app().frame().list);
    let colors: std::collections::HashSet<_> = runs
        .iter()
        .map(|run| run.color())
        .filter(|color| *color != NUMBER)
        .map(|color| format!("{color:?}"))
        .collect();
    assert_eq!(colors.len(), 1);
}

#[cfg(feature = "syntax-highlighting")]
#[test]
fn colors_follow_an_edit_into_the_lines_below() {
    use smudge_core::theme::{ColorToken, Theme};

    let mut editing = Editing::new("let a = 1;\nlet b = 2;", |editor| editor);
    let theme = Theme::light();
    let comment = theme.color(ColorToken::CODE_COMMENT);
    let keyword = theme.color(ColorToken::CODE_KEYWORD);
    let count = |editing: &mut Editing, color: Color| {
        let runs = drawn_runs(editing.harness.app().frame().list);
        runs.iter().filter(|run| run.color() == color).count()
    };
    assert_eq!(count(&mut editing, keyword), 2);
    assert_eq!(count(&mut editing, comment), 0);
    editing.harness.type_text("/*");
    editing.harness.settle();
    assert_eq!(count(&mut editing, keyword), 0);
    assert_eq!(count(&mut editing, comment), 2, "both lines are a comment");
    editing.harness.assert_matches_full_repaint();
    editing.source.set(String::from("let a = 1;"));
    editing.harness.settle();
    assert_eq!(count(&mut editing, keyword), 1);
    editing.harness.assert_matches_full_repaint();
}
