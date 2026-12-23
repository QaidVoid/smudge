//! Compares an app that a host asks for the size it wants with one that is
//! never asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use proptest::prelude::*;
use smudge_core::editor::{
    EditorOrigin, EditorPhase, EditorRevision, EditorSpan, EditorTransform, FocusedEditor,
    RangeRect,
};
use smudge_core::element::for_each;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{InputEvent, Key};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::TextOffset;
use smudge_core::style::{Direction, Edges, WritingDirection, pct, px};
use smudge_core::text::TextScale;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    SelectableExt, Span, SpanStyle, TextSystem, label, rich_text, selection_scope, text_area,
};

/// The words that every text is cut from.
const WORDS: &str = "a menu fits its longest item and wraps what is wider than the room";

/// What happens to both apps.
#[derive(Clone, Debug)]
enum Step {
    /// The host asks for the size in a room.
    Ask(f32, f32),
    /// A text gets some of the words.
    Write(usize, usize),
    /// A box gets another width.
    Narrow(f32),
    /// A label hides or shows.
    Toggle,
    /// The column of rows mounts others, from this one on, and keeps one of
    /// them this far below its top.
    Scroll(usize, usize, f32),
    /// The window gets another size and scale.
    Resize(f32, f32, f32),
    /// The window draws a frame.
    Frame,
    /// The person wants text this many times as large.
    Enlarge(f32),
    /// The system covers this much at the top and the left, and its keyboard
    /// this much at the bottom.
    Cover(f32, f32),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let sides = || (30.0f32..260.0, 20.0f32..200.0);
    let step = prop_oneof![
        3 => sides().prop_map(|(width, height)| Step::Ask(width, height)),
        2 => (0usize..4, 0..WORDS.len()).prop_map(|(text, end)| Step::Write(text, end)),
        1 => (20.0f32..160.0).prop_map(Step::Narrow),
        1 => Just(Step::Toggle),
        2 => (0usize..9, 0usize..4, 0.0f32..20.0)
            .prop_map(|(from, pinned, below)| Step::Scroll(from, pinned, below)),
        1 => (sides(), 0usize..3).prop_map(|((width, height), scale)| {
            Step::Resize(width.ceil(), height.ceil(), [1.0, 1.25, 2.0][scale])
        }),
        3 => Just(Step::Frame),
    ];
    prop::collection::vec(step, 1..14)
}

/// Steps between which the system changes the text size and what it covers.
fn steps_of_a_phone() -> impl Strategy<Value = Vec<Step>> {
    let system = prop_oneof![
        (0usize..4).prop_map(|scale| Step::Enlarge([1.0, 0.85, 1.3, 2.0][scale])),
        (0usize..3, 0usize..3).prop_map(|(bars, keyboard)| {
            Step::Cover([0.0, 7.0, 12.4][bars], [0.0, 30.0, 51.3][keyboard])
        }),
    ];
    let system = prop::collection::vec((any::<prop::sample::Index>(), system), 1..5);
    (steps(), system).prop_map(|(mut steps, system)| {
        for (at, step) in system {
            steps.insert(at.index(steps.len() + 1), step);
        }
        steps
    })
}

/// An app and the values that the steps change.
struct Asked {
    /// Whether the app lays its content out for a question. Otherwise it only
    /// applies the writes that wait, as every question does first.
    answers: bool,
    harness: Harness,
    texts: [RwSignal<String>; 4],
    width: RwSignal<f32>,
    hidden: RwSignal<bool>,
    first: RwSignal<usize>,
    pin: RwSignal<(usize, f32)>,
}

