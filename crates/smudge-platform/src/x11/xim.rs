//! The messages between an app and an input method on X11.

use x11rb::protocol::xproto::Window;

/// The most bytes of a text that the app sends.
pub(super) const LONGEST_NAME: usize = 255;

/// The kinds of messages that go both ways, by their numbers.
const FORWARD_EVENT: u8 = 60;

/// How the input method can show the text that is composed.
const PREEDIT_CALLBACKS: u32 = 1 << 1;
const PREEDIT_NOTHING: u32 = 1 << 3;
const PREEDIT_NONE: u32 = 1 << 4;
const STATUS_NOTHING: u32 = 1 << 10;
const STATUS_NONE: u32 = 1 << 11;

/// The looks of a character that stands out, which are reversed colors and a highlight.
const STANDS_OUT: u32 = 1 | 1 << 2;

/// The styles that an app can work with, the best one first.
const STYLES: [u32; 4] = [
    PREEDIT_CALLBACKS | STATUS_NOTHING,
    PREEDIT_CALLBACKS | STATUS_NONE,
    PLAIN,
    PREEDIT_NONE | STATUS_NONE,
];

/// The style in which the input method shows the composed text itself.
pub(super) const PLAIN: u32 = PREEDIT_NOTHING | STATUS_NOTHING;

/// What an input method says.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    Connected,
    Opened {
        method: u16,
        /// The number of the list with its styles.
        styles: Option<u16>,
        names: Names,
    },
    /// The best style that it offers.
    Style(u32),
    ContextMade(u16),
    Refused(String),
    /// A key that it has no use for or made up.
    Key {
        context: u16,
        waits: bool,
        key: Key,
    },
    Sync(u16),
    /// Finished text in its encoding, or the number of a character.
    Typed {
        context: u16,
        waits: bool,
        text: Vec<u8>,
        keysym: Option<u32>,
    },
    CompositionStarts(u16),
    /// `text` comes in place of `count` characters from `first` on. `marks` says which of
    /// its characters stand out, and can be shorter.
    Composed {
        context: u16,
        caret: i32,
        first: i32,
        count: i32,
        text: Vec<u8>,
        marks: Vec<bool>,
    },
    Caret {
        context: u16,
        position: i32,
        step: Step,
        hides: bool,
    },
    CompositionEnds(u16),
}

/// How the caret moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Forward,
    Backward,
    Start,
    End,
    To,
    /// A move that means nothing in a single line.
    Other,
}

/// A key event in the form of the server.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Key {
    pub(super) pressed: bool,
    pub(super) key: u8,
    pub(super) time: u32,
    pub(super) root: Window,
    pub(super) window: Window,
    pub(super) state: u16,
}

/// The numbers of what a context is told, of those that the input method knows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Names {
    style: Option<u16>,
    client: Option<u16>,
    focus: Option<u16>,
    preedit: Option<u16>,
    spot: Option<u16>,
}

/// Returns each message in `bytes`. What is cut off at the end is none.
pub(super) fn messages(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let [kind, _, low, high, ..] = *bytes else {
            return None;
        };
        let length = usize::from(u16::from_ne_bytes([low, high])) * 4 + 4;
        let (message, rest) = bytes.split_at_checked(length)?;
        bytes = rest;
        (kind != 0).then_some(message)
    })
}

/// What is left of a message.
struct Reader<'a> {
    whole: usize,
    left: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(left: &'a [u8]) -> Reader<'a> {
        Reader {
            whole: left.len(),
            left,
        }
    }

    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, left) = self.left.split_at_checked(count)?;
        self.left = left;
        Some(taken)
    }

    fn short(&mut self) -> Option<u16> {
        let (taken, left) = self.left.split_first_chunk()?;
        self.left = left;
        Some(u16::from_ne_bytes(*taken))
    }

    fn long(&mut self) -> Option<u32> {
        let (taken, left) = self.left.split_first_chunk()?;
        self.left = left;
        Some(u32::from_ne_bytes(*taken))
    }

    fn number(&mut self) -> Option<i32> {
        self.long().map(u32::cast_signed)
    }

    /// Returns bytes behind their length, and skips to the next multiple of four.
    fn counted(&mut self) -> Option<&'a [u8]> {
        let length = self.short()?;
        let taken = self.bytes(length.into())?;
        let filler = (self.whole - self.left.len()).wrapping_neg() % 4;
        self.left = self.left.get(filler..).unwrap_or_default();
        Some(taken)
    }

    /// Returns which characters stand out, from the looks of each one.
    fn marks(&mut self) -> Option<Vec<bool>> {
        let (length, _filler) = (self.short()?, self.short()?);
        let (looks, _) = self.bytes(length.into())?.as_chunks();
        let stands_out = |look: &[u8; 4]| u32::from_ne_bytes(*look) & STANDS_OUT != 0;
        Some(looks.iter().map(stands_out).collect())
    }

    /// Returns the number of each name in a list of `length` bytes.
    fn names(&mut self, length: u16) -> Option<Vec<(u16, &'a [u8])>> {
        let mut list = Reader::new(self.bytes(length.into())?);
        let mut names = Vec::new();
        while !list.left.is_empty() {
            let (number, _kind) = (list.short()?, list.short()?);
            names.push((number, list.counted()?));
        }
        Some(names)
    }
}

