//! The texts that widgets bring themselves, and their translation.
//!
//! Most of them are names of parts that only a screen reader says, such as the
//! button that closes a window. They are English until an app hands
//! translations to
//! [`App::set_widget_texts`](crate::app::App::set_widget_texts).

use std::rc::Rc;

use crate::window::{language, running_book};

/// Returns the text of an app for a widget, with the values that belong into it.
pub(crate) type Translate = Rc<dyn Fn(WidgetText, &[(&'static str, &str)]) -> Option<String>>;

/// A text that a widget brings itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetText {
    id: &'static str,
    english: &'static str,
}

macro_rules! widget_texts {
    ($($(#[$doc:meta])* $name:ident = $id:literal, $english:literal;)*) => {
        impl WidgetText {
            $($(#[$doc])* pub const $name: WidgetText = WidgetText {
                id: $id,
                english: $english,
            };)*

            /// Every text, so that a test can check that all are translated.
            pub const ALL: &[WidgetText] = &[$(WidgetText::$name),*];
        }
    };
}

widget_texts! {
    /// The button of a title bar that closes the window, and the command of a
    /// dock menu that closes a panel.
    CLOSE = "smudge-close", "Close";
    /// The button of a title bar that minimizes the window.
    MINIMIZE = "smudge-minimize", "Minimize";
    /// The button of a title bar that maximizes the window.
    MAXIMIZE = "smudge-maximize", "Maximize";
    /// The same button while the window is maximized.
    RESTORE = "smudge-restore", "Restore";
    /// The divider between the two sides of a split view.
    RESIZE = "smudge-resize", "Resize";
    /// The field of a command palette before anything is typed.
    SEARCH = "smudge-search", "Search";
    /// A combobox or a command palette where nothing matches what was typed.
    NO_MATCHES = "smudge-no-matches", "No matches";
    /// A row of a list that was moved, to `place` among `count`.
    MOVED = "smudge-moved", "Moved to position {place} of {count}";
    /// The square of a color picker.
    COLOR_SQUARE = "smudge-color-square", "Saturation and brightness";
    /// The place in that square, with `saturation` and `brightness` in percent.
    COLOR_SHARES = "smudge-color-shares", "Saturation {saturation}%, brightness {brightness}%";
    /// The slider of a color picker for the hue.
    HUE = "smudge-hue", "Hue";
    /// The slider of a color picker for the opacity.
    ALPHA = "smudge-alpha", "Alpha";
    /// The field of a color picker for the color in hexadecimal digits.
    HEX_COLOR = "smudge-hex-color", "Hex color";
    /// What that field takes.
    HEX_COLOR_HELP = "smudge-hex-color-help", "A color as #rrggbb or #rrggbbaa";
    /// A chart that the app gave no name.
    CHART = "smudge-chart", "Chart";
    /// A live chart that the app gave no name.
    LIVE_CHART = "smudge-live-chart", "Live chart";
    /// The table that holds the values of a chart.
    CHART_DATA = "smudge-chart-data", "Data";
    /// The heading over the names of the series of a chart.
    CHART_SERIES = "smudge-chart-series", "Series";
    /// The heading over the values of a pie chart.
    CHART_VALUE = "smudge-chart-value", "Value";
    /// The heading over the shares of a pie chart.
    CHART_SHARE = "smudge-chart-share", "Share";
    /// A terminal that the app gave no name.
    TERMINAL = "smudge-terminal", "Terminal";
    /// The button above a block of code that copies it.
    COPY = "smudge-copy", "Copy";
    /// How the keyboard leaves a code editor, where Tab indents.
    CODE_EDITOR_HELP = "smudge-code-editor-help",
        "Press Escape and then Tab to leave the editor";
    /// A view of the changes of a file.
    DIFF = "smudge-diff", "Unified diff";
    /// The number of a line in the file before the changes, `line`.
    OLD_LINE = "smudge-old-line", "Old line {line}";
    /// The number of a line in the file after the changes, `line`.
    NEW_LINE = "smudge-new-line", "New line {line}";
    /// The button on a tab of a dock that closes `panel`.
    DOCK_CLOSE = "smudge-dock-close", "Close {panel}";
    /// The command that puts a floating panel into an empty dock.
    DOCK_DOCK = "smudge-dock-dock", "Dock";
    /// The command that makes a docked panel float.
    DOCK_FLOAT = "smudge-dock-float", "Float";
    /// The command that puts a panel to the left of its group.
    DOCK_LEFT = "smudge-dock-left", "Move left";
    /// The command that puts a panel to the right of its group.
    DOCK_RIGHT = "smudge-dock-right", "Move right";
    /// The command that puts a panel above its group.
    DOCK_ABOVE = "smudge-dock-above", "Move above";
    /// The command that puts a panel below its group.
    DOCK_BELOW = "smudge-dock-below", "Move below";
    /// The command that puts a panel into the group that shows `panel`.
    DOCK_INTO = "smudge-dock-into", "Move into group with {panel}";
    /// The command that moves a floating panel with the keys.
    DOCK_MOVE = "smudge-dock-move", "Move floating panel";
    /// The command that resizes a floating panel with the keys.
    DOCK_RESIZE = "smudge-dock-resize", "Resize floating panel";
    /// How the keys move the floating `panel`.
    DOCK_MOVE_HELP = "smudge-dock-move-help",
        "Use arrow keys to move {panel}. Enter to keep, Escape to cancel.";
    /// How the keys resize the floating `panel`.
    DOCK_RESIZE_HELP = "smudge-dock-resize-help",
        "Use arrow keys to resize {panel}. Enter to keep, Escape to cancel.";
    /// What is said after `panel` began to float.
    DOCK_FLOATED = "smudge-dock-floated", "{panel} floated";
    /// What is said after `panel` was docked.
    DOCK_DOCKED = "smudge-dock-docked", "{panel} docked";
    /// What is said after `panel` was closed.
    DOCK_CLOSED = "smudge-dock-closed", "{panel} closed";
    /// What is said after the tab of `panel` moved to `place` among `count`.
    DOCK_REORDERED = "smudge-dock-reordered", "{panel} moved to position {place} of {count}";
    /// What is said after `panel` moved into the group with `other`.
    DOCK_MOVED_INTO = "smudge-dock-moved-into", "{panel} moved into the group with {other}";
    /// What is said after `panel` moved to the left of `other`.
    DOCK_MOVED_LEFT = "smudge-dock-moved-left", "{panel} moved to the left of {other}";
    /// What is said after `panel` moved to the right of `other`.
    DOCK_MOVED_RIGHT = "smudge-dock-moved-right", "{panel} moved to the right of {other}";
    /// What is said after `panel` moved toward the start of `other`.
    DOCK_MOVED_START = "smudge-dock-moved-start", "{panel} moved toward the start of {other}";
    /// What is said after `panel` moved toward the end of `other`.
    DOCK_MOVED_END = "smudge-dock-moved-end", "{panel} moved toward the end of {other}";
    /// What is said after `panel` moved above `other`.
    DOCK_MOVED_ABOVE = "smudge-dock-moved-above", "{panel} moved above {other}";
    /// What is said after `panel` moved below `other`.
    DOCK_MOVED_BELOW = "smudge-dock-moved-below", "{panel} moved below {other}";
}

impl WidgetText {
    /// Returns the name of the text, such as `smudge-close`.
    pub const fn id(self) -> &'static str {
        self.id
    }

    /// Returns the English text, with the names of its values in braces.
    pub const fn english(self) -> &'static str {
        self.english
    }

    /// Returns the text to show, for one without values. A binding that reads
    /// it runs again when the language changes.
    pub fn get(self) -> String {
        self.with(&[])
    }

    /// Returns the text to show with `values` in the places of their names.
    ///
    /// ```
    /// use smudge_core::widget_text::WidgetText;
    ///
    /// let text = WidgetText::MOVED.with(&[("place", "2"), ("count", "9")]);
    /// assert_eq!(text, "Moved to position 2 of 9");
    /// ```
    pub fn with(self, values: &[(&'static str, &str)]) -> String {
        language();
        let translate =
            running_book().and_then(|book| book.borrow().shared.borrow().widget_texts.clone());
        translate
            .and_then(|translate| translate(self, values))
            .unwrap_or_else(|| self.fill(values))
    }

    fn fill(self, values: &[(&'static str, &str)]) -> String {
        let mut parts = self.english.split('{');
        let mut text = String::from(parts.next().unwrap_or_default());
        for part in parts {
            let (name, rest) = part.split_once('}').unwrap_or((part, ""));
            let value = values.iter().find(|(known, _)| *known == name);
            text.push_str(value.map_or(name, |(_, value)| value));
            text.push_str(rest);
        }
        text
    }
}

#[cfg(test)]
#[path = "widget_text_tests.rs"]
mod tests;
