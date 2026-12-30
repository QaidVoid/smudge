use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use smudge_core::element::{
    AnyElement, Element, FocusTarget, IntoElement, KeepAlive, Slot, Value, for_each,
};
use smudge_core::geometry::{Point, Rect};
use smudge_core::hot;
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{Direction, Length, WritingDirection, pct, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;

use super::{Branch, DockLayout, DockNode, GroupPath, Zone, floating, keyboard, zone};
use crate::{SplitExt, signal, split};

type CloseHandler = Box<dyn FnMut(&str) -> bool>;
type EmptyBuilder = Box<dyn Fn() -> AnyElement>;

/// What one dock's tabs drag around: the dock that started the drag, which
/// only its own groups accept, and the panel key the drag carries.
pub(super) type Payload = (Rc<State>, String);

/// A panel's title, close policy and content builder for a [`dock`].
///
/// The dock calls its panel factory and this content builder once while the
/// key remains in the layout, including while inactive or moved. Closing a
/// panel disposes its content. Opening the key again builds a fresh panel.
///
/// ```
/// use smudge_text::label;
/// use smudge_widgets::dock::DockPanel;
///
/// let files = DockPanel::new("Files", || label("Project files")).closable(false);
/// ```
pub struct DockPanel {
    title: String,
    closable: bool,
    content: Box<dyn FnOnce() -> AnyElement>,
}

impl DockPanel {
    /// Creates a closable panel named `title` with content built on mounting.
    pub fn new<E: IntoElement>(
        title: impl Into<String>,
        content: impl FnOnce() -> E + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            closable: true,
            content: Box::new(move || content().into_any()),
        }
    }

    /// Sets whether the panel offers a close button. The application can
    /// still remove a nonclosable panel by editing its layout directly.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }
}

struct Options {
    close: RefCell<Option<CloseHandler>>,
    empty: RefCell<EmptyBuilder>,
}

struct PanelInfo {
    title: String,
    closable: bool,
}

#[derive(Clone, Default)]
pub(super) struct PanelFocus {
    pub(super) tab: FocusTarget,
    pub(super) content: FocusTarget,
}

pub(super) struct State {
    pub(super) layout: RwSignal<DockLayout>,
    pub(super) direction: RwSignal<WritingDirection>,
    zone: RwSignal<Option<(Rc<zone::Frame>, Zone)>>,
    hover: RefCell<Option<Point>>,
    factory: Rc<dyn Fn(&str) -> DockPanel>,
    info: RwSignal<HashMap<String, PanelInfo>>,
    options: Rc<Options>,
    focus: Rc<RefCell<HashMap<String, PanelFocus>>>,
    announcer: Announcer,
}

impl State {
    pub(super) fn title(&self, key: &str) -> String {
        self.info.with(|info| {
            info.get(key)
                .map_or_else(|| key.to_owned(), |panel| panel.title.clone())
        })
    }

    pub(super) fn closable(&self, key: &str) -> bool {
        self.info
            .with(|info| info.get(key).is_some_and(|panel| panel.closable))
    }

    pub(super) fn floating_rect(&self, key: &str) -> Option<Rect> {
        self.layout.with(|layout| layout.floating_rect(key))
    }

    pub(super) fn set_floating_rect(&self, key: &str, rect: Rect) -> bool {
        self.layout
            .read(|layout| layout.floating_rect(key).is_some_and(|old| old != rect))
            && self
                .layout
                .update(|layout| layout.move_floating(key, rect))
                .is_ok()
    }

    pub(super) fn float(&self, key: &str, at: Point) {
        if !self
            .layout
            .read(|layout| layout.contains(key) && layout.floating_rect(key).is_none())
        {
            return;
        }
        let rect = Rect::new(at.x - 18.0, at.y - 24.0, at.x + 262.0, at.y + 156.0);
        if self.layout.update(|layout| layout.float(key, rect)).is_ok() {
            self.announce(WidgetText::DOCK_FLOATED.with(&[("panel", &self.title(key))]));
            self.focus_for(key).tab.request_focus(None);
        }
    }

    pub(super) fn selected(&self, path: &[Branch], key: &str) -> bool {
        self.layout.with(|layout| {
            matches!(node_at(layout, path), Some(DockNode::Group { active, .. }) if active == key)
        })
    }

    pub(super) fn in_group(&self, path: &[Branch], key: &str) -> bool {
        self.layout.read(|layout| {
            matches!(
                node_at(layout, path),
                Some(DockNode::Group { panels, .. }) if panels.iter().any(|panel| panel == key)
            )
        })
    }

