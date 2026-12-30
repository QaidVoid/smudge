//! Finding nodes by the role and the name that a screen reader hears, and
//! scripts of input that name their targets this way.
//!
//! A [`Selector`] is written as text:
//!
//! | Selector | What it matches |
//! | --- | --- |
//! | `role:button` | A node of this [`Role`] |
//! | `role:button[Save]` | A node of this role with this accessible name |
//! | `text:Ready` | A node with this accessible name or this value |
//! | `role:dialog[Rename] >> role:button[Save]` | The button inside the one dialog |
//! | `role:window[Tools] >> role:button[Save]` | The button in the window with this title |
//!
//! Names are compared whole. The name of a role is that of [`Role`] in lower
//! case, with or without hyphens between its words, such as `text-input`. A
//! name in brackets can hold brackets as long as they pair up, and the text
//! after `text:` cannot hold `>>`.
//!
//! A selector has to match exactly one node over all the windows of the app.
//! It holds no node itself, so it finds the right one again after a list was
//! reordered or a view was built anew.
//!
//! ```
//! use smudge_core::app::{App, AppConfig, RepaintMode};
//! use smudge_core::geometry::{Color, Size};
//! use smudge_core::reactive::{RwSignal, prelude::*};
//! use smudge_core::selector::Selector;
//! use smudge_core::semantics::Role;
//! use smudge_core::widget::panel;
//!
//! # fn main() -> Result<(), smudge_core::selector::SelectorError> {
//! let saved = RwSignal::new(false);
//! let save = saved.clone();
//! let config = AppConfig {
//!     viewport: Size::new(120.0, 80.0),
//!     scale: 1.0,
//!     clear_color: Color::WHITE.into(),
//!     repaint: RepaintMode::Damage,
//! };
//! let mut app = App::new(config, move || {
//!     panel()
//!         .role(Role::Button)
//!         .accessible_label("Save")
//!         .on_press(move || save.set(true))
//! });
//! app.frame();
//! Selector::parse("role:button[Save]")?.press(&mut app)?;
//! assert!(saved.get());
//! # Ok(())
//! # }
//! ```

use std::collections::HashSet;
use std::fmt;

use crate::app::App;
use crate::input::{InputEvent, Key, KeyEvent, Modifiers};
use crate::semantics::{Role, SemanticsNode};
use crate::tree::WidgetId;
use crate::window::SurfaceId;

/// How many frames a `wait` step of a [`Script`] runs at most.
const WAIT_FRAMES: u32 = 120;

/// A node of an app, by its window and its id there.
///
/// The ids of two windows can be equal, so the id alone names no node.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NodeRef {
    /// The window or popup that shows the node.
    pub surface: SurfaceId,
    /// The id of the node in the tree of this surface.
    pub node: WidgetId,
}

/// Names one node of an app by its role and name, as the [module](self)
/// describes.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    source: String,
    /// The parts, each inside the node that the one before matches.
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Role(Role, Option<String>),
    Text(String),
}

/// Why a selector named no node, or could not act on it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SelectorError {
    /// The text is no selector or no script.
    Parse {
        /// The text that was read.
        source: String,
        /// What is wrong with it.
        message: String,
    },
    /// No node matches.
    NotFound {
        /// The selector, up to the part that matches nothing.
        selector: String,
    },
    /// Several nodes match.
    Ambiguous {
        /// The selector, up to the part that matches several.
        selector: String,
        /// Every node that matches, with its role.
        matches: Vec<(NodeRef, Role)>,
    },
    /// The node or its window went away before it got the input.
    Gone {
        /// The selector that matched it.
        selector: String,
    },
    /// The node is there, but it is disabled, blocked by a dialog, or takes no
    /// input of this kind.
    Refused {
        /// The selector that matched it.
        selector: String,
    },
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse { source, message } => write!(f, "`{source}`: {message}"),
            Self::NotFound { selector } => write!(f, "nothing matches `{selector}`"),
            Self::Ambiguous { selector, matches } => {
                write!(f, "`{selector}` matches {} nodes:", matches.len())?;
                for (at, role) in matches {
                    write!(f, " {role:?} in {:?},", at.surface)?;
                }
                f.write_str(" name the one around it with `>>`")
            }
            Self::Gone { selector } => {
                write!(f, "`{selector}` went away before it got the input")
            }
            Self::Refused { selector } => write!(f, "`{selector}` does not take this input"),
        }
    }
}

impl std::error::Error for SelectorError {}

