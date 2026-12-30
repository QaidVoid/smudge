//! What an input method types, which is another program that gets the keys first.
//!
//! Its messages are not trusted: one that makes no sense is dropped, and what it can make
//! the app remember has a bound.

use std::collections::VecDeque;

use super::Shell;
use super::keyboard::Stroke;
use super::xim::{self, Key, Names, Said, Step};
use smudge_core::diagnostics::warn;
use smudge_core::editor::FocusGeneration;
use smudge_core::geometry::Rect;
use smudge_core::input::InputEvent;
use smudge_core::tree::WidgetId;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
    PropMode, Window,
};
use x11rb::wrapper::ConnectionExt as _;

/// The most bytes of a message, whose length has 16 bits and counts four bytes each.
const LONGEST: u32 = 4 * 0x1_0000;

/// How many bytes a message without a property holds.
const SHORT: usize = 20;

/// How many keys wait for the input method.
const KEYS: usize = 64;

/// How many properties take turns to carry the messages to the input method. Each key that
/// waits can have its own.
const CARRIERS: usize = KEYS;

/// The most characters of a composed text.
const COMPOSED: usize = 4096;

/// The stay of the focus on a field.
pub(super) type Stay = (WidgetId, FocusGeneration);

/// The input method of the app.
#[derive(Default)]
pub(super) struct Typing {
    /// Whether the app has looked for it, which it does for its first text field.
    looked: bool,
    method: Option<Method>,
    /// The keys that the input method has or gets, the oldest one first.
    keys: VecDeque<Waiting>,
}

/// A key that the input method may use.
struct Waiting {
    stroke: Stroke,
    /// Whether the input method knows it.
    sent: bool,
}

/// An input method that runs.
struct Method {
    /// The window that takes its messages. Before it `answers`, that is the `owner` of its
    /// name.
    peer: Window,
    owner: Window,
    answers: bool,
    carriers: Vec<Atom>,
    /// How many messages went through the carriers.
    carried: usize,
    id: u16,
    /// The numbers of what a context can be told.
    names: Names,
    /// How it shows composed text, which is known once it is ready.
    style: Option<u32>,
    context: Option<Context>,
}

/// A field, as the input method knows it.
struct Context {
    window: Window,
    stay: Option<Stay>,
    /// Missing until the input method has made it.
    id: Option<u16>,
    /// Whether its field has the keyboard.
    focused: bool,
    /// Whether the app gave up the composition, so that a new context has to follow.
    stale: bool,
    spot: (i16, i16),
    composed: Composed,
}

/// The text that is being composed.
#[derive(Debug, Default, PartialEq)]
struct Composed {
    /// The characters, and whether each one stands out, as those do that are converted.
    text: Vec<(char, bool)>,
    caret: usize,
    hides_caret: bool,
}

impl Composed {
    /// Puts `new` with its `marks` in place of `count` characters from `first` on, and the
    /// caret at `caret`.
    fn replace(&mut self, first: i32, count: i32, new: &str, marks: &[bool], caret: i32) {
        let length = self.text.len();
        let first = at(first).min(length);
        let end = first.saturating_add(at(count)).min(length);
        let marks = marks.iter().copied().chain(std::iter::repeat(false));
        let new = new.chars().take(COMPOSED).zip(marks);
        self.text.splice(first..end, new);
        self.text.truncate(COMPOSED);
        self.caret = at(caret).min(self.text.len());
    }

    /// Moves the caret, and returns where it is then.
    fn move_caret(&mut self, position: i32, step: Step) -> u32 {
        self.caret = match step {
            Step::To => at(position),
            Step::Forward => self.caret + 1,
            Step::Backward => self.caret.saturating_sub(1),
            Step::Start => 0,
            Step::End => self.text.len(),
            Step::Other => self.caret,
        };
        self.caret = self.caret.min(self.text.len());
        self.caret as u32
    }