impl Asked {
    /// Creates an app with a row that has `padding` percent of the width around
    /// it.
    fn new(answers: bool, padding: f32) -> Asked {
        TextSystem::bundled_only().install();
        let texts = [12, 40, 66, 25].map(|end| RwSignal::new(WORDS[..end].to_owned()));
        let (width, hidden) = (RwSignal::new(70.0), RwSignal::new(false));
        let shown = texts.clone();
        let (narrow, gone) = (width.clone(), hidden.clone());
        let (first, pin) = (RwSignal::new(0), RwSignal::new((0, 0.0)));
        let (from, pinned) = (first.clone(), pin.clone());
        let harness = Harness::new(200.0, 150.0, 1.0, move || {
            let [first, second, third, typed] = shown;
            let beside = third.clone();
            let row = panel()
                .direction(Direction::Row)
                .gap(px(3.3))
                .child(label(move || first.get()).hidden(move || gone.get()))
                .child(panel().grow(1.0).child(label(move || second.get())))
                .child(
                    panel()
                        .width(move || px(narrow.get()))
                        .child(label(move || beside.get())),
                );
            let wrapping = panel()
                .direction(Direction::Row)
                .wrap(true)
                .padding(pct(padding))
                .safe_area_padding()
                .child(panel().width(pct(37.5)).child(label(move || third.get())))
                .child(text_area(typed).width(pct(48.0)));
            let rows = for_each(
                move || (from.get()..from.get() + 4).collect(),
                |row| *row,
                |row| {
                    let text = label(&WORDS[..4 + row * 5]);
                    panel().padding(px(1.3 + row as f32 * 0.7)).child(text)
                },
            );
            let rows = rows.column().pin_child(move || Some(pinned.get()));
            panel()
                .padding(px(4.6))
                .safe_area_padding()
                .child(row)
                .child(panel().height(px(60.0)).clip(true).child(rows))
                .child(wrapping)
        });
        Asked {
            answers,
            harness,
            texts,
            width,
            hidden,
            first,
            pin,
        }
    }

    fn run(&mut self, step: &Step) {
        match *step {
            Step::Ask(..) if !self.answers => {
                self.harness.app().take_wanted_change();
            }
            Step::Ask(width, height) => {
                self.harness.app().wanted_size(Size::new(width, height));
            }
            Step::Write(text, end) => self.texts[text].set(WORDS[..end].to_owned()),
            Step::Narrow(width) => self.width.set(width),
            Step::Toggle => self.hidden.update(|hidden| *hidden = !*hidden),
            Step::Scroll(first, pinned, below) => {
                self.first.set(first);
                self.pin.set((pinned, below));
            }
            Step::Resize(width, height, scale) => {
                let size = Size::new(width, height);
                self.harness.app().set_viewport(size, scale);
            }
            Step::Frame => {
                self.harness.frame();
            }
            Step::Enlarge(times) => {
                let sizes = TextScale::SAMPLED.map(|size| size * times);
                self.harness.app().set_text_scale(TextScale::sampled(sizes));
            }
            Step::Cover(bars, keyboard) => {
                let bars = Edges {
                    top: bars,
                    left: bars,
                    ..Edges::all(0.0)
                };
                self.harness.app().set_insets(bars, keyboard);
            }
        }
    }
}

/// Runs `steps` on an app that is asked and on one that is not, and compares
/// every frame.
fn compare(steps: &[Step], padding: f32) {
    let (mut asked, mut control) = (Asked::new(true, padding), Asked::new(false, padding));
    for step in steps.iter().chain([&Step::Frame]) {
        asked.run(step);
        control.run(step);
        if matches!(step, Step::Frame) {
            asked.harness.assert_matches(&control.harness);
            asked.harness.assert_matches_full_repaint();
        }
    }
}

/// What a person does with the texts of a reader between the questions.
#[derive(Clone, Debug)]
enum Act {
    /// One of the steps of the other apps.
    Step(Step),
    /// Clicks into the window, at shares of its sides.
    Click([f32; 2]),
    /// Selects by a drag from one place to another.
    Drag([f32; 2], [f32; 2]),
    /// Types a letter where the caret is.
    Type,
    /// Starts a line where the caret is.
    Break,
    /// An input method composes a word where the caret is.
    Compose,
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let place = || [0.0f32..1.0, 0.0f32..1.0];
    let act = prop_oneof![
        4 => (30.0f32..260.0, 20.0f32..200.0).prop_map(|(w, h)| Act::Step(Step::Ask(w, h))),
        2 => (0usize..4, 0..WORDS.len()).prop_map(|(text, end)| Act::Step(Step::Write(text, end))),
        1 => (90.0f32..260.0).prop_map(|width| Act::Step(Step::Narrow(width))),
        2 => Just(Act::Step(Step::Frame)),
        4 => place().prop_map(Act::Click),
        2 => (place(), place()).prop_map(|(from, to)| Act::Drag(from, to)),
        1 => Just(Act::Type),
        1 => Just(Act::Break),
        2 => Just(Act::Compose),
    ];
    prop::collection::vec(act, 2..16)
}

