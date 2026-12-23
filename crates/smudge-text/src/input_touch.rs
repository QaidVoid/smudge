//! What a finger asks of a text: the word under it, and one end of a selection
//! that follows a drag. A field and a block of a selection scope answer both
//! with [`Laid`].

use parley::Brush;

use super::*;

/// How far beside the text a finger still touches it, in logical pixels.
const NEAR: f32 = 8.0;

/// How far a finger goes into text that reads the other way before a dragged
/// end follows it there, in logical pixels.
const TURN: f32 = 4.0;

/// What one move of a dragged end leaves for the next one on its line.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lead {
    /// Whether the text under the finger reads to the left.
    rtl: Option<bool>,
    ahead: Option<Ahead>,
}

/// How a dragged end runs ahead of the finger, after it took in a whole word
/// that the finger is only part of the way through.
#[derive(Clone, Copy)]
pub(crate) struct Ahead {
    /// The end of that word, and where it lies.
    far: usize,
    edge: f32,
    /// Where the word begins. The lead goes away from there on.
    begin: f32,
    /// How far before the edge the end still counts as there.
    slack: f32,
    /// Which way the word goes on, as 1 or -1.
    out: f32,
    /// From the finger to the end.
    by: f32,
}

impl Ahead {
    /// Returns where the end is for a finger at `x`.
    fn led(&self, x: f32) -> f32 {
        let led = x + self.by;
        let out_of_word = ((self.begin - led) * self.out).max(0.0);
        led - self.out * out_of_word.min((self.by * self.out).max(0.0))
    }
}

/// Returns how far a finger at `x` is before `edge`, in the direction `out`. A
/// finger past the edge does not lead.
fn lead_to(edge: f32, x: f32, out: f32) -> f32 {
    ((edge - x) * out).max(0.0) * out
}

/// A character beside a place in the text.
pub(crate) struct Beside {
    /// The side away from that place.
    pub(crate) far: usize,
    /// Whether it reads to the left.
    rtl: bool,
    left: f32,
    right: f32,
}

/// The end of a selection that a finger drags.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    /// Where it is, or the edge where it enters another text.
    pub(crate) at: usize,
    /// Whether it is the last end, and not the first one.
    pub(crate) last: bool,
    /// Whether it comes from another text.
    pub(crate) enters: bool,
    /// The other end, when this text has it.
    pub(crate) other: Option<usize>,
}

/// A text with its layout, by byte offsets and in the coordinates of that
/// layout.
pub(crate) trait Laid {
    /// Returns the place under the point.
    fn byte_at(&mut self, x: f32, y: f32) -> usize;

    /// Returns the caret at `byte`, on the line of the text before it when it
    /// is the `last` end of a selection.
    fn caret_at(&mut self, byte: usize, last: bool) -> Rect;

    /// Returns the character after `byte`, or before it. A line break has no
    /// width.
    fn cluster_beside(&mut self, byte: usize, after: bool) -> Option<Beside>;

    /// Returns the word under the point.
    fn word_at(&mut self, x: f32, y: f32) -> Range<usize>;

    /// Returns the end of the word that `byte` is inside of, or `byte` when it
    /// lies between two.
    fn word_end(&mut self, byte: usize, last: bool) -> usize;

    /// Returns whether the text at the point reads to the left.
    fn rtl_at(&mut self, x: f32, y: f32) -> bool;

    /// Returns whether the text reads to the left that the `last` end of a
    /// selection at `byte`, or the first one, holds.
    fn reads_left(&mut self, byte: usize, last: bool) -> bool {
        self.cluster_beside(byte, !last)
            .is_some_and(|beside| beside.rtl)
    }

    /// Reports the rectangles of `range` that meet `rows`, from top to bottom.
    fn rects_in(&mut self, range: Range<usize>, rows: (f32, f32), emit: &mut dyn FnMut(Rect));