    pub(super) fn clear_zone(&self) {
        *self.hover.borrow_mut() = None;
        if self.zone.read(Option::is_some) {
            self.zone.set(None);
        }
    }

    /// Hides the zone rectangle `frame` shows, leaving the hover position
    /// the group still tracks, so the next delivery can show one again.
    pub(super) fn hide_zone(&self, frame: &Rc<zone::Frame>) {
        let shown = self
            .zone
            .read(|current| matches!(current, Some((shown, _)) if Rc::ptr_eq(shown, frame)));
        if shown {
            self.zone.set(None);
        }
    }

    pub(super) fn show_zone(&self, frame: &Rc<zone::Frame>, zone: Zone) {
        let unchanged = self.zone.read(|current| {
            matches!(current, Some((shown, shown_zone))
                if Rc::ptr_eq(shown, frame) && *shown_zone == zone)
        });
        if !unchanged {
            self.zone.set(Some((Rc::clone(frame), zone)));
        }
    }

    pub(super) fn activate(&self, key: &str) {
        let wanted = self.layout.read(|layout| {
            layout.contains(key)
                && layout.floating_rect(key).is_none()
                && !is_active(layout.root(), key)
        });
        if wanted {
            self.layout.update(|layout| {
                let _ = layout.activate(key);
            });
        }
    }

    pub(super) fn focus_for(&self, key: &str) -> PanelFocus {
        let mut focus = self.focus.borrow_mut();
        if let Some(targets) = focus.get(key) {
            return targets.clone();
        }
        let targets = PanelFocus::default();
        focus.insert(key.to_owned(), targets.clone());
        targets
    }

    pub(super) fn move_panel(&self, key: &str, path: &[Branch], zone: Zone) {
        if path.is_empty() && self.layout.read(|layout| layout.root().is_none()) {
            if self
                .layout
                .read(|layout| layout.floating_rect(key).is_some())
                && self
                    .layout
                    .update(|layout| layout.move_panel(key, path, zone))
                    .is_ok()
            {
                self.announce(WidgetText::DOCK_DOCKED.with(&[("panel", &self.title(key))]));
                self.focus_for(key).tab.request_focus(None);
            }
            return;
        }
        let destination = self.layout.read(|layout| {
            let Some(DockNode::Group { panels, active }) = node_at(layout, path) else {
                return None;
            };
            if !layout.contains(key) {
                return None;
            }
            if panels.iter().any(|panel| panel == key)
                && (panels.len() == 1 || zone == Zone::Center)
            {
                return None;
            }
            let neighbor = if zone != Zone::Center && active == key {
                after_removal(panels, key)?
            } else {
                active
            };
            Some(self.title(neighbor))
        });
        let Some(destination) = destination else {
            return;
        };
        if self
            .layout
            .update(|layout| layout.move_panel(key, path, zone))
            .is_err()
        {
            return;
        }
        let moved = match zone {
            Zone::Center => WidgetText::DOCK_MOVED_INTO,
            Zone::Left => WidgetText::DOCK_MOVED_LEFT,
            Zone::Right => WidgetText::DOCK_MOVED_RIGHT,
            Zone::Start => WidgetText::DOCK_MOVED_START,
            Zone::End => WidgetText::DOCK_MOVED_END,
            Zone::Top => WidgetText::DOCK_MOVED_ABOVE,
            Zone::Bottom => WidgetText::DOCK_MOVED_BELOW,
        };
        self.announce(moved.with(&[("panel", &self.title(key)), ("other", &destination)]));
        self.focus_for(key).tab.request_focus(None);
    }

    pub(super) fn reorder(&self, key: &str, from: usize, to: usize, count: usize) {
        if from == to
            || self
                .layout
                .update(|layout| layout.move_tab(key, to))
                .is_err()
        {
            return;
        }
        self.announce(WidgetText::DOCK_REORDERED.with(&[
            ("panel", &self.title(key)),
            ("place", &(to + 1).to_string()),
            ("count", &count.to_string()),
        ]));
        self.focus_for(key).tab.request_focus(None);
    }

