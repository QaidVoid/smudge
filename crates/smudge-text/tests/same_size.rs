//! Compares texts that lay out only when their size changes with ones that
//! lay out on every edit.

use std::cell::RefCell;
use std::rc::Rc;

use proptest::prelude::*;
use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::semantics::SemanticsNode;
use smudge_core::style::{Align, Direction, Display, px};
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget, panel};
use smudge_test::Harness;
use smudge_text::{LabelExt, Span, SpanStyle, TextSystem, label, rich_text, text_area};

/// The texts that the edits choose from. Many are as wide as another one.
const TEXTS: [&str; 10] = [
    "12",
    "34",
    "1 234 567",
    "7 654 321",
    "",
    "11 22\n33",
    "33 22\n11",
    "a label that wraps in a narrow box",
    "a label that warps in a narrow box",
    "111 111 111 111 111",
];

const LABELS: usize = 6;

#[derive(Clone, Debug)]
enum Step {
    Write(usize, usize),
    Narrow(f32),
    Hide(bool),
    Lines(Option<u32>),
    Resize(f32),
    Ask(f32),
    Follow(bool),
    Focus,
    Frame,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        8 => (0..LABELS + 2, 0..TEXTS.len()).prop_map(|(at, text)| Step::Write(at, text)),
        1 => (20.0f32..160.0).prop_map(Step::Narrow),
        1 => any::<bool>().prop_map(Step::Hide),
        1 => prop::option::of(1u32..3).prop_map(Step::Lines),
        1 => (60.0f32..260.0).prop_map(|width| Step::Resize(width.ceil())),
        1 => (30.0f32..260.0).prop_map(Step::Ask),
        1 => any::<bool>().prop_map(Step::Follow),
        1 => Just(Step::Focus),
        6 => Just(Step::Frame),
    ];
    prop::collection::vec(step, 1..30)
}

/// How one container lays the labels in it out.
#[derive(Clone, Debug)]
struct Around {
    is_row: bool,
    wraps: bool,
    is_block: bool,
    align: Option<Align>,
    width: Option<f32>,
}

fn arounds() -> impl Strategy<Value = Vec<Around>> {
    let align = prop::option::of(prop_oneof![
        Just(Align::Start),
        Just(Align::Center),
        Just(Align::Stretch)
    ]);
    let around = (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        align,
        prop::option::of(30.0f32..180.0),
    );
    let around = around.prop_map(|(is_row, wraps, is_block, align, width)| Around {
        is_row,
        wraps,
        is_block,
        align,
        width,
    });
    prop::collection::vec(around, 3)
}

/// What the app told its widgets and handlers.
type Log = Rc<RefCell<Vec<(usize, Rect)>>>;

/// A widget that notes where the layout puts it.
struct Placed(usize, Log);

