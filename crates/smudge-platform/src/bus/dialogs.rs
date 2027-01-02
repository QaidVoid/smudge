//! The file dialogs that the portal of the desktop shows for the app.

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::connection::{BUS, Connection};
use super::response::{Reply, read};
use super::wire::{CALL, ERROR, Head, Message, Out, RETURN, SIGNAL};
use super::{NewDialogs, PORTAL, PORTAL_PATH, Pick};
use crate::files::dialog::{DialogError, DialogResult, FileDialog, Filter, Kind};

const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";

/// What the portal answers when the person chose, and when they cancelled. It has one
/// more code, for everything else.
const CHOSEN: u32 = 0;
const CANCELLED: u32 = 1;

/// How soon after the portal took the request its code for everything else means that no
/// dialog showed.
///
/// A dialog program that fails gives this code at once. Dialogs of GTK also give it when
/// the person closes them without a button, and nothing in the answer tells the two
/// apart. No person is that fast, so a later one is a cancel.
const AT_ONCE: Duration = Duration::from_millis(300);

/// How many answers wait at most for the return of their call.
const MOST_EARLY: usize = 16;

pub(crate) type Answer = Box<dyn FnOnce(DialogResult<Vec<PathBuf>>) + Send>;

pub(crate) enum Wish {
    Open {
        /// What tells it apart.
        id: u64,
        kind: Kind,
        /// What the portal calls the window below, or nothing.
        parent: String,
        dialog: FileDialog,
        answer: Answer,
    },
    /// Closes the dialog of that number, if it is still there.
    Close(u64),
}

impl Wish {
    /// Hands this to the thread.
    pub(crate) fn post(self) {
        super::post(self.into_wish());
    }

    /// Adds what the thread serves it with.
    fn into_wish(self) -> super::Wish {
        let new = NewDialogs(|| Box::<Dialogs>::default());
        super::Wish::Dialog(Box::new(self), new)
    }
}

/// How far a request is.
enum Stage {
    /// The call of this number has not returned.
    Asked(u32),
    Shown {
        /// The object that tells the answer.
        path: String,
        /// The name on the bus that the call was answered from.
        portal: String,
        since: Instant,
    },
}

struct Request {
    id: u64,
    stage: Stage,
    /// Missing once nobody waits, and the dialog closes as soon as it can be named.
    answer: Option<Answer>,
}

#[derive(Default)]
struct Dialogs {
    follows: bool,
    /// The call that asks who the portal is.
    asked: Option<u32>,
    /// The name of the portal's connection, or nothing while it is not there.
    portal: String,
    open: Vec<Request>,
    /// The answers of the portal that came while a call had not returned, with their
    /// objects.
    early: Vec<(String, Reply)>,
}

impl Dialogs {
    /// Asks who the portal is and for news of it.
    ///
    /// The bus answers this before it passes on anything that the portal says to a later
    /// call, so the sender of an early answer is known to be the portal or not.
    fn follow(&mut self, bus: &mut Connection) {
        bus.follow(&format!(
            "type='signal',sender='{PORTAL}',interface='{REQUEST}',member='Response'"
        ));
        bus.follow(&format!(
            "type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',\
             arg0='{PORTAL}'"
        ));
        let mut name = Out::default();
        name.str(PORTAL);
        self.asked = Some(bus.call_bus("GetNameOwner", "s", name));
    }

    fn returned(&mut self, bus: &mut Connection, message: &Message<'_>) {
        let calls = |stage: &Stage| matches!(stage, Stage::Asked(own) if *own == message.answers);
        let Some(at) = self.open.iter().position(|own| calls(&own.stage)) else {
            return;
        };
        let path = (message.kind == RETURN && message.signature == "o")
            .then(|| message.body().str())
            .flatten();
        let request = &mut self.open[at];
        if let Some(path) = path {
            request.stage = Stage::Shown {
                path: path.into(),
                portal: message.sender.into(),
                since: Instant::now(),
            };
            let early = self.early.iter().position(|(own, _)| own == path);
            if let Some(early) = early.filter(|_| message.sender == self.portal) {
                let (_, reply) = self.early.swap_remove(early);
                self.settle(at, reply);
            } else if request.answer.is_none() {
                close(bus, path);
                self.open.swap_remove(at);
            }
        } else {
            self.fail(at, DialogError::Unavailable);
        }
        if !self.waits() {
            self.early.clear();
        }
    }