    pub(super) fn close(&self, key: &str, refocus: bool) -> bool {
        if !self.closable(key) || !self.layout.read(|layout| layout.contains(key)) {
            return false;
        }
        let allowed = self
            .options
            .close
            .borrow_mut()
            .as_mut()
            .is_none_or(|close| close(key));
        if !allowed {
            return true;
        }
        let next = refocus
            .then(|| {
                self.layout
                    .read(|layout| keyboard::after_close(layout, key))
            })
            .flatten();
        if self.layout.update(|layout| layout.close(key)).is_ok() {
            self.announce(WidgetText::DOCK_CLOSED.with(&[("panel", &self.title(key))]));
            if let Some(next) = next {
                self.focus_for(&next).tab.request_focus(None);
            }
        }
        true
    }

    pub(super) fn announce(&self, message: String) {
        self.announcer.announce(message, Politeness::Polite);
    }

    fn build_panel(self: &Rc<Self>, key: &str) -> AnyElement {
        let definition = (self.factory)(key);
        let title = definition.title.clone();
        self.info.update(|info| {
            info.insert(
                key.to_owned(),
                PanelInfo {
                    title: definition.title,
                    closable: definition.closable,
                },
            );
        });
        let info = self.info.clone();
        let targets = self.focus_for(key);
        let focus = Rc::clone(&self.focus);
        let close_state = Rc::clone(self);
        let close_key = key.to_owned();
        let key = key.to_owned();
        Owner::on_cleanup(move || {
            focus.borrow_mut().remove(&key);
            info.update(|info| {
                info.remove(&key);
            });
        });
        panel()
            .grow(1.0)
            .min_height(px(0.0))
            .min_width(px(0.0))
            .focus_target(&targets.content)
            .on_unhandled_key(move |event| keyboard::close_key(&close_state, &close_key, event))
            .style_name("dock-panel")
            .role(Role::TabPanel)
            .accessible_label(title)
            .style_children(|style, patch| {
                let patch = patch.grow(1.0);
                if style.layout.min_height == Length::Auto {
                    patch.min_height(Length::Px(0.0))
                } else {
                    patch
                }
            })
            .child((definition.content)())
            .into_any()
    }
}

/// A docking workspace, created by [`dock`] and configured with [`DockExt`].
///
/// Give the element a size or put it in a parent that sizes it. Panels fill
/// their group's content area, and split dividers resize the groups.
pub struct Dock {
    options: Rc<Options>,
    direction: RwSignal<WritingDirection>,
}