impl Widget for Placed {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let width = match input.available_width {
            AvailableSpace::Definite(width) => width.min(30.0),
            _ => 30.0,
        };
        Some(Size::new(width, 7.0))
    }

    fn laid_out(&mut self, rect: Rect, _content: Rect) {
        self.1.borrow_mut().push((self.0, rect));
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

struct Texts {
    /// Whether every edit of a text also changes a style of it that the
    /// layout reads, without any effect on the result.
    always: bool,
    harness: Harness,
    texts: Vec<RwSignal<String>>,
    limits: Vec<RwSignal<f32>>,
    width: RwSignal<f32>,
    hidden: RwSignal<bool>,
    lines: RwSignal<Option<u32>>,
    follows: RwSignal<bool>,
    placed: Log,
    revealed: Rc<RefCell<Vec<Point>>>,
    /// What each text showed when its edits were last noted.
    known: Vec<(String, Option<u32>)>,
}

impl Texts {
    fn new(always: bool, arounds: Vec<Around>) -> Texts {
        TextSystem::bundled_only().install();
        let texts: Vec<_> = (0..LABELS + 2)
            .map(|at| RwSignal::new(TEXTS[at].to_owned()))
            .collect();
        let limits: Vec<_> = texts.iter().map(|_| RwSignal::new(9000.0)).collect();
        let (width, hidden) = (RwSignal::new(70.0), RwSignal::new(false));
        let (lines, follows) = (RwSignal::new(None), RwSignal::new(false));
        let (placed, revealed) = (Log::default(), Rc::new(RefCell::new(Vec::new())));
        let harness = Harness::new(200.0, 140.0, 1.0, {
            let (shown, limits, width) = (texts.clone(), limits.clone(), width.clone());
            let (hidden, lines, follows) = (hidden.clone(), lines.clone(), follows.clone());
            let (placed, revealed) = (Rc::clone(&placed), Rc::clone(&revealed));
            move || {
                let mut content = panel()
                    .direction(Direction::Column)
                    .height(px(90.0))
                    .clip(true)
                    .follow(follows)
                    .on_reveal(move |to| revealed.borrow_mut().push(to));
                for (at, around) in arounds.into_iter().enumerate() {
                    let mut group = panel()
                        .direction(if around.is_row {
                            Direction::Row
                        } else {
                            Direction::Column
                        })
                        .wrap(around.wraps)
                        .shrink(0.0);
                    if around.is_block {
                        group = group.display(Display::Block);
                    }
                    if let Some(align) = around.align {
                        group = group.align_items(align);
                    }
                    if let Some(width) = around.width {
                        group = group.width(px(width));
                    }
                    for each in 0..2 {
                        let at = at * 2 + each;
                        let (text, limit) = (shown[at].clone(), limits[at].clone());
                        let (lines, log) = (lines.clone(), Rc::clone(&placed));
                        group = group
                            .child(
                                label(move || text.get())
                                    .max_lines(move || lines.get())
                                    .max_width(move || px(limit.get()))
                                    .on_layout(move |rect| log.borrow_mut().push((at, rect))),
                            )
                            .child(Element::new(Placed(10 + at, Rc::clone(&placed))));
                    }
                    content = content.child(group);
                }
                let (text, limit) = (shown[LABELS].clone(), limits[LABELS].clone());
                let spans = move || {
                    let bold = SpanStyle {
                        weight: Some(smudge_text::FontWeight::BOLD),
                        ..SpanStyle::default()
                    };
                    Rc::from([
                        Span::new(text.get(), SpanStyle::default()),
                        Span::new(text.get(), bold),
                    ])
                };
                let rich = rich_text(spans).max_width(move || px(limit.get()));
                let field = text_area(shown[LABELS + 1].clone()).width(px(80.0));
                panel()
                    .direction(Direction::Column)
                    .child(content)
                    .child(
                        panel()
                            .width(move || px(width.get()))
                            .hidden(move || hidden.get())
                            .child(rich),
                    )
                    .child(field)
            }
        });
        let known = TEXTS[..texts.len()].iter();
        let known = known.map(|text| ((*text).to_owned(), None)).collect();
        Texts {
            always,
            known,
            harness,
            texts,
            limits,
            width,
            hidden,
            lines,
            follows,
            placed,
            revealed,
        }
    }

    /// Lets each text that changed since the last call lay out.
    fn note_edits(&mut self) {
        let lines = self.lines.read(|lines| *lines);
        for (at, text) in self.texts.iter().enumerate() {
            let now = (text.read(String::clone), lines);
            if self.known[at] != now {
                self.known[at] = now;
                self.limits[at].update(|limit| *limit += 1.0);
            }
        }
    }

    fn run(&mut self, step: &Step) {
        if self.always && matches!(step, Step::Ask(_) | Step::Focus | Step::Frame) {
            self.note_edits();
        }
        match *step {
            Step::Write(at, text) => {
                self.texts[at].set(TEXTS[text].to_owned());
            }
            Step::Narrow(width) => self.width.set(width),
            Step::Hide(hidden) => self.hidden.set(hidden),
            Step::Lines(lines) => self.lines.set(lines),
            Step::Resize(width) => self
                .harness
                .app()
                .set_viewport(Size::new(width, 140.0), 1.0),
            Step::Ask(width) => {
                self.harness.app().wanted_size(Size::new(width, 100.0));
            }
            Step::Follow(follows) => self.follows.set(follows),
            Step::Focus => self.harness.press_key(smudge_core::input::Key::Tab),
            Step::Frame => {
                self.harness.frame();
            }
        }
    }

    fn semantics(&mut self) -> Vec<SemanticsNode> {
        self.harness.app().semantics_nodes()
    }
}

fn compare(steps: &[Step], arounds: &[Around]) {
    let mut texts = Texts::new(false, arounds.to_vec());
    let mut control = Texts::new(true, arounds.to_vec());
    for step in [Step::Frame].iter().chain(steps).chain([&Step::Frame]) {
        texts.run(step);
        control.run(step);
        if let Step::Ask(width) = *step {
            let room = Size::new(width, 100.0);
            let wanted = texts.harness.app().wanted_size(room);
            assert_eq!(wanted, control.harness.app().wanted_size(room));
        }
        if matches!(step, Step::Frame) {
            assert_eq!(texts.harness.layout_dump(), control.harness.layout_dump());
            assert_eq!(texts.semantics(), control.semantics());
            assert_eq!(texts.placed, control.placed);
            assert_eq!(texts.revealed, control.revealed);
            texts.harness.assert_matches(&control.harness);
            texts.harness.assert_matches_full_repaint();
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_text_that_keeps_its_size_leaves_what_a_layout_would(
        steps in steps(),
        arounds in arounds(),
    ) {
        compare(&steps, &arounds);
    }
}

#[test]
fn a_following_view_shows_its_end_after_a_text_changed_and_changed_back() {
    let around = Around {
        is_row: false,
        wraps: false,
        is_block: false,
        align: None,
        width: None,
    };
    let steps = [
        Step::Follow(true),
        Step::Write(0, 1),
        Step::Focus,
        Step::Write(0, 0),
        Step::Ask(30.0),
    ];
    compare(&steps, &[around.clone(), around.clone(), around]);
}
