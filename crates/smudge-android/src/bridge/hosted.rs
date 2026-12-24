use std::any::Any;
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::element::Element;
use smudge_core::geometry::{Corners, Rect, Size};
use smudge_core::paint::{External, PaintOp};
use smudge_core::reactive::{Owner, RwSignal, WeakOwner, prelude::*};
use smudge_core::semantics::{Role, Semantics};
use smudge_core::style::{Length, WritingDirection};
use smudge_core::tree::{Dirty, WidgetId};
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Panel, Widget};

use super::{BRIDGES, Bridge, Bridges, END_VIEW, MEASURE, Run, VIEW};
use crate::encode::{Place, Source};

/// How many widths a view keeps its height for. Few of them show at once, but a
/// width that is animated brings a new one with every frame.
const WIDTHS: usize = 8;

/// A view that a Java handler makes, such as a map or a web page. It shows
/// where [`hosted_view`] places it.
///
/// Every clone stands for the same view. The view lives until the last clone is
/// dropped or the scope that called [`Bridge::view`] is gone, whichever comes
/// first. After that, an element with it shows nothing.
///
/// - `onCreateView` of the handler makes the view when it is about to show for
///   the first time.
/// - An element that goes away takes the view off the window and keeps it, so it
///   shows the same content in the next one.
/// - A turn of the phone changes only its size.
/// - When the activity goes, `onDestroyView` gets the view, and the next activity
///   gets a new one from `onCreateView`.
#[derive(Clone)]
pub struct HostedView {
    source: Rc<Source>,
    /// How high the view wants to be at each width that an element asked for,
    /// both in pixels, the latest answer last.
    heights: RwSignal<Vec<[i32; 2]>>,
}

impl HostedView {
    /// Hides the view as long as the app draws something over it, such as a
    /// dialog, a menu or a toast, and shows it again after that. This is for an
    /// ad, because nothing may lie over one while it counts as seen.
    ///
    /// All that paints on a visible part of the view covers it, also when it is
    /// almost transparent. A shadow does not, and neither does a line of up to 4
    /// logical pixels, such as the bar of a scroll area or a thin border.
    ///
    /// The view keeps its place and its state, and the element shows its
    /// background there. As long as it is hidden, neither a finger nor Tab nor a
    /// screen reader gets to it. One that has the keyboard keeps it, as when it
    /// scrolls out of sight. The call counts for every clone.
    ///
    /// ```no_run
    /// use smudge_android::bridge::{HostedView, bridge};
    ///
    /// fn banner() -> HostedView {
    ///     bridge("com.example.Ads").view("banner").hide_when_covered()
    /// }
    /// ```
    #[must_use = "the view hides through every clone, and this is one of them"]
    pub fn hide_when_covered(self) -> HostedView {
        self.source.yields.set(true);
        self
    }
}

impl fmt::Debug for HostedView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HostedView")
    }
}

/// A view that Java knows.
pub(super) struct Held {
    handler: i32,
    number: i32,
    owner: WeakOwner,
    heights: RwSignal<Vec<[i32; 2]>>,
    /// The element that [`HostedSlot::of`] found last. Every picture asks for
    /// it, and a search goes through the whole app.
    slot: Cell<Option<WidgetId>>,
}

impl Source {
    /// Lets the view go. The thread may be ending, and then nobody hears it.
    fn end(&self) {
        let number = self.number.replace(0);
        if number != 0 {
            _ = BRIDGES.try_with(|bridges| bridges.end_view(number));
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.end();
    }
}

impl Bridge {
    /// Names a view that the handler makes with `onCreateView`, which gets
    /// `name`. It shows once [`hosted_view`] places it.
    ///
    /// Two calls are two views, also with one name. To tell a view something
    /// later, call the handler with its name.
    ///
    /// A bridge from an earlier run of the app returns a view that never shows.
    ///
    /// # Panics
    ///
    /// Debug builds panic outside an application, because no scope could ever
    /// end the view. Release builds return one that never shows.
    pub fn view(&self, name: &str) -> HostedView {
        let bridges = &self.bridges;
        let heights = RwSignal::new(Vec::new());
        let scope = Owner::app_scope();
        debug_assert!(
            scope.is_some(),
            "view() ran where no application is current"
        );
        let Some((owner, _)) = scope.filter(|_| self.is_held()) else {
            return HostedView {
                source: Rc::new(Source::new(0)),
                heights,
            };
        };
        let number = bridges.next();
        let source = Rc::new(Source::new(number));
        let shown = Rc::downgrade(&source);
        owner.with(|| {
            Owner::on_cleanup(move || {
                if let Some(source) = shown.upgrade() {
                    source.end();
                }
            });
        });
        bridges.views.borrow_mut().push(Held {
            handler: self.handler,
            number,
            owner: owner.downgrade(),
            heights: heights.clone(),
            slot: Cell::new(None),
        });
        bridges.ask(VIEW, self.handler, number, name, &[]);
        HostedView { source, heights }
    }
}

impl Bridges {
    /// Returns whether the app has any view.
    pub(crate) fn has_views(&self) -> bool {
        !self.views.borrow().is_empty()
    }