/// Generates the names of the roles in both directions from one list, whose
/// match the compiler keeps complete.
macro_rules! role_names {
    ($($role:ident $name:literal,)*) => {
        const ROLES: &[(&str, Role)] = &[$(($name, Role::$role)),*];

        /// Returns the name that a selector gives the role.
        fn role_name(role: Role) -> &'static str {
            match role {
                $(Role::$role => $name,)*
            }
        }
    };
}

role_names! {
    Window "window",
    Group "group",
    Button "button",
    Label "label",
    Image "image",
    TextInput "text-input",
    PasswordInput "password-input",
    MultilineTextInput "multiline-text-input",
    ScrollView "scroll-view",
    List "list",
    ListItem "list-item",
    Splitter "splitter",
    CheckBox "check-box",
    Switch "switch",
    RadioButton "radio-button",
    Link "link",
    Heading "heading",
    ProgressBar "progress-bar",
    MenuBar "menu-bar",
    Menu "menu",
    MenuItem "menu-item",
    MenuItemCheckBox "menu-item-check-box",
    ComboBox "combo-box",
    ListBox "list-box",
    ListBoxOption "list-box-option",
    Tooltip "tooltip",
    Slider "slider",
    SpinButton "spin-button",
    TabList "tab-list",
    Tab "tab",
    TabPanel "tab-panel",
    Dialog "dialog",
    ColorWell "color-well",
    Tree "tree",
    TreeItem "tree-item",
    Table "table",
    Row "row",
    Cell "cell",
    ColumnHeader "column-header",
}

fn parse_role(name: &str) -> Option<Role> {
    let plain = |name: &str| name.replace('-', "").to_ascii_lowercase();
    let wanted = plain(name);
    let found = ROLES.iter().find(|(name, _)| plain(name) == wanted);
    found.map(|(_, role)| *role)
}

