use std::any::Any;
use std::fmt;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::Corners;
use smudge_core::paint::{External, PaintOp};
use smudge_core::reactive::Owner;
use smudge_core::widget::{PaintCx, Panel, Widget};

use super::{BRIDGES, Bridge, Bridges, END_VIEW, Run, VIEW};
use crate::encode::Source;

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
        let scope = Owner::app_scope();
        debug_assert!(
            scope.is_some(),
            "view() ran where no application is current"
        );
        let Some((owner, _)) = scope.filter(|_| self.is_held()) else {
            return HostedView {
                source: Rc::new(Source::new(0)),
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
        });
        bridges.ask(VIEW, self.handler, number, name, &[]);
        HostedView { source }
    }
}

impl Bridges {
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
}

impl Widget for HostedSlot {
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
        let source: Rc<dyn Any> = self.source.clone();
        let content = External::new(self.source.number.get() as u64, 0, None, Some(source));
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

/// Shows `view` over the content box of an element, whose size the layout
/// gives.
///
/// The view takes its place in the order of the app: what the app draws after
/// it, such as a menu or a dialog, lies above it, and a scroll area cuts it at
/// its edges. Android's canvas has limits, though. While the element or
/// something around it is faded, and where it has rounded corners or lies in an
/// area that cuts round corners, the view does not show, and the element shows
/// its background. A debug build says so in the log once.
///
/// A view shows in one place. When several elements have the same one, the first
/// that can show it does.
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
    Element::new(HostedSlot {
        source: Rc::clone(&view.source),
    })
}

#[cfg(test)]
#[path = "hosted_tests.rs"]
mod tests;
