//! The command palette: a search field over a list of commands, for an app's
//! own commands or for a launcher.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use smudge_core::element::{Element, IntoElement, Value, show};
use smudge_core::input::{Handled, Key};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget};
use smudge_core::widget_text::WidgetText;
use smudge_text::{TextInputExt, text_input};

use crate::choices::{Choice, Choices, Id, Row, first, rank};
use crate::containers::row;
use crate::controls::spinner;
use crate::fuzzy;
use crate::marks::{Shape, mark};
use crate::virtual_list_keyed::ViewMemo;

/// How many commands [`CommandPaletteExt::recent`] keeps.
const RECENT: usize = 8;

/// The height a row counts with before it was laid out.
const ROW: f32 = 32.5;

/// One entry of a [`command_palette`], built by [`command`].
///
/// Clones are cheap and share their text.
#[derive(Clone)]
pub struct Command {
    choice: Rc<Choice>,
    section: Rc<str>,
    keywords: Rc<str>,
    always: bool,
    run: Rc<dyn Fn()>,
}

impl Command {
    /// Returns the command under the heading `section`, which shows while the
    /// query is empty. The sections come in the order of their first commands.
    /// The query finds a command by its section too.
    pub fn section(mut self, section: impl Into<Rc<str>>) -> Command {
        self.section = section.into();
        self
    }

    /// Returns the command with a `detail` beside its title, such as what it
    /// does or where it is. The query finds a command by its detail too.
    pub fn detail(mut self, detail: impl Into<Rc<str>>) -> Command {
        Rc::make_mut(&mut self.choice).detail = detail.into();
        self
    }

    /// Returns the command with more words that the query finds it by, with
    /// spaces between them. They do not show.
    pub fn keywords(mut self, keywords: impl Into<Rc<str>>) -> Command {
        self.keywords = keywords.into();
        self
    }

    /// Returns the command showing `shortcut`, such as `Ctrl+S`, at the end of
    /// its row. The app handles the shortcut itself.
    pub fn shortcut(mut self, shortcut: impl Into<Rc<str>>) -> Command {
        Rc::make_mut(&mut self.choice).shortcut = shortcut.into();
        self
    }

    /// Returns the command with the picture that `icon` builds before its
    /// title. It is built each time the row comes into view. While the row
    /// shows, only the signals that the picture reads change it.
    pub fn icon<E: IntoElement>(mut self, icon: impl Fn() -> E + 'static) -> Command {
        Rc::make_mut(&mut self.choice).icon = Some(Rc::new(move || icon().into_any()));
        self
    }

    /// Returns the command shown but not to be run when `disabled` is `true`.
    /// The keys skip it.
    pub fn disabled(mut self, disabled: bool) -> Command {
        Rc::make_mut(&mut self.choice).disabled = disabled;
        self
    }

    /// Returns the command shown for any query, after those that match.
    ///
    /// This suits a result that the app found for the query by itself, such as
    /// a sum or a hit of a server, whose text does not repeat the query.
    pub fn always_shown(mut self) -> Command {
        self.always = true;
        self
    }
}

/// Creates a command that shows `title` and runs `run` when the person picks
/// it in a [`command_palette`].
///
/// `id` tells the command from the others. It stays the same when the app
/// builds the command again, so the highlight stays on it and the
/// [recent commands](CommandPaletteExt::recent) find it, also after a restart.
///
/// ```
/// use smudge_widgets::command;
///
/// let save = command("file.save", "Save", || {})
///     .section("File")
///     .shortcut("Ctrl+S")
///     .keywords("write disk");
/// ```
pub fn command(
    id: impl Into<Rc<str>>,
    title: impl Into<Rc<str>>,
    run: impl Fn() + 'static,
) -> Command {
    Command {
        choice: Rc::new(Choice {
            id: Id::Name(id.into()),
            title: title.into(),
            detail: "".into(),
            shortcut: "".into(),
            disabled: false,
            icon: None,
        }),
        section: "".into(),
        keywords: "".into(),
        always: false,
        run: Rc::new(run),
    }
}

/// The widget of a [`command_palette`].
pub struct CommandPalette {
    config: Config,
}

impl Widget for CommandPalette {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// Runs with the id of the command that the person picked.
type OnRun = Rc<RefCell<Option<Box<dyn FnMut(&str)>>>>;

/// The commands used last and the heading over them.
type Recent = (Rc<str>, RwSignal<Vec<String>>);

/// What [`CommandPaletteExt`] sets.
#[derive(Clone)]
struct Config {
    placeholder: RwSignal<Value<String>>,
    empty: RwSignal<Value<String>>,
    loading: RwSignal<Value<bool>>,
    recent: RwSignal<Option<Recent>>,
    on_run: OnRun,
}

/// Returns what `value` holds, as a tracked read.
fn read<T: Clone + 'static>(value: &RwSignal<Value<T>>) -> T {
    value.with(|value| match value {
        Value::Static(value) => value.clone(),
        Value::Dynamic(read) => read(),
    })
}