/// Returns the length of the name at the start of `text`, up to the bracket
/// that closes it.
fn closing_bracket(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, character) in text.char_indices() {
        match character {
            '[' => depth += 1,
            ']' if depth == 0 => return Some(at),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

impl Part {
    /// Reads the part at the start of `text`, and returns what follows it.
    fn parse(text: &str) -> Result<(Part, &str), String> {
        if let Some(rest) = text.strip_prefix("text:") {
            let end = rest.find(">>").unwrap_or(rest.len());
            let wanted = rest[..end].trim();
            if wanted.is_empty() {
                return Err("expected a text after `text:`".into());
            }
            return Ok((Part::Text(wanted.into()), &rest[end..]));
        }
        let Some(rest) = text.strip_prefix("role:") else {
            return Err("expected `role:` or `text:`".into());
        };
        let end = rest
            .find(|character: char| !character.is_ascii_alphabetic() && character != '-')
            .unwrap_or(rest.len());
        let (name, rest) = rest.split_at(end);
        let role = parse_role(name).ok_or_else(|| format!("there is no role `{name}`"))?;
        let Some(inner) = rest.strip_prefix('[') else {
            return Ok((Part::Role(role, None), rest));
        };
        let end = closing_bracket(inner).ok_or("expected `]` after the name")?;
        let label = inner[..end].trim();
        if label.is_empty() {
            return Err("expected a name between the brackets".into());
        }
        Ok((Part::Role(role, Some(label.into())), &inner[end + 1..]))
    }

    fn matches(&self, node: &SemanticsNode) -> bool {
        match self {
            Part::Role(role, name) => node.role == *role && (name.is_none() || node.label == *name),
            Part::Text(text) => [&node.label, &node.value]
                .into_iter()
                .any(|own| own.as_ref() == Some(text)),
        }
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Part::Role(role, None) => write!(f, "role:{}", role_name(*role)),
            Part::Role(role, Some(name)) => write!(f, "role:{}[{name}]", role_name(*role)),
            Part::Text(text) => write!(f, "text:{text}"),
        }
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

impl std::str::FromStr for Selector {
    type Err = SelectorError;

    fn from_str(source: &str) -> Result<Selector, SelectorError> {
        Selector::parse(source)
    }
}

impl Selector {
    /// Reads a selector, as the [module](self) describes.
    ///
    /// # Errors
    ///
    /// Returns [`SelectorError::Parse`] for an unknown prefix or role, a
    /// bracket without its pair, an empty part, and a window inside another
    /// node.
    pub fn parse(source: &str) -> Result<Selector, SelectorError> {
        let error = |message| SelectorError::Parse {
            source: source.into(),
            message,
        };
        let mut parts = Vec::new();
        let mut rest = source.trim();
        loop {
            let (part, after) = Part::parse(rest).map_err(error)?;
            if !parts.is_empty() && matches!(part, Part::Role(Role::Window, _)) {
                return Err(error("a window is not inside another node".into()));
            }
            parts.push(part);
            let after = after.trim_start();
            if after.is_empty() {
                break;
            }
            let Some(next) = after.strip_prefix(">>") else {
                return Err(error(format!("expected `>>` before `{after}`")));
            };
            rest = next.trim_start();
        }
        let parts_text: Vec<String> = parts.iter().map(Part::to_string).collect();
        Ok(Selector {
            source: parts_text.join(" >> "),
            parts,
        })
    }

    /// Returns the selector with only its first `count` parts, as text.
    fn first(&self, count: usize) -> String {
        let parts: Vec<String> = self.parts[..count].iter().map(Part::to_string).collect();
        parts.join(" >> ")
    }

    /// Presses the node that it names, as Enter, Space and a screen reader do.
    /// The next frame shows what the press changed.
    ///
    /// A node that takes no press itself, such as the text in the row of a table,
    /// passes it to the nearest one around it that does, as under a pointer.
    ///
    /// # Errors
    ///
    /// Returns what [`App::find`] returns, and [`SelectorError::Refused`] when
    /// the node is disabled or nothing happens on a press.
    pub fn press(&self, app: &mut App) -> Result<NodeRef, SelectorError> {
        self.act(app, |app, node| {
            let nodes = app.semantics_nodes();
            let find = |id| nodes.iter().find(|node| node.id == id);
            let mut at = find(node);
            while let Some(node) = at.filter(|node| !node.pressable) {
                at = node.parent.and_then(find);
            }
            at.is_some_and(|node| app.press(node.id))
        })
    }

    /// Focuses the node that it names and types `text` there, a key for each
    /// character. The next frame shows it.
    ///
    /// # Errors
    ///
    /// Returns what [`App::find`] returns, [`SelectorError::Refused`] when the
    /// node cannot take the focus or loses it, and [`SelectorError::Gone`] when it went
    /// away before the whole text was typed.
    pub fn type_text(&self, app: &mut App, text: &str) -> Result<NodeRef, SelectorError> {
        let at = self.act(app, |app, node| app.request_focus(node))?;
        let selector = || self.source.clone();
        for character in text.chars() {
            let Some(mut surface) = app.surface_mut(at.surface) else {
                return Err(SelectorError::Gone {
                    selector: selector(),
                });
            };
            surface.apply_updates();
            if !surface.is_projected(at.node) {
                return Err(SelectorError::Gone {
                    selector: selector(),
                });
            }
            if surface.focused() != Some(at.node) {
                return Err(SelectorError::Refused {
                    selector: selector(),
                });
            }
            press_key(
                &mut surface,
                &Key::Character(character.to_string()),
                Modifiers::default(),
            );
        }
        Ok(at)
    }

    fn act(
        &self,
        app: &mut App,
        act: impl FnOnce(&mut App, WidgetId) -> bool,
    ) -> Result<NodeRef, SelectorError> {
        let at = app.find(self)?;
        let selector = self.source.clone();
        let Some(mut surface) = app.surface_mut(at.surface) else {
            return Err(SelectorError::Gone { selector });
        };
        surface.apply_updates();
        if !surface.is_projected(at.node) {
            return Err(SelectorError::Gone { selector });
        }
        if act(&mut surface, at.node) {
            Ok(at)
        } else {
            Err(SelectorError::Refused { selector })
        }
    }
}

/// Presses and releases `key` in the surface that `app` acts on. A character
/// without a modifier other than Shift comes with its text.
fn press_key(app: &mut App, key: &Key, modifiers: Modifiers) {
    let types = !(modifiers.control || modifiers.alt || modifiers.meta);
    let text = match key {
        Key::Character(text) if types => Some(text.as_str()),
        Key::Space if types => Some(" "),
        _ => None,
    };
    for pressed in [true, false] {
        app.handle_event(InputEvent::Key(KeyEvent {
            key: key.clone(),
            pressed,
            repeat: false,
            modifiers,
            text: text.filter(|_| pressed).map(str::to_owned),
        }));
    }
}

/// Reads a key with the modifiers before it, such as `Ctrl+Shift+End`.
fn parse_key(source: &str) -> Option<(Key, Modifiers)> {
    let mut modifiers = Modifiers::default();
    let mut name = source;
    while let Some((before, rest)) = name.split_once('+') {
        match before {
            "Shift" => modifiers.shift = true,
            "Ctrl" => modifiers.control = true,
            "Alt" => modifiers.alt = true,
            "Meta" => modifiers.meta = true,
            _ => break,
        }
        name = rest;
    }
    let mut characters = name.chars();
    let key = match name {
        "Enter" => Key::Enter,
        "Tab" => Key::Tab,
        "Escape" => Key::Escape,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "Space" => Key::Space,
        "ContextMenu" => Key::ContextMenu,
        _ => match (characters.next()?, characters.as_str()) {
            (character, "") => Key::Character(character.into()),
            ('F', number) => Key::Function(number.parse().ok().filter(|number| *number > 0)?),
            _ => return None,
        },
    };
    Some((key, modifiers))
}

/// Where the next part of a selector looks.
enum Scope {
    Everywhere,
    Surface(SurfaceId),
    Node(NodeRef),
}

impl App {
    /// Returns the one node that `selector` matches, over all the windows of
    /// the app as their last frames left them.
    ///
    /// A selector that ends at a window returns the top node of it.
    ///
    /// # Errors
    ///
    /// Returns [`SelectorError::NotFound`] when a part of it matches nothing,
    /// and [`SelectorError::Ambiguous`] when one matches several nodes.
    pub fn find(&self, selector: &Selector) -> Result<NodeRef, SelectorError> {
        let surfaces: Vec<_> = self
            .shown_trees()
            .map(|(surface, title, tree)| (surface, title, tree.top(), tree.semantics_nodes()))
            .collect();
        let mut scope = Scope::Everywhere;
        let mut found = None;
        for (at, part) in selector.parts.iter().enumerate() {
            let mut matches = Vec::new();
            for (surface, title, root, nodes) in &surfaces {
                let node_ref = |node| NodeRef {
                    surface: *surface,
                    node,
                };
                if let Part::Role(Role::Window, name) = part {
                    if let Some(root) = root
                        && name.as_ref().is_none_or(|name| name == title)
                    {
                        matches.push((node_ref(*root), Role::Window));
                    }
                    continue;
                }
                let inside = match scope {
                    Scope::Everywhere => None,
                    Scope::Surface(inside) if inside == *surface => None,
                    Scope::Node(around) if around.surface == *surface => {
                        Some(inside(nodes, around.node))
                    }
                    _ => continue,
                };
                let nodes = nodes.iter().filter(|node| {
                    inside
                        .as_ref()
                        .is_none_or(|inside| inside.contains(&node.id))
                        && part.matches(node)
                });
                matches.extend(nodes.map(|node| (node_ref(node.id), node.role)));
            }
            let &[(node, role)] = matches.as_slice() else {
                let selector = selector.first(at + 1);
                return Err(if matches.is_empty() {
                    SelectorError::NotFound { selector }
                } else {
                    SelectorError::Ambiguous { selector, matches }
                });
            };
            scope = if role == Role::Window && matches!(part, Part::Role(Role::Window, _)) {
                Scope::Surface(node.surface)
            } else {
                Scope::Node(node)
            };
            found = Some(node);
        }
        found.ok_or_else(|| SelectorError::NotFound {
            selector: selector.source.clone(),
        })
    }
}

/// Returns the nodes below `around`.
fn inside(nodes: &[SemanticsNode], around: WidgetId) -> HashSet<WidgetId> {
    let mut inside = HashSet::new();
    let mut pending = vec![around];
    while let Some(id) = pending.pop() {
        let children = nodes.iter().filter(|node| node.parent == Some(id));
        pending.extend(children.map(|node| node.id).filter(|id| inside.insert(*id)));
    }
    inside
}

/// Steps of input, most of them on a node that a [`Selector`] names.
///
/// A script has a step on each line:
///
/// ```text
/// # Rename the first map.
/// press role:button[Rename]
/// wait role:dialog[Rename]
/// type "Valley" into role:text-input[Name]
/// press role:dialog[Rename] >> role:button[Save]
/// key Ctrl+End
/// ```
///
/// `press` and `type` do what [`Selector::press`] and [`Selector::type_text`]
/// do. The text is in quotes, where `\"` is a quote, `\\` a backslash and `\n`
/// a line break. `key` presses a key where the focus is, in the window of the
/// step before, or in the last one that opened since. The key is a character or
/// has its name in [`Key`], such as `ArrowDown` or `F5`, and `Shift+`, `Ctrl+`,
/// `Alt+` and `Meta+` can stand before it. `wait` runs frames until the selector
/// names a node, 120 at most. A line that starts with `#` is a comment.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    /// The steps, each with its line.
    steps: Vec<(usize, Step)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Press(Selector),
    Type(String, Selector),
    Key(Key, Modifiers),
    Wait(Selector),
}

/// The step of a [`Script`] that failed, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    /// The line of the step, from one.
    pub line: usize,
    /// Why it failed.
    pub error: SelectorError,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.error)
    }
}

