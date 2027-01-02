use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use zbus::zvariant::serialized::{Context, Data};
use zbus::zvariant::{LE, OwnedValue};

use super::super::{Loop, Service};
use super::{AT_ONCE, CHOOSER, Connection, MOST_EARLY, PORTAL, PORTAL_PATH, REQUEST, Wish};
use crate::bus::tests::fake::{Call, Fake, Field, message, put_signature, put_str, put_u32};
use crate::files::dialog::{DialogError, DialogResult, FileDialog, Kind};

/// The connection of the portal, and that of somebody else.
const OWNER: &str = ":1.7";
const STRANGER: &str = ":1.66";

type Heard = Receiver<DialogResult<Vec<PathBuf>>>;

/// The thread of the bus and the portal of a desktop, which take turns.
struct Desk {
    app: Loop,
    bus: Fake,
    last: u64,
}

impl Desk {
    /// Returns a desk whose app knows the portal.
    fn new() -> Desk {
        let (mut bus, socket) = Fake::pair();
        let bus = thread::spawn(move || {
            bus.accept();
            bus
        });
        let (woken, _) = UnixStream::pair().expect("a pair of sockets");
        let mut app = Loop::new(|| None, woken, Service::default());
        app.session = Connection::enter(socket, 1000);
        let bus = bus.join().expect("the app enters");
        Desk { app, bus, last: 0 }
    }

    fn grant(&mut self, wish: Wish) {
        self.app.grant(wish.into_wish());
        self.hear_nothing();
    }

    fn hear_nothing(&mut self) {
        if let Some(session) = &mut self.app.session {
            assert!(session.flush());
        }
    }

    fn hear(&mut self) {
        self.app.hear();
        self.hear_nothing();
    }

    /// Asks for a dialog, and returns the call that the portal gets.
    fn ask(&mut self, kind: Kind, dialog: FileDialog) -> (Heard, Call) {
        let (tell, heard) = channel();
        self.last += 1;
        self.grant(Wish::Open {
            id: self.last,
            kind,
            parent: "x11:2a".into(),
            dialog,
            answer: Box::new(move |result| drop(tell.send(result))),
        });
        if self.last == 1 {
            for _ in 0..2 {
                assert_eq!(self.bus.call().member, "AddMatch");
            }
            let owner = self.bus.call();
            assert_eq!(
                (&*owner.member, owner.texts()),
                ("GetNameOwner", vec![PORTAL.into()])
            );
            let mut body = Vec::new();
            put_str(&mut body, OWNER, false);
            self.bus.answer(owner.serial, "s", &body, false);
        }
        let call = self.bus.call();
        assert_eq!((&*call.path, &*call.to), (PORTAL_PATH, PORTAL));
        assert_eq!((&*call.interface, &*call.signature), (CHOOSER, "ssa{sv}"));
        (heard, call)
    }

    fn ask_file(&mut self) -> (Heard, Call) {
        self.ask(Kind::File, FileDialog::new())
    }

    /// Answers `call` with the object `path`, which is none that the token of the request
    /// names.
    fn show(&mut self, call: &Call, path: &str) {
        let mut body = Vec::new();
        put_str(&mut body, path, false);
        let fields = [
            (5, Field::Number(call.serial)),
            (7, Field::Str(OWNER)),
            (8, Field::Signature("o")),
        ];
        self.bus.write(&message(2, 9, &fields, &body, false));
    }

    /// Asks for a file in a dialog that shows as the object `path`.
    fn shown(&mut self, path: &str) -> Heard {
        let (heard, call) = self.ask_file();
        self.show(&call, path);
        self.hear();
        heard
    }

    /// Tells from `sender` what became of the dialog `path`, straight to the app.
    fn respond(&mut self, sender: &str, path: &str, code: u32, uris: &[&str]) {
        self.tell(
            [sender, REQUEST, path, "Response"],
            "ua{sv}",
            &response(code, uris),
        );
    }

    fn tell(&mut self, [sender, interface, path, member]: [&str; 4], kind: &str, body: &[u8]) {
        let fields = [
            (1, Field::Path(path)),
            (2, Field::Str(interface)),
            (3, Field::Str(member)),
            (6, Field::Str(":1.42")),
            (7, Field::Str(sender)),
            (8, Field::Signature(kind)),
        ];
        self.bus.write(&message(4, 5, &fields, body, false));
    }