/// The commands of the app, each id once, which are the same only while
/// nothing built them again.
struct Commands(Rc<[Command]>);

impl PartialEq for Commands {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Returns `commands` without those whose id came before.
fn each_once(commands: Rc<[Command]>) -> Commands {
    let mut seen = HashSet::with_capacity(commands.len());
    let repeats = commands
        .iter()
        .filter(|command| !seen.insert(&command.choice.id))
        .count();
    if repeats == 0 {
        drop(seen);
        return Commands(commands);
    }
    seen.clear();
    let once = commands
        .iter()
        .filter(|command| seen.insert(&command.choice.id));
    Commands(once.cloned().collect())
}

/// Returns the rows of `commands` for `query`. `recent` holds the ids of the
/// commands used last with the heading over them.
fn rows(commands: &[Command], query: &str, recent: Option<(Rc<str>, Vec<String>)>) -> Vec<Row> {
    let (heading, recent) = recent.unwrap_or_default();
    let used = |command: &Command| {
        let Id::Name(id) = &command.choice.id else {
            return None;
        };
        recent.iter().position(|used| **used == **id)
    };
    let shown = |at: usize| Row::Choice(Rc::clone(&commands[at].choice));
    if !query.trim().is_empty() {
        let found = rank(query, commands.len(), |at, more| {
            let command = &commands[at];
            for words in [&command.section, &command.keywords, &command.choice.detail] {
                if !words.is_empty() {
                    more.push_str(words);
                    more.push(' ');
                }
            }
            (&*command.choice.title, used(command).is_some())
        });
        let mut rows: Vec<Row> = found.iter().map(|&at| shown(at)).collect();
        if commands.iter().any(|command| command.always) {
            let found: HashSet<usize> = found.into_iter().collect();
            let rest = (0..commands.len()).filter(|at| commands[*at].always && !found.contains(at));
            rows.extend(rest.map(shown));
        }
        return rows;
    }
    let mut lately: Vec<(usize, usize)> = Vec::new();
    let mut sections: Vec<(&Rc<str>, Vec<usize>)> = Vec::new();
    for (at, command) in commands.iter().enumerate() {
        if let Some(place) = used(command) {
            lately.push((place, at));
            continue;
        }
        let last = sections.last().map(|(name, _)| *name == &command.section);
        let known = if last == Some(true) {
            Some(sections.len() - 1)
        } else {
            sections
                .iter()
                .position(|(name, _)| *name == &command.section)
        };
        let known = known.unwrap_or_else(|| {
            sections.push((&command.section, Vec::new()));
            sections.len() - 1
        });
        sections[known].1.push(at);
    }
    lately.sort_unstable();
    let lately = lately.into_iter().map(|(_, at)| at).collect();
    let mut rows = Vec::with_capacity(commands.len() + sections.len() + 1);
    let groups = std::iter::once((&heading, lately)).chain(sections);
    for (place, (name, commands)) in groups.enumerate() {
        if !name.is_empty() && !commands.is_empty() {
            rows.push(Row::Heading(place, Rc::clone(name)));
        }
        rows.extend(commands.into_iter().map(shown));
    }
    rows
}

/// Creates a search field over the list of the `commands` that match what the
/// person types into `query`.
///
/// While `query` is empty, the list shows every command under the heading of
/// its [`section`](Command::section). Otherwise it shows the ones that match,
/// as [`fuzzy`](crate::fuzzy) ranks them, with the matched letters set off. A
/// match in the title counts more than one in the section, the detail or the
/// keywords. The first command is highlighted. Up, Down, Page Up, Page Down and
/// the pointer move the highlight, and Enter or a press runs the command. The
/// keyboard focus stays in the search field.
///
/// `commands` runs again when a signal it reads changes, also while the
/// palette shows. So entries can load in a [task](smudge_core::task) and come
/// in one after the other, and a [`resource`](smudge_core::task::resource)
/// that reads `query` can add the hits of a server. The highlight stays on the
/// command that the person moved it to, wherever that goes, and otherwise on
/// the best match. Rows whose command shows the same as before stay mounted.
/// Keep the commands in a signal of an `Rc` and return a clone of it, so only
/// a real change builds the list again. Only the rows that show are mounted,
/// so thousands of commands are fine. Of commands with the same id, the first
/// one counts.
///
/// The palette is an ordinary element. Put it into a [`modal`](crate::modal)
/// to open it over a page, or let it fill the window of a launcher with
/// [`autofocus_first`](Element::autofocus_first). It closes nothing by itself.
/// [`CommandPaletteExt::on_run`] tells when to.
///
/// The `command-palette` contains a `command-search` with a `mark`, a
/// `text-input` and a `spinner` while it is
/// [loading](CommandPaletteExt::loading), and a `listbox.filtered`. Its rows
/// are an `option-group` for a heading, an `option-empty` when nothing
/// matches, and an `option` for a command, with an `option-icon`, an
/// `option-title`, an `option-detail` and an `option-shortcut`. The
/// highlighted one matches `.active`, and `option-match` sets off the matched
/// letters.
///
/// Screen readers hear a combo box with a list box of options, and the
/// highlighted command as the keys move over it.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_widgets::{Command, CommandPaletteExt, command, command_palette, modal};
///
/// let open = RwSignal::new(false);
/// let commands: Rc<[Command]> = Rc::from([
///     command("file.new", "New file", || {}).section("File").shortcut("Ctrl+N"),
///     command("view.zoom", "Zoom in", || {}).section("View"),
/// ]);
/// let close = open.clone();
/// let palette = modal(open, move || {
///     let (commands, close) = (Rc::clone(&commands), close.clone());
///     command_palette(RwSignal::new(String::new()), move || Rc::clone(&commands))
///         .placeholder("Run a command")
///         .on_run(move |_| close.set(false))
/// });
/// ```
#[track_caller]
pub fn command_palette(
    query: RwSignal<String>,
    commands: impl Fn() -> Rc<[Command]> + 'static,
) -> Element<CommandPalette> {
    struct Typed;
    let config = Config {
        placeholder: crate::signal(Value::from(|| WidgetText::SEARCH.get())),
        empty: crate::signal(Value::from(|| WidgetText::NO_MATCHES.get())),
        loading: crate::signal(Value::Static(false)),
        recent: crate::signal(None),
        on_run: OnRun::default(),
    };
    let commands = smudge_core::hot::wrap(commands);
    let commands = ViewMemo::new(move || each_once(commands()));
    let choices = {
        let (commands, query, config) = (Rc::clone(&commands), query.clone(), config.clone());
        Choices::new(
            move || {
                let recent = config.recent.get();
                let recent = recent.map(|(heading, used)| (heading, used.get()));
                let mut rows =
                    commands.with(|Commands(all)| query.with(|query| rows(all, query, recent)));
                if rows.is_empty() && !read(&config.loading) {
                    rows.push(Row::Empty);
                }
                rows.into()
            },
            first,
        )
    };
    let run = {
        let config = config.clone();
        move |choice: &Choice| {
            let Id::Name(id) = &choice.id else {
                return;
            };
            let action = commands.read(|Commands(all)| {
                let picked = all.iter().find(|command| command.choice.id == choice.id);
                picked.map(|command| Rc::clone(&command.run))
            });
            if let Some((_, recent)) = config.recent.read(Clone::clone) {
                recent.update(|recent| {
                    recent.retain(|used| **used != **id);
                    recent.insert(0, id.to_string());
                    recent.truncate(RECENT);
                });
            }
            let on_run = config.on_run.take();
            if let Some(mut handler) = on_run {
                handler(id);
                config.on_run.borrow_mut().get_or_insert(handler);
            }
            if let Some(action) = action {
                action();
            }
        }
    };
    let run = Rc::new(run);
    let (keys, enter) = (choices.clone(), Rc::clone(&run));
    let (typed, typing) = (query.clone(), choices.clone());
    let focus = choices.typing.clone();
    let (placeholder, loading) = (config.placeholder.clone(), config.loading.clone());
    let empty: Rc<dyn Fn() -> String> = {
        let empty = config.empty.clone();
        Rc::new(move || read(&empty))
    };
    let field = text_input(query.clone())
        .placeholder(move || read(&placeholder))
        .role(Role::ComboBox)
        .accessible_expanded(true)
        .on_focus_within(move |inside| focus.set(inside))
        .bind(
            Typed,
            move || {
                typed.with(|_| ());
                typing.restart();
            },
            |_, ()| Dirty::Clean,
        )
        .on_key_first(move |event| {
            if !event.pressed {
                return Handled::No;
            }
            if event.key == Key::Enter {
                if let Some(choice) = keys.active().filter(|_| !event.repeat) {
                    enter(&choice);
                }
                return Handled::Yes;
            }
            if keys.step(event) {
                Handled::Yes
            } else {
                Handled::No
            }
        });
    let field = choices.announce(field, || true, Rc::clone(&empty));
    let list = choices.list(
        ROW,
        move |title| query.with(|query| fuzzy::matches(query, title).unwrap_or_default()),
        None,
        move |choice| run(choice),
        empty,
    );
    Element::new(CommandPalette { config })
        .style_name("command-palette")
        .default_stylesheet(crate::default_stylesheet())
        .default_stylesheet(crate::choices::stylesheet())
        .role(Role::Group)
        .child(
            row()
                .style_name("command-search")
                .child(mark(Shape::Search))
                .child(field)
                .child(show(move || read(&loading), spinner)),
        )
        .child(list)
}

/// Configures a [`command_palette`].
pub trait CommandPaletteExt: Sized {
    /// Sets the text of the empty search field, which also names it for a
    /// screen reader. It is `Search` by default.
    fn placeholder(self, text: impl Into<Value<String>>) -> Self;

