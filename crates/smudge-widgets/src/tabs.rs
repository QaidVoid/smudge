//! Tabs: a row or a column of tabs beside a stack of panels, one of which
//! shows.

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Direction, pct};
use smudge_core::widget::{Panel, panel};
use smudge_text::label;

use crate::containers::{column, row};

/// Tabs, which [`tabs`] creates and [`Tabs::tab`] fills.
pub struct Tabs {
    /// The index of the tab whose panel shows.
    selected: RwSignal<usize>,
    /// The tabs in their row or column, with the tabs added so far.
    list: Element<Panel>,
    /// The stack of panels, with the panels added so far.
    panels: Element<Panel>,
    /// How many tabs were added.
    count: usize,
    /// Whether the tabs stand in a column beside the panels.
    vertical: bool,
}

impl Tabs {
    /// Returns the tabs in a column beside their panels instead of in a row
    /// over them.
    ///
    /// Up and Down then move along the tabs in place of Left and Right. The
    /// column stands at the inline start of the panels, which is on the left
    /// in a left-to-right layout and on the right in a right-to-left one. It
    /// is as wide as its widest tab. The `tabs` container has the class
    /// `vertical`.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::label;
    /// use smudge_widgets::tabs;
    ///
    /// let settings = tabs(RwSignal::new(0_usize))
    ///     .vertical()
    ///     .tab("General", || label("The general settings"))
    ///     .tab("Network", || label("The network settings"));
    /// ```
    pub fn vertical(mut self) -> Tabs {
        self.list = self.list.column().navigate_with_arrows(Direction::Column);
        self.vertical = true;
        self
    }

    /// Returns the tabs with a tab named `name` added at the end, which
    /// shows the panel `content` builds.
    ///
    /// The `tab` contains a `label` and matches `:selected` while it shows
    /// its `tab-panel`.
    ///
    /// The panel is built once and stays mounted while another tab shows,
    /// hidden, so what it holds, such as the text of a field or where a
    /// list was scrolled to, is there again when its tab comes back.
    #[track_caller]
    pub fn tab<E: IntoElement>(
        mut self,
        name: impl Into<String>,
        content: impl FnOnce() -> E,
    ) -> Tabs {
        let name = name.into();
        let index = self.count;
        self.count += 1;
        let (state, press, focus) = (
            self.selected.clone(),
            self.selected.clone(),
            self.selected.clone(),
        );
        let tab = row()
            .style_name("tab")
            .role(Role::Tab)
            .accessible_label(name.clone())
            .accessible_selected(move || state.get() == index)
            .accessible_position(index)
            .focusable()
            .activate_on_keys()
            .on_press(move || press.set(index))
            // A tab the arrows move to shows its panel at once.
            .on_focus(move |focused| {
                if focused && focus.get() != index {
                    focus.set(index);
                }
            })
            .child(label(name.clone()));
        let shown = self.selected.clone();
        let panel = panel()
            .style_name("tab-panel")
            .grow(1.0)
            .width(pct(100.0))
            .role(Role::TabPanel)
            .accessible_label(name)
            .hidden(move || shown.get() != index)
            .child(content());
        self.list = self.list.child(tab);
        self.panels = self.panels.child(panel);
        self
    }
}

impl IntoElement for Tabs {
    fn into_any(self) -> AnyElement {
        panel()
            .style_name("tabs")
            .class_if("vertical", self.vertical)
            .default_stylesheet(crate::default_stylesheet())
            .child(self.list.accessible_set_size(self.count))
            .child(self.panels.grow(1.0))
            .into_any()
    }
}

/// Creates tabs whose shown panel is the one `selected` names by index,
/// which [`Tabs::tab`] fills.
///
/// The `tabs` container holds a `tab-list` of `tab` elements, each with a
/// `label`. The `tab:selected` element names the visible `tab-panel`.
///
/// A press on a tab shows its panel. Left and Right move along the tabs and
/// show each one's panel as they reach it, and Home and End go to the first
/// and the last. [`Tabs::vertical`] puts the tabs in a column beside the
/// panels. Tab stops once among the tabs, at the shown tab. Screen readers
/// hear a tab list of tabs, the shown one selected, each with its panel. An
/// index past the last tab shows no panel and selects no tab.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_text::label;
/// use smudge_widgets::tabs;
///
/// let shown = RwSignal::new(0_usize);
/// let side = tabs(shown)
///     .tab("Entities", || label("The entities"))
///     .tab("Textures", || label("The textures"));
/// ```
pub fn tabs(selected: RwSignal<usize>) -> Tabs {
    Tabs {
        selected,
        list: row()
            .style_name("tab-list")
            .role(Role::TabList)
            .navigate_with_arrows(Direction::Row),
        panels: column(),
        count: 0,
        vertical: false,
    }
}