    /// Returns the range that stands out, or where the caret is without one.
    fn cursor(&self) -> Option<(usize, usize)> {
        let mut parts = self.text.chunk_by(|(_, one), (_, next)| one == next);
        let bytes = |part: &[(char, bool)]| part.iter().map(|(one, _)| one.len_utf8()).sum();
        let mut start = 0;
        let marked = parts.find_map(|part| {
            let length: usize = bytes(part);
            let range = (start, start + length);
            start = range.1;
            part[0].1.then_some(range)
        });
        let caret = || {
            let shows = !self.text.is_empty() && !self.hides_caret;
            shows.then(|| bytes(&self.text[..self.caret]))
        };
        marked.or_else(|| caret().map(|caret| (caret, caret)))
    }

    fn input(&self) -> InputEvent {
        InputEvent::ImePreedit {
            text: self.text.iter().map(|(one, _)| one).collect(),
            cursor: self.cursor(),
        }
    }
}

/// Returns `number` as a place in a text.
fn at(number: i32) -> usize {
    usize::try_from(number).unwrap_or(0)
}

/// Returns the input method that `modifiers` names, which is what `XMODIFIERS` holds.
fn named(modifiers: &str) -> Option<&str> {
    let (_, name) = modifiers.split_once("@im=")?;
    let name = name.split('@').next().unwrap_or_default();
    (!["", "none", "local"].contains(&name) && name.len() < 256).then_some(name)
}

/// Returns the language that the input method opens for.
fn locale() -> String {
    let set = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter();
    let set = set.filter_map(|name| std::env::var(name).ok());
    let set = set.into_iter().find(|value| !value.is_empty());
    let name = set.as_deref().and_then(|set| set.split(['.', '@']).next());
    let name = name.filter(|name| !["", "C", "POSIX"].contains(name));
    let name = name.filter(|name| name.is_ascii() && name.len() <= xim::LONGEST_NAME);
    name.unwrap_or("en_US").to_owned()
}

/// Returns the text that `bytes` encode.
fn decode(bytes: &[u8]) -> Option<String> {
    // The decoder expects only seven bits of each byte after the names of these sets.
    let mut parts = bytes.split(|byte| *byte == 0x1b).skip(1);
    if parts.any(|part| part.starts_with(b"$(") && !part.is_ascii()) {
        return None;
    }
    xim_ctext::compound_text_to_utf8(bytes).ok()
}

impl Method {
    /// Returns the context while the input method has made it, with the numbers that name
    /// it.
    fn made(&mut self) -> Option<((u16, u16), &mut Context)> {
        let context = self.context.as_mut()?;
        Some(((self.id, context.id?), context))
    }

    /// Returns the context `id` if the app still wants to hear of it.
    fn heard(&mut self, id: u16) -> Option<&mut Context> {
        let ((_, own), context) = self.made()?;
        (own == id && !context.stale).then_some(context)
    }
}

impl Shell {
    /// Returns whether an input method is chosen for X11 apps.
    pub(super) fn has_input_method(&self) -> bool {
        std::env::var("XMODIFIERS").is_ok_and(|value| named(&value).is_some())
    }

    /// Calls the input method that the user chose, if it runs and is not `known`.
    fn call_method(&self, known: Option<Method>) -> Option<Method> {
        let modifiers = std::env::var("XMODIFIERS").ok()?;
        let name = format!("@server={}", named(&modifiers)?);
        let own = self.exchange()?;
        let connection = &self.connection;
        let name = connection.intern_atom(false, name.as_bytes()).ok()?;
        let carriers: Vec<_> = (0..CARRIERS)
            .filter_map(|at| {
                let name = format!("_XIM_DATA_{at}");
                connection.intern_atom(false, name.as_bytes()).ok()
            })
            .collect();
        let owner = connection.get_selection_owner(name.reply().ok()?.atom);
        let peer = owner.ok()?.reply().ok()?.owner;
        let carriers = carriers.into_iter().filter_map(|name| name.reply().ok());
        let method = Method {
            peer,
            owner: peer,
            answers: false,
            carriers: carriers.map(|name| name.atom).collect(),
            carried: 0,
            id: 0,
            names: Names::default(),
            style: None,
            context: None,
        };
        if known.as_ref().is_some_and(|known| known.owner == peer) {
            return known;
        }
        if peer == x11rb::NONE || method.carriers.is_empty() {
            return None;
        }
        self.follow_peer(peer);
        let call = ClientMessageEvent::new(32, peer, self.atoms._XIM_XCONNECT, [own, 0, 0, 0, 0]);
        let _ = connection.send_event(false, peer, EventMask::NO_EVENT, call);
        Some(method)
    }