    /// Notes how high a view wants to be at a width.
    pub(crate) fn view_height(&self, number: i32, width: i32, pixels: i32) {
        let views = self.views.borrow();
        let view = views.iter().find(|view| view.number == number);
        let found = view.map(|view| (view.owner.clone(), view.heights.clone()));
        drop(views);
        let said = [width, pixels.max(0)];
        if let Some((owner, heights)) = found
            && heights.read(|heights| heights.last() != Some(&said))
        {
            let note = |heights: &mut Vec<[i32; 2]>| {
                heights.retain(|[other, _]| *other != width);
                if heights.len() == WIDTHS {
                    heights.remove(0);
                }
                heights.push(said);
            };
            owner.with(|| heights.update(note));
        }
    }

    /// Tells Java to let a view go, unless the app ends, which says it for all.
    fn end_view(&self, number: i32) {
        let mut views = self.views.borrow_mut();
        let place = views.iter().position(|view| view.number == number);
        let view = place.map(|place| views.swap_remove(place));
        drop(views);
        if let Some(view) = view.filter(|_| self.run.get() == Run::Open) {
            self.ask(END_VIEW, view.handler, view.number, "", &[]);
        }
    }
}

/// The widget that [`hosted_view`] builds.
pub struct HostedSlot {
    source: Rc<Source>,
    heights: Vec<[i32; 2]>,
    /// The last height that the view said, in pixels. It stays until the view
    /// has said one for a new width.
    height: i32,
    scale: f32,
    /// The width that the view was last asked about.
    asked: Cell<i32>,
    /// Its number among the elements of the view.
    place: u32,
}

/// The key of the binding of the heights.
struct Heights;

impl HostedSlot {
    /// The whole pixels in a width of the layout. The place of the view can be
    /// one wider, because its edges go to the nearest pixel.
    fn pixels(&self, width: f32) -> i32 {
        (width * self.scale + 0.01) as i32
    }

    /// The height that the view said for a width of the layout. That is up to a
    /// logical pixel off the width that is painted and asked about, because the
    /// layout rounds in between.
    fn known(&self, width: f32) -> Option<i32> {
        let pixels = self.pixels(width);
        let heights = self.heights.iter().rev();
        heights
            .filter(|[other, _]| (other - pixels).abs() as f32 <= self.scale)
            .min_by_key(|[other, _]| *other != self.asked.get())
            .map(|[_, height]| *height)
    }

    /// Asks the view how high it is at a width in pixels, once for each new
    /// one. Zero means that the layout knows the height.
    fn ask(&self, width: i32) {
        let number = self.source.number.get();
        if self.asked.replace(width) != width && width != 0 && number != 0 {
            BRIDGES.with(|bridges| bridges.ask(MEASURE, width, number, "", &[]));
        }
    }

    /// The number of its view, or zero when that is gone.
    pub(crate) fn number(&self) -> i32 {
        self.source.number.get()
    }

    /// Whether the view showed last in this element and not in another one.
    pub(crate) fn has_view(&self) -> bool {
        self.source.shown.get() == self.place
    }

    /// The slot of the view with this number, unless something hides it from the
    /// keyboard and from a screen reader. Of several it is the one that has the
    /// view, or else the first.
    pub(crate) fn of(app: &App, number: i32) -> Option<WidgetId> {
        let is = |slot: &HostedSlot| slot.number() == number;
        let has = |slot: &HostedSlot| is(slot) && slot.has_view();
        BRIDGES.with(|bridges| {
            let views = bridges.views.borrow();
            let view = views.iter().find(|view| view.number == number);
            let slot = view
                .and_then(|view| view.slot.get())
                .filter(|id| app.is_projected(*id) && app.read_widget(*id, has) == Some(true))
                .or_else(|| app.find_widget(has))
                .or_else(|| app.find_widget(is));
            if let Some(view) = view {
                view.slot.set(slot);
            }
            slot
        })
    }

    /// Whether a screen reader reaches the view with this number, which a
    /// picture draws. It does not reach one behind a dialog, or one that only
    /// has the row of pixels left that its edge shares with what shows.
    pub(crate) fn is_reached(app: &App, number: i32) -> bool {
        let slot = HostedSlot::of(app, number);
        slot.is_some_and(|slot| {
            app.visible_bounds(slot).is_some()
                && app.read_widget(slot, HostedSlot::has_view) == Some(true)
        })
    }
}

impl Widget for HostedSlot {
    /// A node of its own, which holds the view for a screen reader.
    fn semantics(&self) -> Option<Semantics> {
        Some(Semantics::new(Role::Group))
    }

