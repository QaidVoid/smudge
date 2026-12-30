//! The parts an app adds to a text area: a gutter beside the text, and
//! drawings behind the selection and over the text.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Drag, Handled, by_finger, event_time};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{ComputedText, EdgeValues, Length, WritingDirection, px};
use smudge_core::theme::{ColorToken, ColorValue, Theme};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget};
use smudge_core::window::Cursor;

use crate::chrome::{InputChrome, click_at, handle_move, layout_position};
use crate::handles::{drag, handle_cancel, handle_lift, long_press};
use crate::input::{Editor, EditorParagraph, ParagraphChange};
use crate::style::TextStyle;
use crate::system::TextSystem;

/// A drawing of the app in the box of an area or its gutter.
pub(crate) type Draw = Box<dyn Fn(&TextPainter)>;

/// The app's colors for one paragraph.
pub(crate) type Colors = Box<dyn FnMut(&Editor, usize, &mut Vec<(Range<usize>, ColorValue)>)>;

/// What hears about replaced paragraphs.
pub(crate) type Changed = Box<dyn FnMut(&Editor, ParagraphChange)>;

type Width = Box<dyn FnMut(&Editor, &TextStyle) -> f32>;
type Press = Box<dyn FnMut(&Editor, GutterPress) -> Handled>;

/// What an app added to one text area.
pub(crate) struct Parts {
    /// Draws behind the selection.
    pub(crate) behind: RefCell<Option<Draw>>,
    /// Draws over the text.
    pub(crate) over: RefCell<Option<Draw>>,
    /// Colors the paragraphs in sight.
    pub(crate) colors: RefCell<Option<Colors>>,
    /// Hears which paragraphs were replaced.
    changed: RefCell<Option<Changed>>,
    /// Whether that already heard about all paragraphs.
    begun: Cell<bool>,
    gutter: RefCell<Option<Gutter>>,
    /// Counts what a gutter has to follow, while there is one.
    shown: RwSignal<u64>,
}

impl Parts {
    pub(crate) fn new() -> Parts {
        Parts {
            behind: RefCell::default(),
            over: RefCell::default(),
            colors: RefCell::default(),
            changed: RefCell::default(),
            begun: Cell::new(false),
            gutter: RefCell::default(),
            shown: crate::signal(0),
        }
    }

    /// Has the gutter measure and paint itself again.
    pub(crate) fn follow(&self) {
        if self.gutter.borrow().is_some() {
            self.shown.update(|count| *count = count.wrapping_add(1));
        }
    }

    /// Has `handler` hear about all paragraphs, and then about each change.
    pub(crate) fn set_changed(&self, handler: Changed) {
        self.changed.replace(Some(handler));
        self.begun.set(false);
    }

    /// Tells the app which paragraphs were replaced since the last time.
    pub(crate) fn report(&self, editor: &Editor) {
        let mut changed = self.changed.borrow_mut();
        let Some(handler) = changed.as_mut() else {
            return;
        };
        let change = editor.take_paragraph_change();
        if !self.begun.replace(true) {
            let all = ParagraphChange {
                first: 0,
                removed: 0,
                inserted: editor.paragraph_count(),
            };
            handler(editor, all);
        } else if let Some(change) = change {
            handler(editor, change);
        }
    }

    /// Puts `gutter` in, and returns whether there was none before.
    pub(crate) fn set_gutter(&self, gutter: Gutter) -> bool {
        self.gutter.replace(Some(gutter)).is_none()
    }
}