/// Returns what `message` says, or `None` for one that the app does not know or that is
/// broken.
pub(super) fn read(message: &[u8]) -> Option<Said> {
    let (head, body) = message.split_first_chunk::<4>()?;
    let kind = head[0];
    let mut body = Reader::new(body);
    if kind == 2 {
        return Some(Said::Connected);
    }
    let method = body.short()?;
    if kind == 31 {
        let length = body.short()?;
        let own = body.names(length)?;
        let (length, _unused) = (body.short()?, body.short()?);
        let contexts = body.names(length)?;
        let find = |names: &[(u16, &[u8])], wanted: &str| {
            let found = names.iter().find(|(_, name)| *name == wanted.as_bytes());
            found.map(|(number, _)| *number)
        };
        return Some(Said::Opened {
            method,
            styles: find(&own, "queryInputStyle"),
            names: Names {
                style: find(&contexts, "inputStyle"),
                client: find(&contexts, "clientWindow"),
                focus: find(&contexts, "focusWindow"),
                preedit: find(&contexts, "preeditAttributes"),
                spot: find(&contexts, "spotLocation"),
            },
        });
    }
    if kind == 45 {
        let (_length, _number) = (body.short()?, body.short()?);
        return Some(Said::Style(best_style(body.counted()?)));
    }
    let context = body.short()?;
    Some(match kind {
        20 => {
            let (_valid, _code) = (body.short()?, body.short()?);
            let (length, _kind) = (body.short()?, body.short()?);
            let detail = body.bytes(length.into())?;
            Said::Refused(String::from_utf8_lossy(detail).into_owned())
        }
        51 => Said::ContextMade(context),
        FORWARD_EVENT => {
            let (flags, _serial) = (body.short()?, body.short()?);
            let head = body.bytes(4)?;
            let (time, root, window) = (body.long()?, body.long()?, body.long()?);
            let _child_and_places = body.bytes(12)?;
            Said::Key {
                context,
                waits: flags & 1 != 0,
                key: Key {
                    pressed: head[0] & 0x7f == 2,
                    key: head[1],
                    time,
                    root,
                    window,
                    state: body.short()?,
                },
            }
        }
        61 => Said::Sync(context),
        63 => {
            let flags = body.short()?;
            let mut keysym = None;
            if flags & 4 != 0 {
                let _unused = body.short()?;
                keysym = body.long();
            }
            let has_text = flags & 2 != 0;
            let text = if has_text { body.counted()? } else { &[] };
            Said::Typed {
                context,
                waits: flags & 1 != 0,
                text: text.to_vec(),
                keysym,
            }
        }
        73 => Said::CompositionStarts(context),
        75 => {
            let (caret, first, count) = (body.number()?, body.number()?, body.number()?);
            let missing = body.long()?;
            let text = if missing & 1 == 0 {
                body.counted()?
            } else {
                &[]
            };
            let marks = if missing == 0 { body.marks() } else { None };
            Said::Composed {
                context,
                caret,
                first,
                count,
                text: text.to_vec(),
                marks: marks.unwrap_or_default(),
            }
        }
        76 => Said::Caret {
            context,
            position: body.number()?,
            step: match body.long()? {
                0 => Step::Forward,
                1 => Step::Backward,
                8 => Step::Start,
                9 => Step::End,
                10 => Step::To,
                _ => Step::Other,
            },
            hides: body.long()? == 0,
        },
        78 => Said::CompositionEnds(context),
        _ => return None,
    })
}

/// Returns the best style of those that `offer` lists.
fn best_style(offer: &[u8]) -> u32 {
    let (offered, _) = offer.get(4..).unwrap_or_default().as_chunks();
    let offers = |style: &u32| offered.contains(&style.to_ne_bytes());
    STYLES.into_iter().find(offers).unwrap_or(PLAIN)
}