impl Widget for Dock {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.direction.read(|current| *current != direction) {
            self.direction.set(direction);
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Creates a workspace from an application-owned layout and panel factory.
///
/// Each key is built once while present, even when another tab is active,
/// the panel moves to another group, or the application replaces the layout.
/// The factory and its content builder run under the panel's retained owner.
/// Closing a key disposes its state, and reopening it builds it again.
///
/// A tab press activates it. Left and Right, Home and End navigate the strip
/// as in [`tabs`](crate::tabs), and each strip takes one Tab stop. Close
/// buttons accept pointer and accessibility activation without adding arrow
/// destinations. Within the workspace, F6 and Shift+F6 cycle through the
/// groups, restoring focus inside the active panel or falling back to its tab.
/// From a split divider they enter the first or last group, respectively.
/// Alt+Left and Alt+Right reorder a focused tab. The menu key and Shift+F10
/// open the tab's menu for moving or closing the panel. Ctrl+W closes the
/// focused panel if it can close and no key handler took the shortcut. User
/// moves and closes are announced. The strips scroll sideways and reveal newly
/// active tabs after their geometry has been measured, without moving focus.
/// Divider drags and keys write the layout's split ratios. Each tab drags:
/// a drag along its own strip reorders the tabs, and a release over a group
/// moves the panel there, joining the group or splitting it toward the edge
/// the release lands on, with a translucent rectangle showing where the
/// panel would go. A docked tab released elsewhere inside the window floats.
/// Use the grip to move a floating panel, its edges to resize it, and its tab
/// to dock it again. The tab menu can also float, redock, move or resize it.
/// In move and resize modes the arrow keys change its rectangle, Enter keeps
/// the edit, and Escape reverts it. Leaving the tab ends the mode and keeps
/// the edit. Floating panels do not block the rest of the window.
/// Escape cancels a tab drag, and a release on the panel's own group's center
/// leaves the layout as it was. Direct layout edits do not call
/// [`DockExt::on_close`]. [`DockExt::empty`] supplies the dock's content
/// while there are no docked panels.
///
/// A `dock` has a `dock-strip` for each group. A `dock-tab` contains a
/// `label` and an optional `dock-close`. The tab matches `:selected`,
/// `:hover` and `:focus-visible`, and the close button matches `:hover`.
/// Style retained content with `dock-panel`, drag feedback with
/// `dock-drag-preview` and `dock-drop-zone`, and a floating panel and its
/// handle with `dock-floating` and `dock-grip`. The strip defaults to 36
/// logical pixels tall. Its laid-out height determines where the panel's
/// split targets and highlights start. A drop on the strip itself never
/// splits a group. The floating panel reserves its padding for resize handles.
///
/// # Panics
///
/// Panics if the thread's default stylesheet is being destroyed at shutdown.
///
/// # Examples
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::style::px;
/// use smudge_text::label;
/// use smudge_widgets::dock::{DockExt, DockLayout, DockPanel, dock};
///
/// let mut initial = DockLayout::default();
/// initial.add("editor", &[]).expect("the empty root accepts a panel");
/// let workspace = dock(RwSignal::new(initial), |key| {
///     let key = key.to_owned();
///     DockPanel::new("Editor", move || label(key))
/// })
/// .width(px(640.0))
/// .height(px(480.0))
/// .empty(|| label("Open a file to begin"));
/// ```
#[track_caller]
pub fn dock(
    layout: RwSignal<DockLayout>,
    factory: impl Fn(&str) -> DockPanel + 'static,
) -> Element<Dock> {
    let factory: Rc<dyn Fn(&str) -> DockPanel> = Rc::new(hot::wrap1_ref(factory));
    let options = Rc::new(Options {
        close: RefCell::new(None),
        empty: RefCell::new(Box::new(|| panel().into_any())),
    });
    let direction = signal(WritingDirection::default());
    let mounted_direction = direction.clone();
    let mounted_options = Rc::clone(&options);
    let content = for_each(
        || vec![()],
        |()| (),
        move |()| {
            let state = Rc::new(State {
                layout: layout.clone(),
                direction: mounted_direction.clone(),
                zone: signal(None),
                hover: RefCell::new(None),
                factory: Rc::clone(&factory),
                info: signal(HashMap::new()),
                options: Rc::clone(&mounted_options),
                focus: Rc::new(RefCell::new(HashMap::new())),
                announcer: Announcer::new(),
            });
            let watch = Rc::clone(&state);
            RenderEffect::new(move || {
                watch.layout.with(|_| ());
                watch.clear_zone();
            });
            let build = Rc::clone(&state);
            let store = KeepAlive::new(move |key| build.build_panel(key));
            let keyboard_state = Rc::clone(&state);
            fill(panel())
                .announcer(&state.announcer)
                .on_unhandled_key(move |event| {
                    keyboard::group_key(&keyboard_state, None, None, event)
                })
                .child(position(Vec::new(), Rc::clone(&state), store.clone()))
                .child(floating::mount(state, store))
        },
    );
    Element::new(Dock { options, direction })
        .style_name("dock")
        .default_stylesheet(crate::default_stylesheet())
        .min_width(px(0.0))
        .min_height(px(0.0))
        .child(fill(content))
}

/// Configures panel closing and empty content for a [`dock`].
pub trait DockExt: Sized {
    /// Checks a user close request before removing the panel. Returning
    /// `false` leaves it open, for example while unsaved work is confirmed.
    /// Without a handler, a user close request removes the panel immediately.
    fn on_close(self, handler: impl FnMut(&str) -> bool + 'static) -> Self;

    /// Builds content while no panels are docked. It is unmounted when a
    /// panel opens and built anew the next time the layout becomes empty.
    fn empty<E: IntoElement>(self, build: impl Fn() -> E + 'static) -> Self;
}

struct CloseKey;
struct EmptyKey;

impl DockExt for Element<Dock> {
    fn on_close(self, handler: impl FnMut(&str) -> bool + 'static) -> Self {
        let handler: CloseHandler = Box::new(hot::wrap1_ref_mut(handler));
        self.bind(CloseKey, Value::Static(handler), |dock, handler| {
            *dock.options.close.borrow_mut() = Some(handler);
            Dirty::Clean
        })
    }

    fn empty<E: IntoElement>(self, build: impl Fn() -> E + 'static) -> Self {
        let build = hot::wrap(build);
        let build: EmptyBuilder = Box::new(move || build().into_any());
        self.bind(EmptyKey, Value::Static(build), |dock, build| {
            *dock.options.empty.borrow_mut() = build;
            Dirty::Clean
        })
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Kind {
    Empty,
    Group,
    Row,
    InlineRow,
    Column,
}

fn position(path: GroupPath, state: Rc<State>, store: KeepAlive) -> Element<Slot> {
    let shape_state = Rc::clone(&state);
    let shape_path = path.clone();
    let kind = Memo::new(move || {
        shape_state
            .layout
            .with(|layout| match node_at(layout, &shape_path) {
                Some(DockNode::Group { .. }) => Some(Kind::Group),
                Some(DockNode::Split {
                    direction: Direction::Row,
                    inline_order,
                    ..
                }) => Some(if *inline_order {
                    Kind::InlineRow
                } else {
                    Kind::Row
                }),
                Some(DockNode::Split {
                    direction: Direction::Column,
                    ..
                }) => Some(Kind::Column),
                None if shape_path.is_empty() => Some(Kind::Empty),
                None => None,
            })
    });
    fill(for_each(
        move || kind.get().into_iter().collect(),
        |kind| *kind,
        move |kind| match kind {
            Kind::Empty => empty_group(Rc::clone(&state)),
            Kind::Group => group(path.clone(), Rc::clone(&state), store.clone()),
            Kind::Row | Kind::InlineRow | Kind::Column => split_group(
                path.clone(),
                Rc::clone(&state),
                store.clone(),
                if kind == Kind::Column {
                    Direction::Column
                } else {
                    Direction::Row
                },
                kind == Kind::InlineRow,
            ),
        },
    ))
}

fn empty_group(state: Rc<State>) -> AnyElement {
    let accepts = Rc::clone(&state);
    let content = (state.options.empty.borrow())();
    fill(panel())
        .drop_target::<Payload>(
            move |payload: &Payload| {
                Rc::ptr_eq(&payload.0, &accepts)
                    && accepts.layout.read(|layout| {
                        layout.root().is_none() && layout.floating_rect(&payload.1).is_some()
                    })
            },
            move |(_dock, key): Payload, _| state.move_panel(&key, &[], Zone::Center),
        )
        .child(content)
        .into_any()
}

fn group(path: GroupPath, state: Rc<State>, store: KeepAlive) -> AnyElement {
    let items_state = Rc::clone(&state);
    let items_path = path.clone();
    let keys = Memo::new(move || {
        items_state
            .layout
            .with(|layout| match node_at(layout, &items_path) {
                Some(DockNode::Group { panels, .. }) => panels.clone(),
                _ => Vec::new(),
            })
    });
    let title_state = Rc::clone(&state);
    let title_path = path.clone();
    let strip = super::strip::strip(Some(path.clone()), Rc::clone(&state), keys.clone(), None);
    let content_state = Rc::clone(&state);
    let content_path = path.clone();
    let content = for_each(
        move || keys.get(),
        Clone::clone,
        move |key| {
            let state = Rc::clone(&content_state);
            let path = content_path.clone();
            fill(store.slot(key.clone())).hidden(move || !state.selected(&path, &key))
        },
    );
    let frame = Rc::new(zone::Frame::new());
    let (top, panel_top) = (frame.top.clone(), frame.panel_top.clone());
    let over_state = Rc::clone(&state);
    let accepts_state = Rc::clone(&state);
    let accepts_frame = Rc::clone(&frame);
    let accepts_path = path.clone();
    let leave_state = Rc::clone(&state);
    let drop_state = Rc::clone(&state);
    let drop_frame = Rc::clone(&frame);
    let drop_path = path.clone();
    let keyboard_state = Rc::clone(&state);
    fill(Element::new(zone::GroupFrame {
        frame: Rc::clone(&frame),
    }))
    .role(Role::Group)
    .accessible_label(move || {
        let active = title_state
            .layout
            .with(|layout| match node_at(layout, &title_path) {
                Some(DockNode::Group { active, .. }) => active.clone(),
                _ => String::new(),
            });
        title_state.title(&active)
    })
    .on_unhandled_key(move |event| keyboard::group_key(&keyboard_state, Some(&path), None, event))
    .on_drag_over(move |at| {
        *over_state.hover.borrow_mut() = Some(at);
    })
    .on_drag_leave(move || leave_state.clear_zone())
    .drop_target::<Payload>(
        move |payload: &Payload| {
            if !Rc::ptr_eq(&payload.0, &accepts_state) {
                return false;
            }
            let (present, sole) = accepts_state.layout.read(|layout| {
                (
                    layout.contains(&payload.1),
                    matches!(
                        node_at(layout, &accepts_path),
                        Some(DockNode::Group { panels, .. })
                            if panels.len() == 1 && panels[0] == payload.1
                    ),
                )
            });
            if !present {
                return false;
            }
            if let Some(at) = *accepts_state.hover.borrow() {
                let zone = zone::zone_of(&accepts_frame, at);
                if zone == Zone::Center || !sole {
                    accepts_state.show_zone(&accepts_frame, zone);
                } else {
                    accepts_state.hide_zone(&accepts_frame);
                }
            }
            true
        },
        move |(_dock, key): Payload, at| {
            let zone = zone::zone_of(&drop_frame, at);
            drop_state.move_panel(&key, &drop_path, zone);
        },
    )
    .on_layout(move |rect| {
        if top.read(|current| *current != rect.y0) {
            top.set(rect.y0);
        }
    })
    .child(strip)
    .child(fill(content).on_layout(move |rect| {
        if panel_top.read(|current| *current != rect.y0) {
            panel_top.set(rect.y0);
        }
    }))
    .child(zone::highlight(state.zone.clone(), frame))
    .into_any()
}

fn split_group(
    path: GroupPath,
    state: Rc<State>,
    store: KeepAlive,
    direction: Direction,
    inline_order: bool,
) -> AnyElement {
    let canonical_state = Rc::clone(&state);
    let canonical_path = path.clone();
    let canonical = Memo::new(move || {
        canonical_state
            .layout
            .with(|layout| match node_at(layout, &canonical_path) {
                Some(DockNode::Split {
                    direction: axis,
                    ratio,
                    ..
                }) if *axis == direction => Some(*ratio),
                _ => None,
            })
    });
    let ratio = signal(canonical.get().unwrap_or(0.5));
    let proxy = ratio.clone();
    let mut synchronized = ratio.read(|value| *value);
    let edits = Rc::clone(&state);
    let edits_path = path.clone();
    RenderEffect::new(move || {
        let Some(current) = canonical.get() else {
            return;
        };
        let edited = proxy.get();
        if current != synchronized {
            synchronized = current;
            if edited != current {
                write_back(|| proxy.set(current));
            }
        } else if edited != current {
            synchronized = edited;
            edits.layout.update(|layout| {
                let _ = layout.set_ratio(&edits_path, edited);
            });
        }
    });
    let first_path = child_path(&path, Branch::First);
    let second_path = child_path(&path, Branch::Second);
    let pane_direction = state.direction.clone();
    let first = position(first_path, Rc::clone(&state), store.clone());
    let second = position(second_path, state, store);
    let split = if direction == Direction::Row && !inline_order {
        physical_row_split(first, second, pane_direction)
    } else {
        split(direction, first, second).writing_direction(move || pane_direction.get())
    };
    split
        .ratio(ratio)
        .min_width(px(0.0))
        .min_height(px(0.0))
        .grow(1.0)
        .into_any()
}

/// Keeps zone names and saved pane order physical while each pane's
/// contents follow the workspace's writing direction.
fn physical_row_split(
    first: Element<Slot>,
    second: Element<Slot>,
    direction: RwSignal<WritingDirection>,
) -> Element<crate::Split> {
    let other = direction.clone();
    split(
        Direction::Row,
        first.writing_direction(move || direction.get()),
        second.writing_direction(move || other.get()),
    )
    .writing_direction(WritingDirection::LeftToRight)
}

fn child_path(path: &[Branch], branch: Branch) -> GroupPath {
    let mut path = path.to_vec();
    path.push(branch);
    path
}

pub(super) fn node_at<'a>(layout: &'a DockLayout, path: &[Branch]) -> Option<&'a DockNode> {
    let mut node = layout.root()?;
    for branch in path {
        let DockNode::Split { first, second, .. } = node else {
            return None;
        };
        node = match branch {
            Branch::First => first,
            Branch::Second => second,
        };
    }
    Some(node)
}

pub(super) fn after_removal<'a>(panels: &'a [String], key: &str) -> Option<&'a str> {
    let at = panels.iter().position(|panel| panel == key)?;
    panels
        .get(at + 1)
        .or_else(|| at.checked_sub(1).and_then(|at| panels.get(at)))
        .map(String::as_str)
}

fn is_active(node: Option<&DockNode>, key: &str) -> bool {
    match node {
        Some(DockNode::Group { active, .. }) => active == key,
        Some(DockNode::Split { first, second, .. }) => {
            is_active(Some(first), key) || is_active(Some(second), key)
        }
        None => false,
    }
}

pub(super) fn fill<W: Widget>(element: Element<W>) -> Element<W> {
    element
        .column()
        .grow(1.0)
        .width(pct(100.0))
        .min_width(px(0.0))
        .min_height(px(0.0))
}