    /// Returns where the end `held` goes for a finger at the point, or `None`
    /// when it stays as it is.
    ///
    /// It goes outwards by words, once the point is past the middle of one,
    /// and back by characters. From inside a word it also goes outwards by
    /// characters, up to the end of the word. It never reaches the other end,
    /// and past text that reads the other way it stays where its own ends.
    fn follow(&mut self, held: Held, x: f32, y: f32, lead: &mut Lead) -> Option<usize> {
        let Held { at, last, .. } = held;
        let beyond = |a: usize, b: usize| if last { a > b } else { a < b };
        let row = self.caret_at(at, last);
        let same_row = !held.enters && (row.y0..=row.y1).contains(&y);
        let own = self.reads_left(at, last);
        let rtl = self.rtl_at(x, y);
        if same_row {
            let old = lead.rtl.unwrap_or(own);
            if rtl != old {
                if [x - TURN, x + TURN]
                    .iter()
                    .any(|x| self.rtl_at(*x, y) == old)
                {
                    return None;
                }
                lead.ahead = None;
            }
        } else {
            lead.ahead = None;
        }
        lead.rtl = Some(rtl);
        let under = self.byte_at(x, y);
        let mut byte = under;
        if beyond(under, at) {
            lead.ahead = None;
            let limit = if same_row {
                self.word_end(at, last)
            } else {
                at
            };
            if beyond(under, limit) {
                let word = self.word_at(x, y);
                let (near, far) = if last {
                    (word.start, word.end)
                } else {
                    (word.end, word.start)
                };
                if self.past_middle(word, last != rtl, x, y) {
                    byte = far;
                    lead.ahead = Some(self.ahead([near, far], last, rtl, x, y));
                } else {
                    byte = if beyond(near, limit) { near } else { limit };
                }
            }
        } else if let Some(ahead) = &mut lead.ahead {
            let led = ahead.led(x);
            if (led - ahead.edge) * ahead.out >= -ahead.slack {
                byte = ahead.far;
                if ahead.slack > 0.0 {
                    ahead.edge = if ahead.out > 0.0 {
                        ahead.edge.max(x)
                    } else {
                        ahead.edge.min(x)
                    };
                } else {
                    ahead.by = lead_to(ahead.edge, x, ahead.out);
                }
            } else {
                byte = self.byte_at(led, y);
            }
        }
        if let Some(other) = held.other {
            let (nearest, reads) = self
                .cluster_beside(other, last)
                .map_or((at, own), |beside| (beside.far, beside.rtl));
            let row = self.caret_at(nearest, last);
            if !beyond(byte, other) && rtl != reads && (row.y0..=row.y1).contains(&y) {
                byte = self.run_end(nearest, last);
            } else if !beyond(byte, nearest) {
                byte = nearest;
            }
        }
        Some(byte)
    }

    /// Returns whether the point is past the middle of what `word` covers on
    /// its line, going to the right or to the left.
    fn past_middle(&mut self, word: Range<usize>, right: bool, x: f32, y: f32) -> bool {
        let (mut left, mut end) = (f32::INFINITY, f32::NEG_INFINITY);
        self.rects_in(word, (y, y), &mut |rect| {
            left = left.min(rect.x0);
            end = end.max(rect.x1);
        });
        let middle = (left + end) * 0.5;
        if right { x >= middle } else { x <= middle }
    }

    /// Returns the end of the text on the line of `byte` that reads the same
    /// way as the text the end at `byte` holds.
    fn run_end(&mut self, byte: usize, last: bool) -> usize {
        let row = self.caret_at(byte, last).y0;
        let mut end = byte;
        let mut rtl = self.cluster_beside(byte, !last).map(|beside| beside.rtl);
        while let Some(next) = self.cluster_beside(end, last)
            && *rtl.get_or_insert(next.rtl) == next.rtl
            && self.caret_at(next.far, last).y0 == row
        {
            end = next.far;
        }
        end
    }

    /// Returns how the end runs ahead of a finger at the point, at `far` of
    /// the word from `near` to there, in text that reads to the left when
    /// `rtl` is set. When `far` lies on
    /// another line or in text of the other direction, the end stays there
    /// until the finger comes back a little.
    fn ahead(&mut self, [near, far]: [usize; 2], last: bool, rtl: bool, x: f32, y: f32) -> Ahead {
        let row = self.caret_at(far, last);
        let out = if last == rtl { -1.0 } else { 1.0 };
        let edge = self
            .cluster_beside(far, !last)
            .filter(|beside| beside.rtl == rtl && (row.y0..=row.y1).contains(&y))
            .map(|beside| if out > 0.0 { beside.right } else { beside.left });
        let row = self.caret_at(near, !last);
        let begin = self
            .cluster_beside(near, last)
            .filter(|beside| beside.rtl == rtl && (row.y0..=row.y1).contains(&y))
            .map(|beside| if out > 0.0 { beside.left } else { beside.right });
        Ahead {
            far,
            edge: edge.unwrap_or(x),
            begin: begin.unwrap_or(f32::NEG_INFINITY * out),
            slack: if edge.is_some() { 0.0 } else { NEAR },
            out,
            by: edge.map_or(0.0, |edge| lead_to(edge, x, out)),
        }
    }
}

