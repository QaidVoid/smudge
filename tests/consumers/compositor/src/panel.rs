//! The panel along the bottom of the output, with the open windows and a
//! clock. Maximized windows leave its space free, and it opens the files that
//! somebody drops on it.

use std::time::{Duration, SystemTime};

use smithay::utils::{Logical, Point, Rectangle};
use smudge::commands::WindowHandle;
use smudge::core::semantics::Role;
use smudge::core::theme::ColorValue;
use smudge::core::timer;
use smudge::prelude::*;
use smudge::widgets::default_stylesheet;

use crate::Compositor;
use crate::launcher::Programs;
use crate::title_bars::Drawn;
use crate::windows::Framed;

/// The height of the panel in logical pixels.
const HEIGHT: i32 = 34;

/// The panel and the windows it lists.
pub struct Panel {
    /// The surface that shows it.
    pub drawn: Drawn,
    windows: RwSignal<Vec<Listed>>,
}

/// A window in the list, which its title bar stands for.
#[derive(Clone)]
struct Listed {
    window: WindowHandle,
    title: String,
    is_active: bool,
}

impl Compositor {
    /// Opens the panel in place of the one before. `clock` returns the time as
    /// the panel shows it, and is asked again whenever a minute begins.
    pub fn open_panel(&mut self, clock: impl Fn() -> String + 'static) {
        let programs = self.programs.clone();
        let (drawn, windows) = self.bars.open(move || {
            let windows = RwSignal::new(Vec::new());
            (windows.clone(), panel(windows, programs, clock))
        });
        if let Some(before) = self.panel.replace(Panel { drawn, windows }) {
            self.bars.app.close_surface(before.drawn.id());
        }
        self.fit_panel();
        self.refit_windows();
    }

    /// Gives the panel the width that the bars of other programs leave, and no
    /// more than the height.
    pub fn fit_panel(&mut self) {
        let free = self.layers.free.size;
        let size = (free.w, HEIGHT.min(free.h));
        let scale = self.output.current_scale().fractional_scale();
        if let Some(panel) = &mut self.panel {
            self.bars.resize(&mut panel.drawn, size, scale);
            self.screen.changed = true;
        }
    }

    /// The top left corner of the panel on the output.
    pub fn panel_place(&self) -> Point<i32, Logical> {
        let free = self.layers.free;
        (free.loc.x, free.loc.y + free.size.h - self.panel_height()).into()
    }

    /// The area for the windows, which the panel and the bars of other programs
    /// leave free.
    pub fn work_area(&self) -> Rectangle<i32, Logical> {
        let mut free = self.layers.free;
        free.size.h -= self.panel_height();
        free
    }

    fn panel_height(&self) -> i32 {
        let panel = self.panel.as_ref();
        panel.map_or(0, |panel| panel.drawn.size().h)
    }

    /// Tells the panel which windows show, in the order they opened. It draws
    /// only when that changed.
    pub fn list_windows(&mut self) {
        let Some(panel) = &self.panel else { return };
        let active = self.active().map(|framed| framed.bar.id());
        let mut shown: Vec<_> = self.windows.iter().filter(|one| one.is_mapped).collect();
        let before = panel.windows.get();
        let place = |id| before.iter().position(|listed| listed.window.id() == id);
        shown.sort_by_key(|framed| place(framed.bar.id()).unwrap_or(usize::MAX));
        let is_same = |(listed, framed): (&Listed, &&Framed)| {
            let is_active = Some(framed.bar.id()) == active;
            listed.window.id() == framed.bar.id()
                && listed.title == framed.title
                && listed.is_active == is_active
        };
        if before.len() == shown.len() && before.iter().zip(&shown).all(is_same) {
            return;
        }
        let listed = shown.into_iter().map(|framed| Listed {
            window: framed.bar.handle(),
            title: framed.title.clone(),
            is_active: Some(framed.bar.id()) == active,
        });
        panel.windows.set(listed.collect());
    }
}

/// A press on a window asks for its focus, which arrives as a request of its
/// title bar.
fn panel(
    windows: RwSignal<Vec<Listed>>,
    programs: Programs,
    clock: impl Fn() -> String + 'static,
) -> impl IntoElement {
    let time = RwSignal::new(clock());
    follow_minutes(time.clone(), clock);
    let listed = windows.clone();
    let list = for_each(
        move || listed.get(),
        |listed| listed.window.id(),
        move |listed| {
            let id = listed.window.id();
            let (titles, actives) = (windows.clone(), windows.clone());
            let find = move |windows: &RwSignal<Vec<Listed>>| {
                windows.get().into_iter().find(|one| one.window.id() == id)
            };
            entry(
                move || find(&titles).map_or_else(String::new, |one| one.title),
                move || find(&actives).is_some_and(|one| one.is_active),
            )
            .max_width(px(160.0))
            .on_press(move || listed.window.focus())
        },
    );
    let (hovered, shown) = (RwSignal::new(false), programs.can_open());
    let is_over = hovered.clone();
    row()
        .background(move || match is_over.get() {
            true => ColorValue::from(ColorToken::SURFACE_SELECTED),
            false => ColorToken::SURFACE.into(),
        })
        .on_file_hover(move |files| hovered.set(shown && files.is_some()))
        .on_file_drop(move |files, _| programs.open(files))
        .align_items(Align::Center)
        .padding(px(3.0))
        .child(row().grow(1.0).min_width(px(0.0)).gap(px(4.0)).child(list))
        .child(label(move || time.get()).padding(px(6.0)))
}

/// Sets the time once whenever a minute begins, so the compositor sleeps in
/// between.
fn follow_minutes(time: RwSignal<String>, clock: impl Fn() -> String + 'static) {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let into_minute = since.map_or(0, |since| since.as_millis() % 60_000);
    let rest = Duration::from_millis(60_000 - into_minute as u64);
    let mut next = Some((time, clock));
    timer::after(rest, move || {
        if let Some((time, clock)) = next.take() {
            time.set(clock());
            follow_minutes(time, clock);
        }
    });
}

/// A button of one line, which looks pressed in while `is_chosen` is true.
pub fn entry(
    text: impl Fn() -> String + Clone + 'static,
    is_chosen: impl Fn() -> bool + 'static,
) -> Element<smudge::core::widget::Panel> {
    smudge::prelude::panel()
        .style_name("button")
        .default_stylesheet(default_stylesheet())
        .class_if("primary", is_chosen)
        .activate_on_keys()
        .role(Role::Button)
        .accessible_label(text.clone())
        .child(label(text).class("caption").max_lines(Some(1)))
}