    /// Takes the width on offer and the height that the view wants there. That
    /// goes up to a whole logical pixel, because the layout rounds and would cut
    /// a part of the last row off.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let offered = match input.available_width {
            AvailableSpace::Definite(width) => width,
            _ => 0.0,
        };
        let width = input.known_width.unwrap_or(offered);
        self.scale = input.scale;
        self.height = self.known(width).unwrap_or(self.height);
        let height = (self.height as f32 / input.scale).ceil();
        Some(Size {
            width,
            height: input.known_height.unwrap_or(height),
        })
    }

    /// Asks an element that has no height yet, because it is not painted where
    /// a container that cuts is only as high as its content.
    fn laid_out(&mut self, _: Rect, content: Rect) {
        if content.height() == 0.0 {
            self.ask(self.pixels(content.width()));
        }
    }

    /// Paints the view over the content box, above the background and the
    /// border.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
        let radius = cx.corner_radii();
        let left = cx.content.x0 - cx.rect.x0;
        let top = cx.content.y0 - cx.rect.y0;
        let right = cx.rect.x1 - cx.content.x1;
        let bottom = cx.rect.y1 - cx.content.y1;
        let inner = |radius: f32, a: f32, b: f32| (radius - a.max(b)).max(0.0);
        let number = self.source.number.get();
        let width = match cx.style.layout.height {
            Length::Auto => self.pixels(cx.content.width()),
            _ => 0,
        };
        self.ask(width);
        let place: Rc<dyn Any> = Rc::new(Place {
            source: Rc::clone(&self.source),
            width,
            mirrored: cx.writing_direction == WritingDirection::RightToLeft,
            slot: self.place,
        });
        let content = External::new(number as u64, 0, None, Some(place));
        out.push(PaintOp::External {
            rect: cx.content,
            radius: Corners {
                top_left: inner(radius.top_left, left, top),
                top_right: inner(radius.top_right, right, top),
                bottom_right: inner(radius.bottom_right, right, bottom),
                bottom_left: inner(radius.bottom_left, left, bottom),
            },
            id: cx.register_external(Rc::new(content)),
        });
    }
}

/// Shows `view` over the content box of an element.
///
/// The layout gives the width, so set one or let a container stretch the
/// element. Without a height the view says how high it is at that width, and
/// says it again whenever it changes, as an ad does once it has loaded. What
/// follows moves then. A `min_height` keeps room for the view from the start.
/// The layout needs that height, so the handler makes such a view as soon as the
/// element is in the layout, also out of sight.
///
/// The view takes its place in the order of the app: what the app draws after
/// it, such as a menu or a dialog, lies above it, and a scroll area cuts it at
/// its edges. Android's canvas has limits, though. While the element or
/// something around it is faded, and where it has rounded corners or lies in an
/// area that cuts round corners, the view does not show, and the element shows
/// its background. A debug build says so in the log once.
///
/// A view that nothing may lie over, such as an ad, hides below what covers it
/// with [`HostedView::hide_when_covered`].
///
/// The view gets the writing direction of the element, so in a mirrored part of
/// the app it is mirrored too, whatever the language of the system is.
///
/// A view shows in one place. When several elements have the same one, the first
/// that can show it does.
///
/// A person who uses the keyboard or a screen reader meets the view at its place
/// in the app. Tab goes into it, through what takes the focus there, and on to
/// what follows in the app. The arrow keys stay in the view. One that has the
/// keyboard keeps it out of sight, as an element of the app does.
///
/// The element itself hears no pointer. A tap where the view does not show goes
/// to what is around it, so that is where a handler for one belongs.
///
/// ```no_run
/// use smudge_android::bridge::{bridge, hosted_view};
/// use smudge_core::element::IntoElement;
/// use smudge_core::style::{pct, px};
///
/// fn map() -> impl IntoElement {
///     let map = bridge("com.example.Maps").view("city");
///     hosted_view(&map).width(pct(100.0)).height(px(240.0))
/// }
/// ```
#[track_caller]
pub fn hosted_view(view: &HostedView) -> Element<HostedSlot> {
    let heights = view.heights.clone();
    let place = view.source.slots.get() + 1;
    view.source.slots.set(place);
    Element::new(HostedSlot {
        source: Rc::clone(&view.source),
        heights: Vec::new(),
        height: 0,
        scale: 0.0,
        asked: Cell::new(0),
        place,
    })
    .focusable()
    .responds_at(|_| false)
    .bind(
        Heights,
        move || heights.get(),
        |slot, heights| {
            slot.heights = heights;
            Dirty::Layout
        },
    )
}

#[cfg(test)]
#[path = "hosted_tests.rs"]
mod tests;