/// Looks for the word under the point, or for the nearer one when the point
/// lies between two, and returns whether there is any. `take` takes the word at
/// a point and returns what it covers and whether it is blank. The last word it
/// took is the one that was found.
pub(crate) fn find_word(
    x: f32,
    y: f32,
    mut take: impl FnMut(f32, f32) -> (Vec<Rect>, bool),
) -> bool {
    let (rects, blank) = take(x, y);
    let near = |rect: &Rect| {
        (rect.x0 - NEAR..=rect.x1 + NEAR).contains(&x)
            && (rect.y0 - NEAR..=rect.y1 + NEAR).contains(&y)
    };
    let Some(rect) = rects.into_iter().find(near) else {
        return false;
    };
    if blank {
        let mut sides = [rect.x0 - 1.0, rect.x1 + 1.0];
        if x - rect.x0 > rect.x1 - x {
            sides.reverse();
        }
        for side in sides {
            if !take(side, (rect.y0 + rect.y1) * 0.5).1 {
                break;
            }
        }
    }
    true
}

/// Returns the character of `layout` after `at`, or before it.
pub(crate) fn beside_in<B: Brush>(
    layout: &parley::Layout<B>,
    at: usize,
    after: bool,
) -> Option<Beside> {
    let cluster = Cluster::from_byte_index(layout, if after { at } else { at.checked_sub(1)? })?;
    let range = cluster.text_range();
    let left = cluster.visual_offset().unwrap_or_default();
    Some(Beside {
        far: if after { range.end } else { range.start },
        rtl: cluster.is_rtl(),
        left,
        right: left + cluster.advance(),
    })
}

/// Returns the end of the word of `layout` that `at` is inside of, or `at` when
/// it lies between two. The text is `len` bytes long.
pub(crate) fn word_end_in<B: Brush>(
    layout: &parley::Layout<B>,
    at: usize,
    len: usize,
    last: bool,
) -> usize {
    if at == 0 || at >= len {
        return at;
    }
    let Some(cluster) =
        Cluster::from_byte_index(layout, at).filter(|cluster| !cluster.is_word_boundary())
    else {
        return at;
    };
    if last {
        cluster
            .next_logical_word()
            .map_or(len, |next| next.text_range().start)
    } else {
        cluster
            .previous_logical_word()
            .map_or(0, |previous| previous.text_range().start)
    }
}

impl Editor {
    /// Selects the word under the point, or the nearer one when the point lies
    /// between two, and returns whether there was any. Beside the text it
    /// moves the caret to the point instead. With `whole` it takes all of the
    /// text for one word.
    pub(crate) fn select_word_under(&self, x: f32, y: f32, whole: bool) -> bool {
        let found = find_word(x, y, |x, y| {
            self.select_word_at_point(x, y);
            let text = self.selected_text();
            (
                self.selection_geometry(),
                text.is_some_and(|text| text.trim().is_empty()),
            )
        });
        if !found {
            self.move_to_point(x, y);
            return false;
        }
        if whole {
            self.caret_move(|session| {
                let ends = [START, session.document_end()];
                session.selection = Selection {
                    anchor: ends[0],
                    focus: ends[1],
                    base: Base::Word(ends),
                    h_pos: None,
                };
            });
        }
        true
    }

    /// Returns the caret rectangle at both ends of the selection in text
    /// order, each with whether the text it holds there reads to the left.
    pub(crate) fn selection_ends(&self) -> [(Rect, bool); 2] {
        self.session(|session| {
            let range = session.selection_range();
            if range.is_empty() {
                let caret = (session.box_at(session.selection.focus), false);
                return [caret, caret];
            }
            [false, true].map(|last| {
                let byte = if last { range.end } else { range.start };
                let anchor = session.anchor_at(byte, last);
                let rtl = session.reads_left(byte, last);
                (session.box_at(anchor), rtl)
            })
        })
    }