/// What an input method reads of the focused field.
#[derive(Debug, PartialEq)]
struct Field {
    revision: EditorRevision,
    span: EditorSpan,
    text: Option<String>,
    caret: Option<Rect>,
    lines: Vec<RangeRect>,
    visible: Rect,
    to_surface: EditorTransform,
    hit: Option<TextOffset>,
}

impl Field {
    fn read(editor: &FocusedEditor<'_>) -> Field {
        let span = editor.span();
        let mut lines = Vec::new();
        editor.range_rects(0..span.len(), &mut lines);
        Field {
            revision: editor.key().revision,
            text: editor.text(0..span.len()),
            caret: editor.caret_rect(editor.caret()),
            lines,
            visible: editor.visible(),
            to_surface: editor.to_surface(),
            hit: editor.offset_at(Point { x: 60.0, y: 150.0 }),
            span,
        }
    }
}

/// An app of links, selectable texts and a field, the links it followed and
/// what an input method heard of the field.
struct Reader {
    app: Asked,
    followed: Rc<RefCell<Vec<usize>>>,
    heard: Rc<RefCell<Vec<(EditorPhase, EditorOrigin, Field)>>>,
}

impl Reader {
    fn new(answers: bool, direction: WritingDirection) -> Reader {
        TextSystem::bundled_only().install();
        let texts = [12, 40, 66, 25].map(|end| RwSignal::new(WORDS[..end].to_owned()));
        let (width, hidden) = (RwSignal::new(170.0), RwSignal::new(false));
        let followed = Rc::new(RefCell::new(Vec::new()));
        let (shown, wide, log) = (texts.clone(), width.clone(), Rc::clone(&followed));
        let mut harness = Harness::new(200.0, 220.0, 1.0, move || {
            let blocks = shown.clone();
            let content = move || {
                let [first, second, third, typed] = shown.clone();
                let (wide, log, linked) = (wide.clone(), Rc::clone(&log), second.clone());
                let link = move |text: String, at| {
                    let log = Rc::clone(&log);
                    Span::link(text, move || log.borrow_mut().push(at))
                };
                let paragraph = rich_text(move || {
                    let plain = Span::new(format!(" {} ", linked.get()), SpanStyle::default());
                    Rc::from([link(first.get(), 0), plain, link("more".to_owned(), 1)])
                });
                panel()
                    .direction(Direction::Column)
                    .width(move || px(wide.get()))
                    .child(panel().child(paragraph.grow(1.0)))
                    .child(label(move || second.get()).selectable(1usize))
                    .child(label(move || third.get()).selectable(2usize))
                    .child(text_area(typed).width(pct(90.0)))
            };
            let scope = selection_scope(
                || Rc::from([1usize, 2]),
                move |&at| blocks[at].get(),
                content,
            );
            panel().writing_direction(direction).child(scope)
        });
        let heard = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&heard);
        harness.app().set_editor_observer(move |event| {
            let field = Field::read(&event.editor);
            log.borrow_mut().push((event.phase, event.origin, field));
        });
        Reader {
            app: Asked {
                answers,
                harness,
                texts,
                width,
                hidden,
                first: RwSignal::new(0),
                pin: RwSignal::new((0, 0.0)),
            },
            followed,
            heard,
        }
    }

    /// What an input method reads now, if a field has the focus.
    fn field(&mut self) -> Option<Field> {
        let app = self.app.harness.app();
        let key = app.editor_key(app.root_surface())?;
        app.focused_editor(key).as_ref().map(Field::read)
    }

    /// The runs of text and where a screen reader finds them.
    fn lines(&mut self) -> Vec<(String, Rect)> {
        let nodes = self.app.harness.app().semantics_nodes();
        let runs = nodes.into_iter().flat_map(|node| node.text_runs);
        runs.map(|run| (run.text, run.bounds)).collect()
    }

    fn act(&mut self, act: &Act) {
        let harness = &mut self.app.harness;
        let (width, height) = harness.app().surface_size();
        let at = |[x, y]: [f32; 2]| Point {
            x: x * width as f32,
            y: y * height as f32,
        };
        match *act {
            Act::Step(ref step) => self.app.run(step),
            Act::Click(place) => harness.click(at(place)),
            Act::Drag(from, to) => {
                harness.button_down(at(from));
                harness.move_to(at(to));
                harness.button_up(at(to));
            }
            Act::Type => harness.type_text("x"),
            Act::Break => harness.press_key(Key::Enter),
            Act::Compose => {
                let app = harness.app();
                let Some(key) = app.editor_key(app.root_surface()) else {
                    return;
                };
                let editor = app.focused_editor(key).expect("the key is new");
                let mut edit = editor.span().edit();
                let (anchor, cursor) = edit.selection;
                let start = anchor.min(cursor);
                let end = start + "word".len();
                edit.replace = vec![(start..anchor.max(cursor), "word".to_owned())];
                edit.selection = (end, end);
                edit.composing = Some(start..end);
                harness.event(InputEvent::ImeEdit { key, edit });
            }
        }
    }
}