    /// Sets the text of the list while no command matches, which a screen
    /// reader hears too. It is `No matches` by default.
    fn empty_text(self, text: impl Into<Value<String>>) -> Self;

    /// Shows a spinner in the search field while `loading` reads `true`, and
    /// leaves out the text for an empty list until then.
    ///
    /// ```
    /// use std::rc::Rc;
    ///
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::task::{ResourceState, resource};
    /// use smudge_widgets::{Command, CommandPaletteExt, command, command_palette};
    ///
    /// async fn search(query: String) -> Result<Vec<String>, String> {
    ///     Ok(vec![format!("{query} on the web")])
    /// }
    ///
    /// let build = || {
    ///     let query = RwSignal::new(String::new());
    ///     let typed = query.clone();
    ///     let hits = resource(move || typed.get(), search);
    ///     let found = hits.clone();
    ///     command_palette(query, move || {
    ///         let hits = found.latest().unwrap_or_default();
    ///         let hits = hits.into_iter();
    ///         hits.map(|hit| command(hit.as_str(), hit.as_str(), || {}).always_shown())
    ///             .collect::<Rc<[Command]>>()
    ///     })
    ///     .loading(move || {
    ///         matches!(hits.state(), ResourceState::Loading | ResourceState::Refreshing)
    ///     })
    /// };
    /// ```
    fn loading(self, loading: impl Into<Value<bool>>) -> Self;