/// A column beside the text of a text area, such as line numbers or marks.
///
/// Add one with [`TextAreaExt::gutter`](crate::TextAreaExt::gutter). It lies
/// at the start edge, which is the right one in a right-to-left area, and is
/// as tall as the area inside its border. The text, the caret and the
/// scrolling keep to the rest of the area. The app measures and draws the
/// gutter and can take its presses.
///
/// Its style name is `text-gutter`, and its color is that of muted text until
/// a stylesheet gives it another. A font and a background work as elsewhere,
/// and a border and a padding come on top of its width. It is no part of the
/// text for the selection, a copy or a screen reader.
///
/// This one numbers the paragraphs. The text of a number is as tall as the
/// text beside it as long as both have the same font:
///
/// ```
/// use std::sync::Arc;
///
/// use smudge_core::geometry::Point;
/// use smudge_core::paint::PaintOp;
/// use smudge_core::reactive::RwSignal;
/// use smudge_text::{Gutter, TextAreaExt, TextLayout, TextStyle, text_area};
///
/// let gutter = Gutter::new(
///     |editor, style| {
///         let last = editor.paragraph_count().to_string();
///         TextLayout::new(&last, style, None).size().width
///     },
///     |painter| {
///         let style = TextStyle::from(painter.text());
///         painter.paragraphs(|paragraph| {
///             let number = (paragraph.index() + 1).to_string();
///             let layout = TextLayout::new(&number, &style, None);
///             for run in layout.paint_runs() {
///                 painter.push(PaintOp::Glyphs {
///                     origin: Point {
///                         x: painter.content().x1 - layout.size().width,
///                         y: painter.origin().y + paragraph.offset().y,
///                     },
///                     brush: painter.text().color.into(),
///                     run: Arc::new(run),
///                 });
///             }
///         });
///     },
/// );
/// let area = text_area(RwSignal::new(String::from("one\ntwo"))).gutter(gutter);
/// ```
pub struct Gutter {
    width: RefCell<Width>,
    paint: Draw,
    press: RefCell<Option<Press>>,
}

impl Gutter {
    /// Creates a gutter that is as wide as `width` says and that `paint`
    /// draws.
    ///
    /// `width` gets the editor and the gutter's own text style, and answers
    /// in logical pixels. It runs again after every change of the text, the
    /// selection, the scrolling or the fonts, and when a signal it reads
    /// changes.
    ///
    /// `paint` runs whenever `width` did or the area moved, and must not write
    /// signals. A signal that `paint` reads has to be read in `width` too, or
    /// its changes paint nothing.
    pub fn new(
        width: impl FnMut(&Editor, &TextStyle) -> f32 + 'static,
        paint: impl Fn(&TextPainter) + 'static,
    ) -> Gutter {
        Gutter {
            width: RefCell::new(Box::new(smudge_core::hot::wrap2_refs_mut(width))),
            paint: Box::new(smudge_core::hot::wrap1_ref(paint)),
            press: RefCell::new(None),
        }
    }

    /// Runs `handler` when the gutter is pressed, or when a finger taps it or
    /// rests on it.
    ///
    /// The area takes the focus either way. After [`Handled::No`], as without
    /// a handler, the press goes on to the text: it places the caret at the
    /// start of the row and can begin a selection. The handler can edit the
    /// text and move the caret through the editor, and the area follows.
    pub fn on_press(
        self,
        handler: impl FnMut(&Editor, GutterPress) -> Handled + 'static,
    ) -> Gutter {
        let handler: Press = Box::new(smudge_core::hot::wrap2_ref_mut(handler));
        self.press.replace(Some(handler));
        self
    }
}

/// A press on a [`Gutter`].
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GutterPress {
    /// The index of the paragraph beside the press, or `None` above the first
    /// one and below the last one.
    pub paragraph: Option<usize>,
    /// The position from the top left corner of the gutter, in logical
    /// pixels.
    pub position: Point,
}

/// What an app draws a part of a text area with.
///
/// The drawings behind and over the text and those of a [`Gutter`] get one.
/// All of its places are in the coordinates that the operations of
/// [`TextPainter::push`] take. What is drawn outside [`TextPainter::area`] is
/// cut off.
pub struct TextPainter {
    chrome: Rc<InputChrome>,
    area: Rect,
    content: Rect,
    theme: Theme,
    /// Whether the drawing asked for the theme, so it is made again when the
    /// theme changes.
    themed: Cell<bool>,
    text: ComputedText,
    ops: RefCell<Vec<PaintOp>>,
}

impl TextPainter {
    /// Runs `draw` for the node of `cx`, whose drawings `area` cuts off.
    pub(crate) fn run(
        draw: &Draw,
        chrome: &Rc<InputChrome>,
        cx: &PaintCx<'_>,
        area: Rect,
        content: Rect,
        out: &mut Vec<PaintOp>,
    ) {
        let painter = TextPainter {
            chrome: Rc::clone(chrome),
            area,
            content,
            theme: cx.theme.clone(),
            themed: Cell::new(false),
            text: cx.text().clone(),
            ops: RefCell::new(std::mem::take(out)),
        };
        draw(&painter);
        if painter.themed.get() {
            cx.theme.color(ColorToken::TEXT);
        }
        *out = painter.ops.into_inner();
    }