    /// Asks the server to tell when the window of the input method is gone.
    fn follow_peer(&self, peer: Window) {
        let hears = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        let _ = self.connection.change_window_attributes(peer, &hears);
    }

    /// Sends the message `bytes` to the input method.
    fn ask(&self, method: &mut Method, mut bytes: Vec<u8>) {
        let connection = &self.connection;
        let kind = self.atoms._XIM_PROTOCOL;
        let message = if bytes.len() <= SHORT {
            bytes.resize(SHORT, 0);
            let mut short = [0_u8; SHORT];
            short.copy_from_slice(&bytes);
            ClientMessageEvent::new(8, method.peer, kind, short)
        } else {
            let carrier = method.carriers[method.carried % method.carriers.len()];
            method.carried = method.carried.wrapping_add(1);
            let (mode, string) = (PropMode::APPEND, AtomEnum::STRING);
            let _ = connection.change_property8(mode, method.peer, carrier, string, &bytes);
            let length = bytes.len() as u32;
            ClientMessageEvent::new(32, method.peer, kind, [length, carrier, 0, 0, 0])
        };
        let _ = connection.send_event(false, method.peer, EventMask::NO_EVENT, message);
    }

    /// Takes `event` if it is from the input method.
    pub(super) fn hear_method(&self, event: &ClientMessageEvent) -> bool {
        let atoms = &self.atoms;
        let kinds = [atoms._XIM_PROTOCOL, atoms._XIM_XCONNECT];
        if !kinds.contains(&event.type_) || !self.is_exchange(event.window) {
            return false;
        }
        if event.type_ == atoms._XIM_XCONNECT {
            self.connect_method(event);
        } else if event.format == 8 {
            self.hear_messages(&event.data.as_data8());
        } else if event.format == 32 {
            let [_, carrier, ..] = event.data.as_data32();
            let connection = &self.connection;
            let kind = AtomEnum::ANY;
            let sent = connection.get_property(true, event.window, carrier, kind, 0, LONGEST / 4);
            if let Some(sent) = sent.ok().and_then(|sent| sent.reply().ok()) {
                self.hear_messages(&sent.value);
            }
        }
        true
    }

    /// Takes the window that the input method talks through.
    fn connect_method(&self, event: &ClientMessageEvent) {
        let mut typing = self.typing.borrow_mut();
        let Some(method) = typing.method.as_mut().filter(|method| !method.answers) else {
            return;
        };
        if event.format != 32 {
            return;
        }
        method.peer = event.data.as_data32()[0];
        method.answers = true;
        self.follow_peer(method.peer);
        self.ask(method, xim::connect());
    }

    fn hear_messages(&self, bytes: &[u8]) {
        let mut typing = self.typing.borrow_mut();
        for said in xim::messages(bytes).filter_map(xim::read) {
            self.hear_said(&mut typing, said);
        }
    }