    /// Tells from `sender` that the portal changed.
    fn change_owner(&mut self, sender: &str, before: &str, after: &str) {
        let mut body = Vec::new();
        for text in [PORTAL, before, after] {
            put_str(&mut body, text, false);
        }
        let bus = "org.freedesktop.DBus";
        let whence = [sender, bus, "/org/freedesktop/DBus", "NameOwnerChanged"];
        self.tell(whence, "sss", &body);
        self.hear();
    }

    /// Takes the call that closes the dialog `path`.
    fn expect_close(&mut self, path: &str) {
        let call = self.bus.call();
        assert_eq!((&*call.interface, &*call.member), (REQUEST, "Close"));
        assert_eq!((&*call.path, &*call.to), (path, PORTAL));
    }
}

/// Writes the results of a dialog, with one more that an app does not know.
fn response(code: u32, uris: &[&str]) -> Vec<u8> {
    let mut list = Vec::new();
    for uri in uris {
        put_str(&mut list, uri, false);
    }
    let pad = |out: &mut Vec<u8>, to: usize| out.resize(out.len().next_multiple_of(to), 0);
    let mut body = Vec::new();
    put_u32(&mut body, code, false);
    put_u32(&mut body, 0, false);
    put_str(&mut body, "writable", false);
    put_signature(&mut body, "b");
    put_u32(&mut body, 1, false);
    pad(&mut body, 8);
    put_str(&mut body, "uris", false);
    put_signature(&mut body, "as");
    put_u32(&mut body, list.len() as u32, false);
    body.extend(list);
    let length = (body.len() - 8) as u32;
    body[4..8].copy_from_slice(&length.to_le_bytes());
    body
}

fn chosen(paths: &[&str]) -> DialogResult<Vec<PathBuf>> {
    DialogResult::Chosen(paths.iter().map(PathBuf::from).collect())
}

fn failed(error: DialogError) -> DialogResult<Vec<PathBuf>> {
    DialogResult::Failed(error)
}

/// Reads a request with a reader that knows nothing of this crate.
fn options(call: &Call) -> (String, String, HashMap<String, OwnedValue>) {
    let data = Data::new(call.body.as_slice(), Context::new_dbus(LE, 0));
    let (read, length) = data.deserialize().expect("the body has its types");
    assert_eq!(length, call.body.len(), "nothing follows the options");
    read
}

fn option<T: TryFrom<OwnedValue>>(options: &mut HashMap<String, OwnedValue>, name: &str) -> T {
    let value = options.remove(name);
    let value = value.unwrap_or_else(|| panic!("the option {name}"));
    T::try_from(value).unwrap_or_else(|_| panic!("the type of {name}"))
}

#[test]
fn a_chosen_path_keeps_every_byte() {
    let mut desk = Desk::new();
    let heard = desk.shown("/shown/1");
    let uri = "file:///home/ada/My%20%C3%A9t%C3%A9%FF.txt";
    desk.respond(OWNER, "/shown/1", 0, &[uri]);
    desk.hear();
    let name = b"/home/ada/My \xc3\xa9t\xc3\xa9\xff.txt".to_vec();
    let path = PathBuf::from(OsString::from_vec(name));
    assert!(heard.try_recv() == Ok(DialogResult::Chosen(vec![path])));
}

#[test]
fn several_files_all_arrive() {
    let mut desk = Desk::new();
    let (heard, call) = desk.ask(Kind::Files, FileDialog::new());
    desk.show(&call, "/shown/1");
    desk.respond(OWNER, "/shown/1", 0, &["file:///a", "file:///b/c"]);
    desk.hear();
    assert!(heard.try_recv() == Ok(chosen(&["/a", "/b/c"])));
}

#[test]
fn a_cancel_is_told_as_one() {
    let mut desk = Desk::new();
    let heard = desk.shown("/shown/1");
    desk.respond(OWNER, "/shown/1", 1, &[]);
    desk.hear();
    assert_eq!(heard.try_recv(), Ok(DialogResult::Cancelled));
}