    /// Whether a call has not returned.
    fn waits(&self) -> bool {
        let waits = |own: &Request| matches!(own.stage, Stage::Asked(_));
        self.open.iter().any(waits)
    }

    /// Takes an answer. Everybody on the bus can send one, so it counts only from the
    /// connection that took the request.
    fn responded(&mut self, message: &Message<'_>) {
        let at = self.open.iter().position(|own| {
            matches!(&own.stage, Stage::Shown { path, portal, .. }
                if path == message.path && portal == message.sender)
        });
        if let Some(at) = at {
            self.settle(at, read(message.signature, message.body()));
            return;
        }
        if message.sender == self.portal && self.early.len() < MOST_EARLY && self.waits() {
            self.early
                .push((message.path.into(), read(message.signature, message.body())));
        }
    }

    /// Goes on with another portal, or with none.
    fn replace(&mut self, before: &str, portal: &str) {
        self.portal = portal.into();
        self.early.clear();
        while let Some(at) = self
            .open
            .iter()
            .position(|own| matches!(&own.stage, Stage::Shown { portal, .. } if portal == before))
        {
            self.fail(at, DialogError::Ended);
        }
    }

    fn settle(&mut self, at: usize, reply: Reply) {
        let request = self.open.swap_remove(at);
        let at_once =
            matches!(request.stage, Stage::Shown { since, .. } if since.elapsed() < AT_ONCE);
        let result = match reply.code {
            CHOSEN => reply.paths.map_or(
                DialogResult::Failed(DialogError::NoPath),
                DialogResult::Chosen,
            ),
            CANCELLED => DialogResult::Cancelled,
            _ if at_once => DialogResult::Failed(DialogError::Unavailable),
            _ => DialogResult::Cancelled,
        };
        if let Some(answer) = request.answer {
            answer(result);
        }
    }

    fn fail(&mut self, at: usize, error: DialogError) {
        if let Some(answer) = self.open.swap_remove(at).answer {
            answer(DialogResult::Failed(error));
        }
    }
}

impl Pick for Dialogs {
    fn is_idle(&self) -> bool {
        self.open.is_empty()
    }

    fn grant(&mut self, bus: Option<&mut Connection>, wish: Wish) {
        match (wish, bus) {
            (Wish::Open { answer, .. }, None) => {
                answer(DialogResult::Failed(DialogError::Unavailable));
            }
            (
                Wish::Open {
                    id,
                    kind,
                    parent,
                    dialog,
                    answer,
                },
                Some(bus),
            ) => {
                if !std::mem::replace(&mut self.follows, true) {
                    self.follow(bus);
                }
                let member = if kind == Kind::Save {
                    "SaveFile"
                } else {
                    "OpenFile"
                };
                let head = Head {
                    kind: CALL,
                    path: PORTAL_PATH,
                    interface: CHOOSER,
                    member,
                    to: PORTAL,
                    signature: "ssa{sv}",
                    ..Head::default()
                };
                let call = bus.send(head, &describe(id, kind, &parent, &dialog));
                self.open.push(Request {
                    id,
                    stage: Stage::Asked(call),
                    answer: Some(answer),
                });
            }
            (Wish::Close(id), bus) => {
                let Some(at) = self.open.iter().position(|own| own.id == id) else {
                    return;
                };
                let request = &mut self.open[at];
                request.answer = None;
                if let Stage::Shown { path, .. } = &request.stage {
                    if let Some(bus) = bus {
                        close(bus, path);
                    }
                    self.open.swap_remove(at);
                }
            }
        }
    }