    /// Does what the input method asks for.
    fn hear_said(&self, typing: &mut Typing, said: Said) {
        let Some(method) = typing.method.as_mut().filter(|method| method.answers) else {
            return;
        };
        let id = method.id;
        match said {
            Said::Connected => self.ask(method, xim::open(&locale())),
            Said::Opened {
                method: id,
                styles,
                names,
            } => {
                method.id = id;
                method.names = names;
                self.ask(method, xim::choose_encoding(id));
                match styles {
                    Some(styles) => self.ask(method, xim::ask_for_styles(id, styles)),
                    None => method.style = Some(xim::PLAIN),
                }
            }
            Said::Style(style) => method.style = Some(style),
            Said::ContextMade(made) => {
                let Some(context) = method.context.as_mut().filter(|own| own.id.is_none()) else {
                    return;
                };
                context.id = Some(made);
                self.focus_method(method, true);
                for key in typing.keys.iter_mut().filter(|key| !key.sent) {
                    key.sent = true;
                    self.pass(method, &key.stroke);
                }
            }
            Said::Refused(detail) => {
                let makes = method.context.as_ref().is_some_and(|own| own.id.is_none());
                if method.style.is_none() || makes {
                    let detail: String = detail.chars().take(200).collect();
                    warn(&format!(
                        "the input method does not work, so the keys type by themselves: {detail:?}"
                    ));
                    self.lose_method(typing);
                }
            }
            Said::Key {
                context,
                waits,
                key,
            } => {
                if waits {
                    self.ask(method, xim::agree((id, context)));
                }
                self.return_key(typing, &key);
            }
            Said::Sync(context) => self.ask(method, xim::agree((id, context))),
            Said::Typed {
                context,
                waits,
                text,
                keysym,
            } => {
                if waits {
                    self.ask(method, xim::agree((id, context)));
                }
                let of_key = || Some(kbvm::Keysym(keysym?).char()?.to_string());
                let text = decode(&text).filter(|text| !text.is_empty());
                if let Some(context) = method.heard(context)
                    && let Some(text) = text.or_else(of_key)
                {
                    self.tell(context.window, InputEvent::ImeCommit { text });
                }
            }
            Said::CompositionStarts(context) => {
                self.ask(method, xim::allow_composition((id, context)));
            }
            Said::Composed {
                context,
                caret,
                first,
                count,
                text,
                marks,
            } => {
                if let Some(context) = method.heard(context)
                    && let Some(text) = decode(&text)
                {
                    let composed = &mut context.composed;
                    composed.replace(first, count, &text, &marks, caret);
                    self.tell(context.window, context.composed.input());
                }
            }
            Said::Caret {
                context: about,
                position,
                step,
                hides,
            } => {
                if let Some(context) = method.heard(about) {
                    context.composed.hides_caret = hides;
                    let caret = context.composed.move_caret(position, step);
                    self.tell(context.window, context.composed.input());
                    self.ask(method, xim::tell_caret((id, about), caret));
                }
            }
            Said::CompositionEnds(context) => {
                if let Some(context) = method.heard(context) {
                    self.drop_composition(context);
                }
            }
        }
    }

    /// Forgets the composed text of `context`, and lets the app forget it as well.
    fn drop_composition(&self, context: &mut Context) {
        if std::mem::take(&mut context.composed) != Composed::default() {
            self.tell(context.window, Composed::default().input());
        }
    }

    /// Tells the input method whether the field of its context has the keyboard.
    fn focus_method(&self, method: &mut Method, focused: bool) {
        if let Some((about, context)) = method.made() {
            context.focused = focused;
            if !focused {
                self.drop_composition(context);
            }
            self.ask(method, xim::focus_context(about, focused));
        }
    }

    /// Lets the input method follow the field that has the keyboard, which is in `window`
    /// if there is one, and looks for an input method when the first field has it.
    pub(super) fn follow_field(&self, window: Option<Window>, stay: Option<Stay>) {
        let window = window.and_then(|window| self.window(window));
        let wanted = window.and_then(|window| Some((window.id()?, window.field_spot()?)));
        let mut typing = self.typing.borrow_mut();
        if wanted.is_some() && !std::mem::replace(&mut typing.looked, true) {
            typing.method = self.call_method(typing.method.take());
        }
        let Some(method) = &mut typing.method else {
            return;
        };
        let Some(style) = method.style else {
            return;
        };
        if let Some((about, context)) = method.made() {
            let field = self.window(context.window);
            let has_field = field.is_some_and(|window| window.field_spot().is_some());
            let moves =
                wanted.is_some_and(|(window, _)| (window, stay) != (context.window, context.stay));
            if context.stale || !has_field || moves {
                self.drop_composition(context);
                method.context = None;
                self.ask(method, xim::end_context(about));
            }
        }
        if method.context.is_some() {
            return self.follow_caret(method, wanted.map(|(_, spot)| spot));
        }
        let Some((window, spot)) = wanted else {
            return;
        };
        let request = xim::make_context(method.id, &method.names, style, window, spot);
        method.context = Some(Context {
            window,
            stay,
            id: None,
            focused: true,
            stale: false,
            spot,
            composed: Composed::default(),
        });
        self.ask(method, request);
    }

    /// Tells the input method where the caret is now, or that the field lost the
    /// keyboard.
    fn follow_caret(&self, method: &mut Method, spot: Option<(i16, i16)>) {
        let names = method.names;
        let Some((about, context)) = method.made() else {
            return;
        };
        let changes = spot.is_some() != context.focused;
        if let Some(spot) = spot.filter(|spot| *spot != context.spot) {
            context.spot = spot;
            self.ask(method, xim::move_context(about, &names, spot));
        }
        if changes {
            self.focus_method(method, spot.is_some());
        }
    }