    /// Returns the rectangle of the caret that a drag moves.
    pub(crate) fn focus_box(&self) -> Rect {
        self.session(|session| session.box_at(session.selection.focus))
    }

    /// Lets the next drag move the last end of the selection, or the first.
    pub(crate) fn hold_end(&self, last: bool) {
        self.caret_move(|session| {
            let range = session.selection_range();
            session.select_between(range, last);
        });
    }

    /// Moves the end that [`hold_end`](Self::hold_end) chose to the point, as
    /// [`Laid::follow`] says.
    pub(crate) fn drag_end(&self, x: f32, y: f32, mut lead: Lead) -> Lead {
        self.caret_move(|session| {
            let range = session.selection_range();
            let at = session.table.global(session.selection.focus);
            let last = at == range.end;
            let other = if last { range.start } else { range.end };
            let held = Held {
                at,
                last,
                enters: false,
                other: Some(other),
            };
            if let Some(byte) = session.follow(held, x, y, &mut lead) {
                session.select_between(byte.min(other)..byte.max(other), last);
            }
        });
        lead
    }
}

impl Session<'_> {
    fn box_at(&mut self, anchor: Anchor) -> Rect {
        let (area, y) = self.caret_box(anchor, 0.0);
        Rect::new(area.x0, area.y0 + y, area.x1, area.y1 + y)
    }

    fn select_between(&mut self, range: Range<usize>, last: bool) {
        let (start, end) = (
            self.anchor_at(range.start, false),
            self.anchor_at(range.end, true),
        );
        let (anchor, focus) = if last { (start, end) } else { (end, start) };
        self.selection = Selection {
            anchor,
            focus,
            base: Base::Cluster,
            h_pos: None,
        };
    }
}

impl Laid for Session<'_> {
    fn byte_at(&mut self, x: f32, y: f32) -> usize {
        let anchor = self.point_anchor(x, y);
        self.table.global(anchor)
    }

    fn caret_at(&mut self, byte: usize, last: bool) -> Rect {
        self.box_at(self.anchor_at(byte, last))
    }

    fn cluster_beside(&mut self, byte: usize, after: bool) -> Option<Beside> {
        let (paragraph, index) = self.table.locate(byte);
        let start = byte - index;
        let len = self.table.paragraphs[paragraph].len;
        let line_break = |far| Beside {
            far,
            rtl: false,
            left: 0.0,
            right: 0.0,
        };
        if after && index >= len {
            return (paragraph + 1 < self.table.paragraphs.len()).then(|| line_break(byte + 1));
        }
        if !after && index == 0 {
            return (paragraph > 0).then(|| line_break(byte - 1));
        }
        self.with_layout(paragraph, |layout| beside_in(&layout.layout, index, after))
            .map(|beside| Beside {
                far: start + beside.far,
                ..beside
            })
    }

    fn word_at(&mut self, x: f32, y: f32) -> Range<usize> {
        let (start, end) = self.word_at_point(x, y);
        self.table.global(start)..self.table.global(end)
    }

    /// Masked text is one word.
    fn word_end(&mut self, byte: usize, last: bool) -> usize {
        if self.secret.is_some() {
            return if last { self.buffer.byte_len() } else { 0 };
        }
        let (paragraph, index) = self.table.locate(byte);
        let len = self.table.paragraphs[paragraph].len;
        self.with_layout(paragraph, |layout| {
            byte - index + word_end_in(&layout.layout, index, len, last)
        })
    }

    fn rtl_at(&mut self, x: f32, y: f32) -> bool {
        let (paragraph, offset) = self.paragraph_at_y(y);
        self.with_layout(paragraph, |layout| {
            Cluster::from_point(&layout.layout, x, y - offset)
                .is_some_and(|(cluster, _)| cluster.is_rtl())
        })
    }

    fn rects_in(&mut self, range: Range<usize>, rows: (f32, f32), emit: &mut dyn FnMut(Rect)) {
        self.range_rects(range, rows, emit);
    }
}