    fn hear(&mut self, bus: &mut Connection, message: &Message<'_>) {
        match message.kind {
            RETURN | ERROR if self.asked == Some(message.answers) => {
                self.asked = None;
                if message.kind == RETURN && message.signature == "s" {
                    self.portal = message.body().str().unwrap_or_default().into();
                }
            }
            RETURN | ERROR => self.returned(bus, message),
            SIGNAL if message.interface == REQUEST && message.member == "Response" => {
                self.responded(message);
            }
            SIGNAL if message.sender == BUS && message.member == "NameOwnerChanged" => {
                let mut body = message.body();
                if let (Some(PORTAL), Some(before), Some(portal)) =
                    (body.str(), body.str(), body.str())
                {
                    self.replace(before, portal);
                }
            }
            _ => {}
        }
    }

    fn lose(&mut self) {
        for request in std::mem::take(self).open {
            let error = match request.stage {
                Stage::Asked(_) => DialogError::Unavailable,
                Stage::Shown { .. } => DialogError::Ended,
            };
            if let Some(answer) = request.answer {
                answer(DialogResult::Failed(error));
            }
        }
    }
}

fn close(bus: &mut Connection, path: &str) {
    let head = Head {
        kind: CALL,
        path,
        interface: REQUEST,
        member: "Close",
        to: PORTAL,
        ..Head::default()
    };
    bus.send(head, &Out::default());
}

/// Writes what the portal is to show.
fn describe(id: u64, kind: Kind, parent: &str, dialog: &FileDialog) -> Out {
    let mut out = Out::default();
    out.str(parent);
    out.str(&dialog.title);
    out.array(8, |out| {
        option(out, "handle_token", "s");
        out.str(&format!("smudge_{id:016x}"));
        let switch = match kind {
            Kind::Folder => Some("directory"),
            Kind::Files => Some("multiple"),
            Kind::File | Kind::Save => None,
        };
        if let Some(switch) = switch {
            option(out, switch, "b");
            out.u32(1);
        }
        if kind != Kind::Folder && !dialog.filters.is_empty() {
            option(out, "filters", "a(sa(us))");
            out.array(8, |out| {
                for filter in &dialog.filters {
                    describe_filter(out, filter);
                }
            });
        }
        if let Some(name) = dialog.name.as_ref().filter(|_| kind == Kind::Save) {
            option(out, "current_name", "s");
            out.str(name);
        }
        let folder = dialog.folder.as_deref().and_then(absolute);
        if let Some(folder) = folder {
            option(out, "current_folder", "ay");
            out.array(1, |out| {
                out.0.extend_from_slice(folder.as_os_str().as_bytes());
                out.u8(0);
            });
        }
    });
    out
}

/// Starts an entry of the options, whose value of the type `signature` follows.
fn option(out: &mut Out, name: &str, signature: &str) {
    out.align(8);
    out.str(name);
    out.signature(signature);
}

fn describe_filter(out: &mut Out, filter: &Filter) {
    /// Says that a pattern for the name follows, and no type of content.
    const GLOB: u32 = 0;

    out.align(8);
    out.str(&filter.name);
    out.array(8, |out| {
        let all = filter.extensions.is_empty().then(|| String::from("*"));
        for glob in filter.extensions.iter().map(|own| glob(own)).chain(all) {
            out.align(8);
            out.u32(GLOB);
            out.str(&glob);
        }
    });
}

/// Returns the pattern for names that end in `extension` in upper or lower case, which the
/// portal tells apart.
fn glob(extension: &str) -> String {
    let mut glob = String::from("*.");
    for letter in extension.chars() {
        let cases = [
            letter.to_lowercase().to_string(),
            letter.to_uppercase().to_string(),
        ];
        let means_more = matches!(letter, '*' | '?' | '[' | '\\');
        if means_more || cases[0] != cases[1] {
            glob.push('[');
            glob.extend(cases);
            glob.push(']');
        } else {
            glob.push(letter);
        }
    }
    glob
}

/// Returns `folder` from the root on, since the portal has a working directory of its own.
fn absolute(folder: &Path) -> Option<PathBuf> {
    let folder = std::path::absolute(folder).ok()?;
    (!folder.as_os_str().as_bytes().contains(&0)).then_some(folder)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "dialogs_tests.rs"]
mod tests;