    /// Returns the editor of the area, to read the text and the selection. A
    /// drawing must not change them.
    pub fn editor(&self) -> &Editor {
        &self.chrome.editor
    }

    /// Returns the box that can be drawn in. For the area it lies inside the
    /// border and beside the gutter, with the padding.
    pub fn area(&self) -> Rect {
        self.area
    }

    /// Returns the box without the padding. For the area it is the part of
    /// the text that shows.
    pub fn content(&self) -> Rect {
        self.content
    }

    /// Returns where the top left corner of the text is, which is out of
    /// sight once the area has scrolled. [`EditorParagraph::offset`] and
    /// [`EditorParagraph::range_rects`] count from it.
    ///
    /// In a gutter only its height above or below the content box matters.
    pub fn origin(&self) -> Point {
        let (text, _) = self.chrome.laid_out.get().unwrap_or_default();
        Point {
            x: text.x0 + self.chrome.align_x.get() - self.chrome.scroll_x.get(),
            y: text.y0 + self.chrome.align_y.get() - self.chrome.scroll_y.get(),
        }
    }

    /// Returns whether the area shows its caret and its selection, which it
    /// does while it has the focus in a window that has it too.
    pub fn is_active(&self) -> bool {
        self.chrome.active.get()
    }

    /// Returns the font and the color of the area, or of the gutter in one.
    pub fn text(&self) -> &ComputedText {
        &self.text
    }

    /// Returns the tokens that apply here, for
    /// [`ColorValue::resolve`](smudge_core::theme::ColorValue::resolve).
    pub fn theme(&self) -> &Theme {
        self.themed.set(true);
        &self.theme
    }

    /// Hands the paragraphs in sight to `visit`, from top to bottom.
    pub fn paragraphs(&self, visit: impl FnMut(EditorParagraph<'_>)) {
        let top = self.origin().y;
        let rows = (self.area.y0 - top, self.area.y1 - top);
        self.chrome.editor.visible_paragraphs(rows, visit);
    }

    /// Draws `op` over what was drawn before.
    pub fn push(&self, op: PaintOp) {
        self.ops.borrow_mut().push(op);
    }
}

/// The node of a gutter.
pub(crate) struct GutterNode {
    chrome: Rc<InputChrome>,
    parts: Rc<Parts>,
    /// Lays the text out again when the gutter leaves it another width.
    relayout: RwSignal<u64>,
    style: Rc<RefCell<TextStyle>>,
    width: f32,
}

impl Widget for GutterNode {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if self.style.borrow_mut().update(text) {
            self.parts.follow();
        }
        Dirty::Paint
    }

    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: self.width,
            height: input.known_height.unwrap_or(0.0),
        })
    }

    fn laid_out(&mut self, rect: Rect, _content: Rect) {
        let before = self.chrome.gutter.replace(rect);
        if before.width() != rect.width() {
            self.relayout.update(|count| *count += 1);
            self.chrome.edits.update(|edits| *edits += 1);
        }
        self.chrome.lay_out_again();
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }

    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        if let Some(gutter) = self.parts.gutter.borrow().as_ref() {
            let area = inside_border(cx);
            TextPainter::run(&gutter.paint, &self.chrome, cx, area, cx.content, out);
        }
    }
}

/// Returns the rectangle of the node inside its border.
pub(crate) fn inside_border(cx: &PaintCx<'_>) -> Rect {
    let (rect, border) = (cx.rect, cx.border_widths());
    Rect::new(
        rect.x0 + border.left,
        rect.y0 + border.top,
        rect.x1 - border.right,
        rect.y1 - border.bottom,
    )
}

/// The key of the binding that follows the text beside a gutter.
struct FollowKey;