#[test]
fn the_code_for_everything_else_is_a_cancel_only_after_a_while() {
    let mut desk = Desk::new();
    let (heard, call) = desk.ask_file();
    desk.show(&call, "/shown/1");
    desk.respond(OWNER, "/shown/1", 2, &[]);
    desk.hear();
    assert_eq!(heard.try_recv(), Ok(failed(DialogError::Unavailable)));

    let heard = desk.shown("/shown/2");
    thread::sleep(AT_ONCE);
    desk.respond(OWNER, "/shown/2", 2, &[]);
    desk.hear();
    assert_eq!(heard.try_recv(), Ok(DialogResult::Cancelled));
}

#[test]
fn an_answer_before_the_return_of_the_call_counts() {
    let mut desk = Desk::new();
    let (heard, call) = desk.ask_file();
    for _ in 0..2 * MOST_EARLY {
        desk.respond(STRANGER, "/shown/1", 0, &["file:///bad"]);
    }
    desk.respond(OWNER, "/shown/1", 0, &["file:///good"]);
    desk.hear();
    assert!(heard.try_recv().is_err());
    desk.show(&call, "/shown/1");
    desk.hear();
    assert!(heard.try_recv() == Ok(chosen(&["/good"])));
}

#[test]
fn only_the_portal_answers_and_only_for_its_own_dialog() {
    let mut desk = Desk::new();
    let heard = desk.shown("/shown/1");
    desk.respond(STRANGER, "/shown/1", 0, &["file:///bad"]);
    desk.respond(OWNER, "/shown/2", 0, &["file:///bad"]);
    desk.hear();
    assert!(heard.try_recv().is_err());
    desk.respond(OWNER, "/shown/1", 0, &["file:///good"]);
    desk.hear();
    assert!(heard.try_recv() == Ok(chosen(&["/good"])));
}

#[test]
fn a_choice_without_a_path_here_fails_as_a_whole() {
    let all: [&[&str]; 4] = [
        &["smb://server/a"],
        &["file://server/a"],
        &["file:///a", "sftp://server/b"],
        &[],
    ];
    let mut desk = Desk::new();
    for uris in all {
        let heard = desk.shown("/shown/1");
        desk.respond(OWNER, "/shown/1", 0, uris);
        desk.hear();
        assert_eq!(heard.try_recv(), Ok(failed(DialogError::NoPath)));
    }
}

#[test]
fn a_broken_answer_ends_the_request() {
    let mut desk = Desk::new();
    let whole = response(0, &["file:///a"]);
    for (kind, body) in [("ua{sv}", &whole[..whole.len() - 4]), ("s", &whole)] {
        let heard = desk.shown("/shown/1");
        desk.tell([OWNER, REQUEST, "/shown/1", "Response"], kind, body);
        desk.hear();
        assert!(matches!(heard.try_recv(), Ok(DialogResult::Failed(_))));
    }
}

#[test]
fn a_portal_that_leaves_ends_what_it_shows() {
    let mut desk = Desk::new();
    let heard = desk.shown("/shown/1");
    desk.change_owner(STRANGER, OWNER, "");
    assert!(heard.try_recv().is_err(), "only the bus tells who left");
    desk.change_owner("org.freedesktop.DBus", OWNER, "");
    assert_eq!(heard.try_recv(), Ok(failed(DialogError::Ended)));
}

#[test]
fn a_bus_that_ends_or_was_never_there_ends_every_request() {
    let mut desk = Desk::new();
    let shown = desk.shown("/shown/1");
    let (asked, _) = desk.ask_file();
    desk.bus = Fake::pair().0;
    desk.hear();
    assert_eq!(shown.try_recv(), Ok(failed(DialogError::Ended)));
    assert_eq!(asked.try_recv(), Ok(failed(DialogError::Unavailable)));

    let (tell, heard) = channel();
    desk.grant(Wish::Open {
        id: 9,
        kind: Kind::Save,
        parent: String::new(),
        dialog: FileDialog::new(),
        answer: Box::new(move |result| drop(tell.send(result))),
    });
    assert_eq!(heard.try_recv(), Ok(failed(DialogError::Unavailable)));
}

#[test]
fn a_refused_call_is_told() {
    let mut desk = Desk::new();
    let (heard, call) = desk.ask_file();
    desk.bus.refuse(call.serial);
    desk.hear();
    assert_eq!(heard.try_recv(), Ok(failed(DialogError::Unavailable)));
}