/// A message or a part of one that the app writes.
struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8) -> Writer {
        Writer(vec![kind, 0, 0, 0])
    }

    /// Starts a message about a context of an input method.
    fn about(kind: u8, (method, context): (u16, u16)) -> Writer {
        Writer::new(kind).short(method).short(context)
    }

    fn bytes(mut self, bytes: &[u8]) -> Writer {
        self.0.extend_from_slice(bytes);
        self
    }

    fn short(self, number: u16) -> Writer {
        self.bytes(&number.to_ne_bytes())
    }

    fn long(self, number: u32) -> Writer {
        self.bytes(&number.to_ne_bytes())
    }

    /// Fills up to the next multiple of four.
    fn fill(mut self) -> Writer {
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }

    /// Writes `value` for the thing that is numbered `name`, unless that has no number.
    fn attribute(self, name: Option<u16>, value: &[u8]) -> Writer {
        let Some(name) = name else {
            return self;
        };
        self.short(name)
            .short(value.len() as u16)
            .bytes(value)
            .fill()
    }

    fn end(self) -> Vec<u8> {
        let Writer(mut bytes) = self.fill();
        let length = (bytes.len() / 4 - 1) as u16;
        bytes[2..4].copy_from_slice(&length.to_ne_bytes());
        bytes
    }
}

impl Names {
    /// Writes the place where the input method puts its own window.
    fn place(&self, message: Writer, (x, y): (i16, i16)) -> Writer {
        let point = [x.to_ne_bytes(), y.to_ne_bytes()].concat();
        let Writer(list) = Writer(Vec::new()).attribute(self.spot, &point);
        message.attribute(self.preedit, &list)
    }
}

/// Says hello, without a secret to prove anything with.
pub(super) fn connect() -> Vec<u8> {
    let order = if cfg!(target_endian = "big") {
        b"B\0"
    } else {
        b"l\0"
    };
    Writer::new(1).bytes(order).short(1).short(0).short(0).end()
}

/// Opens the input method for the language `locale`, which has at most
/// [`LONGEST_NAME`] bytes.
pub(super) fn open(locale: &str) -> Vec<u8> {
    let message = Writer::new(30).bytes(&[locale.len() as u8]);
    message.bytes(locale.as_bytes()).end()
}

/// Asks for text in the encoding that every input method knows.
pub(super) fn choose_encoding(method: u16) -> Vec<u8> {
    let name = b"\x0dCOMPOUND_TEXT";
    let message = Writer::new(38).short(method).short(name.len() as u16);
    message.bytes(name).fill().short(0).short(0).end()
}

/// Asks for the list that is numbered `styles`.
pub(super) fn ask_for_styles(method: u16, styles: u16) -> Vec<u8> {
    Writer::new(44).short(method).short(2).short(styles).end()
}

/// Asks for a context for the fields of `window`.
pub(super) fn make_context(
    method: u16,
    names: &Names,
    style: u32,
    window: Window,
    spot: (i16, i16),
) -> Vec<u8> {
    let window = window.to_ne_bytes();
    let list = Writer(Vec::new())
        .attribute(names.style, &style.to_ne_bytes())
        .attribute(names.client, &window)
        .attribute(names.focus, &window);
    let Writer(list) = names.place(list, spot);
    let message = Writer::new(50).short(method).short(list.len() as u16);
    message.bytes(&list).end()
}

pub(super) fn end_context(about: (u16, u16)) -> Vec<u8> {
    Writer::about(52, about).end()
}

pub(super) fn move_context(about: (u16, u16), names: &Names, spot: (i16, i16)) -> Vec<u8> {
    let Writer(list) = names.place(Writer(Vec::new()), spot);
    let message = Writer::about(54, about).short(list.len() as u16).short(0);
    message.bytes(&list).end()
}

pub(super) fn focus_context(about: (u16, u16), focused: bool) -> Vec<u8> {
    Writer::about(if focused { 58 } else { 59 }, about).end()
}

/// Says that everything so far is done.
pub(super) fn agree(about: (u16, u16)) -> Vec<u8> {
    Writer::about(62, about).end()
}

/// Lets composed text have any length.
pub(super) fn allow_composition(about: (u16, u16)) -> Vec<u8> {
    Writer::about(74, about).long(u32::MAX).end()
}

/// Says where the caret is in the composed text.
pub(super) fn tell_caret(about: (u16, u16), caret: u32) -> Vec<u8> {
    Writer::about(77, about).long(caret).end()
}

/// Hands over `key`.
pub(super) fn pass_key(about: (u16, u16), key: &Key) -> Vec<u8> {
    let kind = if key.pressed { 2 } else { 3 };
    Writer::about(FORWARD_EVENT, about)
        .short(0)
        .short(0)
        .bytes(&[kind, key.key, 0, 0])
        .long(key.time)
        .long(key.root)
        .long(key.window)
        .bytes(&[0; 12])
        .short(key.state)
        .bytes(&[1, 0])
        .end()
}

#[cfg(test)]
#[path = "xim_tests.rs"]
mod tests;