/// Runs `acts` on a reader that is asked and on one that is not, and compares
/// the links they followed, where their lines are, what an input method reads
/// and hears, and every frame, with its caret and its selection.
fn compare_readers(acts: &[Act], direction: WritingDirection) {
    let (mut asked, mut control) = (Reader::new(true, direction), Reader::new(false, direction));
    let frame = &Act::Step(Step::Frame);
    for act in [frame].into_iter().chain(acts).chain([frame]) {
        asked.act(act);
        control.act(act);
        assert_eq!(asked.followed, control.followed);
        assert_eq!(asked.lines(), control.lines());
        assert_eq!(asked.field(), control.field());
        assert_eq!(asked.heard, control.heard);
        if matches!(act, Act::Step(Step::Frame)) {
            asked.app.harness.assert_matches(&control.app.harness);
        }
    }
}

#[test]
fn a_link_from_right_to_left_is_followed_where_it_shows_after_a_question() {
    TextSystem::bundled_only().install();
    let followed = Rc::new(Cell::new(0));
    let count = Rc::clone(&followed);
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        let link = rich_text(move || {
            let count = Rc::clone(&count);
            Rc::from([Span::link("link", move || count.set(count.get() + 1))])
        });
        panel()
            .writing_direction(WritingDirection::RightToLeft)
            .direction(Direction::Column)
            .child(link)
    });
    harness.frame();
    for (at, width) in [60.0, 500.0].into_iter().enumerate() {
        harness.app().wanted_size(Size::new(width, 80.0));
        harness.click(Point { x: 190.0, y: 9.0 });
        assert_eq!(followed.get(), at + 1);
    }
}

#[test]
fn a_question_right_after_typing_counts_the_new_line() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(200.0, 100.0, 1.0, || {
        panel().child(text_area(RwSignal::new(String::new())).width(px(120.0)))
    });
    let room = Size::new(200.0, 400.0);
    harness.frame();
    harness.click(Point { x: 5.0, y: 5.0 });
    harness.frame();
    let one = harness.app().wanted_size(room);
    assert!(!harness.app().take_wanted_change());
    harness.press_key(Key::Enter);
    assert!(harness.app().take_wanted_change());
    let two = harness.app().wanted_size(room);
    assert!(two.height > one.height * 1.5);
    harness.frame();
    assert_eq!(harness.app().wanted_size(room), two);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn an_app_that_is_asked_draws_what_one_that_never_is_draws(steps in steps()) {
        compare(&steps, 0.0);
    }

    #[test]
    fn so_does_one_whose_text_grows_and_whose_edges_are_covered(steps in steps_of_a_phone()) {
        compare(&steps, 6.0);
    }
    #[test]
    fn a_click_and_a_selection_right_after_a_question_land_on_what_shows(
        acts in acts(),
        to_left in any::<bool>(),
    ) {
        let to_left = to_left.then_some(WritingDirection::RightToLeft);
        compare_readers(&acts, to_left.unwrap_or(WritingDirection::LeftToRight));
    }
}