impl std::error::Error for ScriptError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Reads the text in quotes at the start of `source`, and returns what follows
/// it.
fn parse_quoted(source: &str) -> Result<(String, &str), &'static str> {
    let rest = source
        .strip_prefix('"')
        .ok_or("expected a text in quotes")?;
    let mut text = String::new();
    let mut characters = rest.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => return Ok((text, characters.as_str())),
            '\\' => text.push(match characters.next() {
                Some('n') => '\n',
                Some(escaped @ ('"' | '\\')) => escaped,
                _ => return Err("a backslash stands before a quote, a backslash or an n"),
            }),
            character => text.push(character),
        }
    }
    Err("expected a quote after the text")
}

impl Step {
    fn parse(line: &str) -> Result<Step, SelectorError> {
        let error = |message: &str| SelectorError::Parse {
            source: line.into(),
            message: message.into(),
        };
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word {
            "press" => Selector::parse(rest).map(Step::Press),
            "wait" => Selector::parse(rest).map(Step::Wait),
            "key" => {
                let key = parse_key(rest.trim()).ok_or_else(|| error("there is no such key"))?;
                Ok(Step::Key(key.0, key.1))
            }
            "type" => {
                let (text, rest) = parse_quoted(rest.trim_start()).map_err(error)?;
                let target = rest.trim_start().strip_prefix("into ");
                let target = target.ok_or_else(|| error("expected `into` after the text"))?;
                Ok(Step::Type(text, Selector::parse(target)?))
            }
            _ => Err(error("expected `press`, `type`, `key` or `wait`")),
        }
    }
}

