use std::cell::Cell;
use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement, for_each, show};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{Handled, Key};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Align, Direction, Edges, Justify, WritingDirection, pct, px};
use smudge_core::theme::{ColorToken, ColorValue, SpaceToken, Spacing};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_text::label;

use super::widget::{Payload, State, node_at};
use super::{Branch, DockLayout, DockNode, GroupPath, floating, keyboard};
use crate::scroll::scroll_with_layout_width;
use crate::{ContextMenuExt, ScrollAxis, ScrollExt, signal};

/// The height of a tab strip, in logical pixels.
pub(super) const STRIP: f32 = 36.0;

struct Tab {
    boxes: RwSignal<Option<(Rect, Rect)>>,
    width: Rc<Cell<f32>>,
}

impl Widget for Tab {
    fn laid_out(&mut self, rect: Rect, content: Rect) {
        if !rect.is_empty() {
            self.width.set(content.width());
            let boxes = Some((rect, content));
            if self.boxes.read(|previous| *previous != boxes) {
                self.boxes.set(boxes);
            }
        }
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

pub(super) fn strip(
    path: Option<GroupPath>,
    state: Rc<State>,
    keys: Memo<Vec<String>>,
    floating: Option<Rc<floating::Window>>,
) -> AnyElement {
    let viewport = signal(None);
    let tab_viewport = viewport.clone();
    let clear_state = Rc::clone(&state);
    let tab_window = floating.clone();
    let tab_direction = state.direction.clone();
    let tab_keys = keys.clone();
    let strip_direction = state.direction.clone();
    let tabs = for_each(
        move || keys.get(),
        Clone::clone,
        move |key| {
            tab(
                key,
                path.as_deref(),
                Rc::clone(&state),
                tab_viewport.clone(),
                tab_keys.clone(),
                tab_window.clone(),
            )
        },
    )
    .row()
    .writing_direction(move || tab_direction.get())
    .role(Role::TabList)
    .navigate_with_arrows(Direction::Row)
    .height(pct(100.0));
    let mut strip = panel()
        .row()
        .height(px(STRIP))
        .min_width(px(0.0))
        .shrink(0.0)
        .background(ColorToken::SURFACE)
        .on_drag_over(move |_at| clear_state.clear_zone())
        .border_edges(Edges {
            top: 0.0,
            right: 0.0,
            bottom: 1.0,
            left: 0.0,
        })
        .border_color(ColorToken::BORDER);
    if let Some(floating) = floating {
        strip = strip.child(floating.grip());
    }
    strip
        .child(
            scroll_with_layout_width(tabs)
                .writing_direction(move || strip_direction.get())
                .axis(ScrollAxis::Horizontal)
                .on_layout(move |rect| {
                    if !rect.is_empty() && viewport.read(|previous| *previous != Some(rect)) {
                        viewport.set(Some(rect));
                    }
                })
                .min_width(px(0.0))
                .grow(1.0)
                .height(pct(100.0)),
        )
        .into_any()
}

fn tab(
    key: String,
    path: Option<&[Branch]>,
    state: Rc<State>,
    viewport: RwSignal<Option<Rect>>,
    keys: Memo<Vec<String>>,
    floating: Option<Rc<floating::Window>>,
) -> AnyElement {
    let selected_state = Rc::clone(&state);
    let selected_key = key.clone();
    let selected_path = path.map(<[Branch]>::to_vec);
    let selected = Memo::new(move || {
        selected_path
            .as_deref()
            .is_none_or(|path| selected_state.selected(path, &selected_key))
    });
    let reveal_selected = selected.clone();
    let reveal_direction = state.direction.clone();
    let mark = selected.clone();
    let accessible = selected.clone();
    let color = selected.clone();
    let press = Rc::clone(&state);
    let press_key = key.clone();
    let focus = Rc::clone(&state);
    let focus_key = key.clone();
    let name = Rc::clone(&state);
    let name_key = key.clone();
    let text = Rc::clone(&state);
    let text_key = key.clone();
    let closable = Rc::clone(&state);
    let closable_key = key.clone();
    let source = Rc::clone(&state);
    let source_key = key.clone();
    let preview = Rc::clone(&state);
    let preview_key = key.clone();
    let accept = Rc::clone(&state);
    let accept_path = path.map(<[Branch]>::to_vec);
    let drop = Rc::clone(&state);
    let drop_path = path.map(<[Branch]>::to_vec);
    let drop_key = key.clone();
    let end = Rc::clone(&state);
    let miss = Rc::clone(&state);
    let miss_key = key.clone();
    let menu_window = floating.clone();
    let blur = floating.clone();
    let activation = Rc::clone(&state);
    let activation_key = key.clone();
    let over = Rc::clone(&state);
    let close_state = Rc::clone(&state);
    let close_panel = key.clone();
    let close = show(
        move || closable.closable(&closable_key),
        move || {
            let close = Rc::clone(&close_state);
            let close_key = close_panel.clone();
            let title = Rc::clone(&close_state);
            let title_key = close_panel.clone();
            panel()
                .width(px(20.0))
                .height(px(20.0))
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .hover(|patch| patch.background(ColorToken::SURFACE_HOVER))
                .role(Role::Button)
                .accessible_label(move || format!("Close {}", title.title(&title_key)))
                .keeps_focus()
                .on_press(move || {
                    close.close(&close_key, false);
                })
                .child(label("×").text_color(ColorToken::TEXT_MUTED))
        },
    );
    let width = Rc::new(Cell::new(0.0));
    let boxes = signal(None);
    let reveal_boxes = boxes.clone();
    Element::new(Tab {
        boxes,
        width: Rc::clone(&width),
    })
    .reveal_in_nearest_view(move || {
        if !reveal_selected.get() {
            return None;
        }
        let _ = viewport.get();
        let _ = reveal_direction.get();
        keys.with(|_| ());
        let (rect, content) = reveal_boxes.get()?;
        // Reveal the border box, not just the area inside the tab's padding.
        Some(rect.translated(Point {
            x: -content.x0,
            y: -content.y0,
        }))
    })
    .row()
    .height(pct(100.0))
    .shrink(0.0)
    .align_items(Align::Center)
    .padding_xy(Spacing::xy(SpaceToken::LARGE, px(6.0)))
    .gap(Size {
        width: 6.0,
        height: 0.0,
    })
    .border_edges(Edges {
        top: 0.0,
        right: 0.0,
        bottom: 2.0,
        left: 0.0,
    })
    .border_color(move || {
        if mark.get() {
            ColorValue::Token(ColorToken::ACCENT)
        } else {
            ColorValue::Literal(Color::TRANSPARENT)
        }
    })
    .hover(|patch| patch.background(ColorToken::SURFACE_HOVER))
    .focused(|patch| patch.background(ColorToken::SURFACE_HOVER))
    .role(Role::Tab)
    .accessible_label(move || name.title(&name_key))
    .accessible_selected(move || accessible.get())
    .focusable()
    .focus_target(&state.focus_for(&key).tab)
    .on_unhandled_key({
        let state = Rc::clone(&state);
        let key = key.clone();
        let path = path.map(<[Branch]>::to_vec);
        move |event| keyboard::tab_key(&state, path.as_deref(), &key, event)
    })
    .context_menu(move || keyboard::tab_menu(&state, &key, menu_window.as_ref()))
    .on_key(move |event| {
        if let Some(window) = &floating
            && window.key(event) == Handled::Yes
        {
            return Handled::Yes;
        }
        if event.pressed && !event.repeat && matches!(event.key, Key::Enter | Key::Space) {
            activation.activate(&activation_key);
            return Handled::Yes;
        }
        Handled::No
    })
    .on_press(move || press.activate(&press_key))
    .on_focus(move |inside| {
        if inside {
            focus.activate(&focus_key);
        } else if let Some(window) = &blur {
            window.end();
        }
    })
    .drag_source(move || (Rc::clone(&source), source_key.clone()))
    .drag_preview({
        let name = Rc::clone(&preview);
        let name_key = preview_key;
        move || {
            let name = Rc::clone(&name);
            let name_key = name_key.clone();
            panel()
                .row()
                .padding_xy(Spacing::xy(SpaceToken::LARGE, px(6.0)))
                .background(ColorToken::SURFACE)
                .border_edges(Edges {
                    top: 0.0,
                    right: 0.0,
                    bottom: 1.0,
                    left: 0.0,
                })
                .border_color(ColorToken::BORDER)
                .child(label(move || name.title(&name_key)).text_color(ColorToken::TEXT))
        }
    })
    .drop_target::<Payload>(
        move |payload: &Payload| {
            Rc::ptr_eq(&payload.0, &accept)
                && accept_path
                    .as_deref()
                    .is_some_and(|path| accept.in_group(path, &payload.1))
        },
        {
            let drop_width = Rc::clone(&width);
            move |(_dock, dragged): Payload, at| {
                let after = match drop.direction.read(|direction| *direction) {
                    WritingDirection::LeftToRight => at.x * 2.0 > drop_width.get(),
                    WritingDirection::RightToLeft => at.x * 2.0 < drop_width.get(),
                };
                let positions = drop.layout.read(|layout| {
                    reorder(layout, drop_path.as_deref()?, &dragged, &drop_key, after)
                });
                if let Some((from, to, count)) = positions {
                    drop.reorder(&dragged, from, to, count);
                }
            }
        },
    )
    .on_drag_miss(move |at: Point| miss.float(&miss_key, at))
    .on_drag_end(move |_taken| end.clear_zone())
    .on_drag_over(move |_at| over.clear_zone())
    .child(label(move || text.title(&text_key)).text_color(move || {
        ColorValue::Token(if color.get() {
            ColorToken::TEXT
        } else {
            ColorToken::TEXT_MUTED
        })
    }))
    .child(close)
    .into_any()
}

fn reorder(
    layout: &DockLayout,
    path: &[Branch],
    dragged: &str,
    hovered: &str,
    after: bool,
) -> Option<(usize, usize, usize)> {
    let Some(DockNode::Group { panels, .. }) = node_at(layout, path) else {
        return None;
    };
    let from = panels.iter().position(|key| key == dragged)?;
    let mut to = panels.iter().position(|key| key == hovered)?;
    if after {
        to += 1;
    }
    if to > from {
        to -= 1;
    }
    Some((from, to, panels.len()))
}