    /// Notes that the field of `window` gave up its composition.
    pub(super) fn end_composition(&self, window: Window) {
        let mut typing = self.typing.borrow_mut();
        let context = typing.method.as_mut();
        let context = context.and_then(|method| method.context.as_mut());
        if let Some(context) = context.filter(|context| context.window == window) {
            context.stale = true;
            context.composed = Composed::default();
        }
    }

    /// Hands `stroke` to the input method, or returns it if that does not want any keys.
    pub(super) fn offer_key(&self, stroke: Stroke) -> Option<Stroke> {
        let mut typing = self.typing.borrow_mut();
        let typing = &mut *typing;
        let context = typing.method.as_ref().and_then(|own| own.context.as_ref());
        let Some(context) = context.filter(|context| context.focused) else {
            return Some(stroke);
        };
        let sent = context.id.is_some();
        if typing.keys.len() == KEYS && typing.keys.front().is_some_and(|key| !key.sent) {
            warn("the input method does not answer, so the keys type by themselves");
            self.lose_method(typing);
            return Some(stroke);
        }
        if typing.keys.len() == KEYS {
            typing.keys.pop_front();
        }
        if sent && let Some(method) = &mut typing.method {
            self.pass(method, &stroke);
        }
        typing.keys.push_back(Waiting { stroke, sent });
        None
    }

    /// Sends `stroke` to the input method.
    fn pass(&self, method: &mut Method, stroke: &Stroke) {
        if let Some((about, context)) = method.made() {
            let key = Key {
                pressed: stroke.pressed,
                key: stroke.key,
                time: stroke.time,
                root: self.root,
                window: context.window,
                state: stroke.state(),
            };
            self.ask(method, xim::pass_key(about, &key));
        }
    }

    /// Lets the app hear of `back`, which the input method has no use for or made up
    /// itself. It used the keys from before.
    fn return_key(&self, typing: &mut Typing, back: &Key) {
        let is_it = |key: &Waiting| {
            key.sent && (key.stroke.key, key.stroke.pressed) == (back.key, back.pressed)
        };
        let keys = &mut typing.keys;
        let exact = |key: &Waiting| is_it(key) && key.stroke.time == back.time;
        let at = keys.iter().position(exact);
        if let Some(at) = at.or_else(|| keys.iter().position(is_it)) {
            if let Some(key) = keys.drain(..=at).next_back() {
                self.type_stroke(&key.stroke);
            }
            return;
        }
        let context = typing.method.as_ref().and_then(|own| own.context.as_ref());
        if let Some(context) = context.filter(|context| context.focused) {
            let made = Stroke::made_up(context.window, back.key, back.state, back.pressed);
            self.type_stroke(&made);
        }
    }

    /// Goes on without the input method, which has the keys that it was sent.
    fn lose_method(&self, typing: &mut Typing) {
        if let Some(mut method) = typing.method.take()
            && let Some(context) = &mut method.context
        {
            self.drop_composition(context);
        }
        for key in typing.keys.drain(..).filter(|key| !key.sent) {
            self.type_stroke(&key.stroke);
        }
    }

    /// Notes that the window `id` of another program is gone.
    pub(super) fn forget_method(&self, id: Window) {
        let mut typing = self.typing.borrow_mut();
        if typing.method.as_ref().is_some_and(|own| own.peer == id) {
            self.lose_method(&mut typing);
        }
    }

    /// Looks for the input method again, because another one started.
    pub(super) fn seek_method(&self) {
        let mut typing = self.typing.borrow_mut();
        if typing.method.as_ref().is_none_or(|own| own.style.is_none()) {
            typing.looked = false;
        }
    }
}

/// Returns the point under the caret in `area`, in physical pixels of the window.
pub(super) fn spot(area: Rect, scale: f32) -> (i16, i16) {
    ((area.x0 * scale) as i16, (area.y1 * scale) as i16)
}

#[cfg(test)]
#[path = "ime_tests.rs"]
mod tests;