impl Script {
    /// Reads a script.
    ///
    /// # Errors
    ///
    /// Returns [`SelectorError::Parse`] for the first line that is no step. Its
    /// message starts with the number of the line.
    pub fn parse(source: &str) -> Result<Script, SelectorError> {
        let mut steps = Vec::new();
        for (at, line) in source.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let step = Step::parse(line).map_err(|error| match error {
                SelectorError::Parse { source, message } => SelectorError::Parse {
                    source,
                    message: format!("line {}: {message}", at + 1),
                },
                error => error,
            })?;
            steps.push((at + 1, step));
        }
        Ok(Script { steps })
    }

    /// Runs the steps in order. `frame` runs a frame of every window that a
    /// step can change, and is called before the first step and after each.
    ///
    /// Each step finds its node anew, so it acts on what the steps before it
    /// left.
    ///
    /// # Errors
    ///
    /// Returns the first step that fails, and does not run the ones after it.
    pub fn run(&self, app: &mut App, mut frame: impl FnMut(&mut App)) -> Result<(), ScriptError> {
        self.run_while(app, |app| {
            frame(app);
            true
        })
    }

    /// Runs the steps as [`Script::run`] does, as long as `frame` returns `true`.
    /// After that the app is over, so a step that is left fails.
    #[doc(hidden)]
    pub fn run_while(
        &self,
        app: &mut App,
        mut frame: impl FnMut(&mut App) -> bool,
    ) -> Result<(), ScriptError> {
        let newest = |app: &App| app.shown_trees().last().map(|(surface, ..)| surface);
        let mut lives = frame(app);
        let mut last = newest(app);
        let mut at = last;
        for (line, step) in &self.steps {
            let done = match step {
                _ if !lives => Err(SelectorError::Gone {
                    selector: match step {
                        Step::Press(target) | Step::Type(_, target) | Step::Wait(target) => {
                            target.source.clone()
                        }
                        Step::Key(..) => "role:window".into(),
                    },
                }),
                Step::Press(target) => target.press(app).map(Some),
                Step::Type(text, target) => target.type_text(app, text).map(Some),
                Step::Key(key, modifiers) => {
                    let surface = at.filter(|at| app.surface_mut(*at).is_some()).or(last);
                    if let Some(mut surface) = surface.and_then(|at| app.surface_mut(at)) {
                        press_key(&mut surface, key, *modifiers);
                    }
                    Ok(None)
                }
                Step::Wait(target) => {
                    let mut left = WAIT_FRAMES;
                    loop {
                        match app.find(target) {
                            Err(SelectorError::NotFound { .. }) if lives && left > 0 => {
                                left -= 1;
                                lives = frame(app);
                            }
                            found => break found.map(Some),
                        }
                    }
                }
            };
            let done = done.map_err(|error| ScriptError { line: *line, error })?;
            at = done.map(|node| node.surface).or(at);
            lives = lives && frame(app);
            let now = newest(app);
            if now != last {
                (last, at) = (now, now);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "selector_tests.rs"]
mod tests;
