use std::rc::Rc;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{EdgeValues, Edges, Length};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};

use super::Zone;
use crate::signal;

/// The fraction of a group's shorter span its edge bands reach.
const BAND_FRACTION: f32 = 0.2;
/// The smallest reach of an edge band, in logical pixels.
const BAND_FLOOR: f32 = 24.0;
/// The largest share of the shorter span an edge band takes, so the floor
/// never lets the bands of opposite sides meet over the middle of a small
/// group.
const BAND_CAP: f32 = 0.45;

/// The group and the start of the panel below its tab strip. Both hit
/// testing and the preview use the panel boundary, including any extra space
/// reserved by the strip's style.
pub(super) struct Frame {
    /// The content box of the group, from the corner of the group.
    bounds: RwSignal<Rect>,
    /// The top of the group, as its layout handler hears it.
    pub(super) top: RwSignal<f32>,
    /// The first row of panel content, as its layout handler hears it.
    pub(super) panel_top: RwSignal<f32>,
}

impl Frame {
    /// Creates an empty frame until the first layout pass.
    pub(super) fn new() -> Self {
        Self {
            bounds: signal(Rect::default()),
            top: signal(0.0),
            panel_top: signal(0.0),
        }
    }

    fn geometry(&self) -> (Size, f32) {
        let bounds = self.bounds.get();
        let below = self.panel_top.get() - self.top.get() - bounds.y0;
        let strip = below.clamp(0.0, bounds.height().max(0.0));
        (bounds.size(), strip)
    }
}

/// A panel that reports its laid-out content to the drop zones before paint.
pub(super) struct GroupFrame {
    /// Shared geometry for this group.
    pub(super) frame: Rc<Frame>,
}

impl Widget for GroupFrame {
    fn laid_out(&mut self, rect: Rect, content: Rect) {
        let content = content.translated(Point {
            x: -rect.x0,
            y: -rect.y0,
        });
        if self.frame.bounds.read(|current| *current != content) {
            self.frame.bounds.set(content);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Returns the zone a pointer at `at`, measured from the top left of the
/// group's content area, drops a panel into.
///
/// The tab strip never splits: a pointer over it always lands in the center
/// zone, where the panel joins the group. Below it, the middle third of
/// each side's edge band picks that side, and the rest is the center.
pub(super) fn zone_of(frame: &Frame, at: Point) -> Zone {
    let (size, strip) = frame.geometry();
    let below = Point {
        x: at.x,
        y: at.y - strip,
    };
    if below.y < 0.0 {
        return Zone::Center;
    }
    zone_at(
        Size {
            width: size.width,
            height: (size.height - strip).max(0.0),
        },
        below,
    )
}

fn zone_at(size: Size, at: Point) -> Zone {
    let span = size.width.min(size.height);
    let band = (BAND_FRACTION * span).max(BAND_FLOOR).min(BAND_CAP * span);
    let third_x = size.width / 3.0;
    let third_y = size.height / 3.0;
    let middle_x = at.x >= third_x && at.x <= size.width - third_x;
    let middle_y = at.y >= third_y && at.y <= size.height - third_y;
    if at.y < band && middle_x {
        Zone::Top
    } else if at.y > size.height - band && middle_x {
        Zone::Bottom
    } else if at.x < band && middle_y {
        Zone::Left
    } else if at.x > size.width - band && middle_y {
        Zone::Right
    } else {
        Zone::Center
    }
}

/// Builds the translucent rectangle a group draws while a dragged panel
/// would land in one of its zones.
///
/// The rectangle hangs out of flow, so showing it moves nothing, and only
/// the group whose frame the dock's shared hover names shows it. It draws
/// under the drag preview. Each rectangle spans the pane the zone names,
/// below the strip the group that lands there draws, so it never covers a
/// tab strip: tabs stay reachable for drops while it shows. None shows
/// while the pointer is over a tab strip either, because the strip is the
/// surface its tabs own, and a release over it joins the group the strip
/// names wherever the pointer left the pane.
pub(super) fn highlight(zone: RwSignal<Option<(Rc<Frame>, Zone)>>, frame: Rc<Frame>) -> AnyElement {
    let hidden = {
        let zone = zone.clone();
        let frame = Rc::clone(&frame);
        move || {
            !zone
                .get()
                .is_some_and(|(shown, _)| Rc::ptr_eq(&shown, &frame))
        }
    };
    let inset = {
        let frame = Rc::clone(&frame);
        move || {
            let (size, strip) = frame.geometry();
            let zone = zone
                .get()
                .filter(|(shown, _)| Rc::ptr_eq(shown, &frame))
                .map(|(_, zone)| zone);
            rect(size, strip, zone.unwrap_or(Zone::Center))
        }
    };
    panel()
        .absolute()
        .inset(inset)
        .style_name("dock-drop-zone")
        .hidden(hidden)
        .into_any()
}

fn rect(size: Size, strip: f32, zone: Zone) -> EdgeValues<Length> {
    let (top, right, bottom, left) = match zone {
        Zone::Center => (strip, 0.0, 0.0, 0.0),
        Zone::Left => (strip, size.width / 2.0, 0.0, 0.0),
        Zone::Right => (strip, 0.0, 0.0, size.width / 2.0),
        Zone::Start | Zone::End => {
            let half = Length::px(size.width / 2.0);
            let zero = Length::px(0.0);
            let (start, end) = if zone == Zone::Start {
                (zero, half)
            } else {
                (half, zero)
            };
            return EdgeValues::Logical {
                top: Length::px(strip),
                bottom: zero,
                start,
                end,
            };
        }
        Zone::Top => (strip, 0.0, size.height / 2.0, 0.0),
        Zone::Bottom => (size.height / 2.0 + strip, 0.0, 0.0, 0.0),
    };
    Edges {
        top: Length::px(top),
        right: Length::px(right),
        bottom: Length::px(bottom),
        left: Length::px(left),
    }
    .into()
}