#[test]
fn two_requests_get_their_own_answers() {
    let mut desk = Desk::new();
    let (first, second) = (desk.shown("/shown/1"), desk.shown("/shown/2"));
    desk.respond(OWNER, "/shown/2", 0, &["file:///second"]);
    desk.hear();
    assert!(first.try_recv().is_err());
    assert!(second.try_recv() == Ok(chosen(&["/second"])));
    desk.respond(OWNER, "/shown/1", 0, &["file:///first"]);
    desk.hear();
    assert!(first.try_recv() == Ok(chosen(&["/first"])));
}

#[test]
fn the_thread_stays_for_as_long_as_a_dialog_is_open() {
    let mut desk = Desk::new();
    let (_heard, call) = desk.ask_file();
    assert!(!desk.app.is_done());
    desk.show(&call, "/shown/1");
    desk.hear();
    assert!(!desk.app.is_done());
    desk.respond(OWNER, "/shown/1", 1, &[]);
    desk.hear();
    assert!(desk.app.is_done());
}

#[test]
fn a_closed_request_closes_its_dialog() {
    let mut desk = Desk::new();
    let heard = desk.shown("/shown/1");
    desk.grant(Wish::Close(1));
    desk.expect_close("/shown/1");
    assert!(heard.try_recv().is_err());
    assert!(desk.app.is_done());

    let (_, call) = desk.ask_file();
    desk.grant(Wish::Close(2));
    assert!(!desk.app.is_done(), "the dialog has no name yet");
    desk.show(&call, "/shown/2");
    desk.hear();
    desk.expect_close("/shown/2");
    assert!(desk.app.is_done());
}

#[test]
fn a_request_says_all_that_the_app_asks_for() {
    let start = PathBuf::from(OsString::from_vec(b"/home/\xc3\xa9\xff".to_vec()));
    let dialog = FileDialog::new()
        .title("Pick \u{e9}")
        .start_in(&start)
        .file_name("../\u{e9}t\u{e9}.png")
        .filter("Pictures", &["png", ".tar.7z", "\u{e9}"])
        .filter("All", &[]);
    let mut desk = Desk::new();
    let all = [
        (Kind::File, "OpenFile"),
        (Kind::Files, "OpenFile"),
        (Kind::Folder, "OpenFile"),
        (Kind::Save, "SaveFile"),
    ];
    let mut tokens = Vec::new();
    for (kind, member) in all {
        let (_, call) = desk.ask(kind, dialog.clone());
        assert_eq!(call.member, member);
        let (parent, title, mut options) = options(&call);
        assert_eq!((&*parent, &*title), ("x11:2a", "Pick \u{e9}"));
        tokens.push(option::<String>(&mut options, "handle_token"));
        let folder: Vec<u8> = option(&mut options, "current_folder");
        assert_eq!(folder, b"/home/\xc3\xa9\xff\0");
        match kind {
            Kind::Files => assert!(option::<bool>(&mut options, "multiple")),
            Kind::Folder => assert!(option::<bool>(&mut options, "directory")),
            Kind::Save => {
                let name: String = option(&mut options, "current_name");
                assert_eq!(name, "..\u{e9}t\u{e9}.png");
            }
            Kind::File => {}
        }
        if kind != Kind::Folder {
            let filters: Vec<(String, Vec<(u32, String)>)> = option(&mut options, "filters");
            let globs = ["*.[pP][nN][gG]", "*.[tT][aA][rR].7[zZ]", "*.[\u{e9}\u{c9}]"];
            let globs = globs.map(|glob| (0, glob.into())).to_vec();
            assert_eq!(
                filters,
                [
                    ("Pictures".into(), globs),
                    ("All".into(), vec![(0, "*".into())])
                ]
            );
        }
        assert!(options.is_empty(), "{options:?}");
    }
    let plain = |token: &String| {
        token
            .bytes()
            .all(|own| own == b'_' || own.is_ascii_alphanumeric())
    };
    assert!(tokens.iter().all(plain));
    tokens.sort();
    tokens.dedup();
    assert_eq!(tokens.len(), all.len(), "every token is another one");
}

#[test]
fn a_start_folder_is_told_from_the_root_on() {
    let mut desk = Desk::new();
    let (_, call) = desk.ask(Kind::Folder, FileDialog::new().start_in("here"));
    let folder: Vec<u8> = option(&mut options(&call).2, "current_folder");
    let here = std::env::current_dir().expect("a folder").join("here");
    assert_eq!(
        folder,
        [here.as_os_str().as_encoded_bytes(), b"\0"].concat()
    );
}