    /// Shows the commands whose ids `recent` holds first under `heading`,
    /// while the query is empty, and puts the id of each command that runs at
    /// the front. It keeps the last eight.
    ///
    /// Among equal matches, a recent command comes first. Save the signal to
    /// keep the commands across restarts. Ids without a command are left alone
    /// and show nothing.
    fn recent(self, heading: impl Into<Rc<str>>, recent: RwSignal<Vec<String>>) -> Self;

    /// Runs `handler` with the id of the command that the person picked, just
    /// before the command runs, to close the dialog around the palette for
    /// example.
    ///
    /// What the command starts under its owner, such as a task, ends with the
    /// palette when that closes. Start work that has to go on from the view
    /// that stays.
    fn on_run(self, handler: impl FnMut(&str) + 'static) -> Self;
}

impl CommandPaletteExt for Element<CommandPalette> {
    fn placeholder(self, text: impl Into<Value<String>>) -> Self {
        struct Placeholder;
        self.bind(Placeholder, Value::Static(text.into()), |palette, text| {
            palette.config.placeholder.set(text);
            Dirty::Clean
        })
    }

    fn empty_text(self, text: impl Into<Value<String>>) -> Self {
        struct EmptyText;
        self.bind(EmptyText, Value::Static(text.into()), |palette, text| {
            palette.config.empty.set(text);
            Dirty::Clean
        })
    }

    fn loading(self, loading: impl Into<Value<bool>>) -> Self {
        struct Loading;
        self.bind(
            Loading,
            Value::Static(loading.into()),
            |palette, loading| {
                palette.config.loading.set(loading);
                Dirty::Clean
            },
        )
    }

    fn recent(self, heading: impl Into<Rc<str>>, recent: RwSignal<Vec<String>>) -> Self {
        struct Lately;
        let recent = Value::Static((heading.into(), recent));
        self.bind(Lately, recent, |palette, recent| {
            palette.config.recent.set(Some(recent));
            Dirty::Clean
        })
    }

    fn on_run(self, handler: impl FnMut(&str) + 'static) -> Self {
        struct Runs;
        let handler: OnRun = Rc::new(RefCell::new(Some(Box::new(handler))));
        self.bind(Runs, Value::Static(handler), |palette, handler| {
            *palette.config.on_run.borrow_mut() = handler.take();
            Dirty::Clean
        })
    }
}