/// Builds the node of the gutter in `parts`.
pub(crate) fn gutter_node(
    chrome: &Rc<InputChrome>,
    parts: &Rc<Parts>,
    relayout: RwSignal<u64>,
) -> Element<GutterNode> {
    let style = Rc::new(RefCell::new(TextStyle::default()));
    let (follow, measured, shaped) = (Rc::clone(parts), Rc::clone(chrome), Rc::clone(&style));
    let (down, down_parts) = (Rc::clone(chrome), Rc::clone(parts));
    let (up, up_parts) = (Rc::clone(chrome), Rc::clone(parts));
    let (rested, rested_parts) = (Rc::clone(chrome), Rc::clone(parts));
    let (moved, cancelled) = (Rc::clone(chrome), Rc::clone(chrome));
    let dragged = Rc::clone(chrome);
    Element::new(GutterNode {
        chrome: Rc::clone(chrome),
        parts: Rc::clone(parts),
        relayout,
        style,
        width: 0.0,
    })
    .style_name("text-gutter")
    .absolute()
    .inset(EdgeValues::Logical {
        top: px(0.0),
        bottom: px(0.0),
        start: px(0.0),
        end: Length::auto(),
    })
    .cursor(Cursor::Default)
    .bind(
        FollowKey,
        move || {
            follow.shown.get();
            let _ = TextSystem::font_generation();
            let gutter = follow.gutter.borrow();
            let width = gutter.as_ref().map_or(0.0, |gutter| {
                (gutter.width.borrow_mut())(&measured.editor, &shaped.borrow())
            });
            if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            }
        },
        |node, width| {
            if node.width == width {
                return Dirty::Paint;
            }
            node.width = width;
            Dirty::Layout
        },
    )
    .on_pointer_down(move |position| {
        if by_finger() {
            down.handles.take_press(beside(&down, position));
        } else if press(&down, &down_parts, position) == Handled::No {
            click_at(&down, row_start(&down, position), event_time());
        }
    })
    .keep_pointer_drag()
    .on_pointer_move(move |position| handle_move(&moved, beside(&moved, position)))
    .on_pointer_up(move |position| {
        if up.handles.press.get().is_some() {
            let taken = press(&up, &up_parts, position) == Handled::Yes;
            let left = (!taken).then(|| row_start(&up, position));
            up.handles.press.set(left);
        }
        handle_lift(&up);
    })
    .on_pointer_cancel(move || handle_cancel(&cancelled))
    .on_long_press(move |position| {
        rested.handles.press.set(None);
        if press(&rested, &rested_parts, position) == Handled::No {
            long_press(&rested, row_start(&rested, position));
        }
    })
    .on_drag(move |step| {
        let step = match step {
            Drag::Moved(position) => Drag::Moved(beside(&dragged, position)),
            step => step,
        };
        drag(&dragged, step);
        Handled::No
    })
}

/// Turns a position in the gutter into one in the area.
fn beside(chrome: &InputChrome, position: Point) -> Point {
    let (gutter, inset) = (chrome.gutter.get().origin(), chrome.inset());
    let (text, _) = chrome.laid_out.get().unwrap_or_default();
    Point {
        x: position.x + gutter.x - text.x0 + inset.x,
        y: position.y + gutter.y - text.y0 + inset.y,
    }
}

/// Turns a position in the gutter into the start of the row beside it, also
/// where the row has scrolled sideways.
fn row_start(chrome: &InputChrome, position: Point) -> Point {
    let start = if chrome.editor.direction() == WritingDirection::RightToLeft {
        chrome.inside().width()
    } else {
        0.0
    };
    Point {
        x: chrome.inset().x + chrome.align_x.get() - chrome.scroll_x.get() + start,
        y: beside(chrome, position).y,
    }
}

/// Offers a press on the gutter to the app.
fn press(chrome: &InputChrome, parts: &Parts, position: Point) -> Handled {
    let gutter = parts.gutter.borrow();
    let Some(gutter) = gutter.as_ref() else {
        return Handled::No;
    };
    let mut handler = gutter.press.borrow_mut();
    let Some(handler) = handler.as_mut() else {
        return Handled::No;
    };
    let (_, y) = layout_position(chrome, beside(chrome, position));
    let press = GutterPress {
        paragraph: chrome.editor.paragraph_under(y),
        position,
    };
    chrome.lend(|editor| handler(editor, press))
}
