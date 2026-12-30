//! What an input method types into X11 windows. The checks play the input method, also
//! one that breaks every rule.

use std::cell::RefCell;
use std::collections::VecDeque;

use smudge_core::geometry::PixelRect;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, ImageFormat,
    PropMode, Window, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;
use xim_parser::{
    Attr, AttrType, Attribute, AttributeName, CommitData, Feedback, ForwardEventFlag, InputStyle,
    InputStyleList, Point, PreeditDrawStatus, Request, XEvent, read, write_to_vec,
};

use crate::keys::{A, skip_to};
use crate::linux::Check;
use crate::server::{Client, wait_for};
use crate::x11::Bare;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_input_method_composes_text_in_an_x11_window",
        an_input_method_composes_text_in_an_x11_window,
    ),
    (
        "an_x11_window_marks_the_part_that_is_converted",
        an_x11_window_marks_the_part_that_is_converted,
    ),
    (
        "an_x11_input_method_follows_the_field_and_gets_no_password",
        an_x11_input_method_follows_the_field_and_gets_no_password,
    ),
    (
        "an_x11_app_types_without_the_input_method_that_ended",
        an_x11_app_types_without_the_input_method_that_ended,
    ),
    (
        "an_x11_app_outlives_a_broken_input_method",
        an_x11_app_outlives_a_broken_input_method,
    ),
];

/// The number of the input method in its messages.
const METHOD: u16 = 1;

/// The keys that are numbered after [`A`].
const S: u32 = A + 1;
const TAB: u32 = 15;

/// An input method that does what a check says.
struct Method<'a> {
    bare: &'a Bare,
    window: Window,
    /// The window of the app that hears of the messages.
    app: Window,
    contexts: u16,
    /// What the app asked for besides what the check has seen.
    more: RefCell<VecDeque<Request>>,
}

impl<'a> Method<'a> {
    /// Starts the input method, which the server tells every app of.
    fn start(bare: &'a Bare) -> Method<'a> {
        let connection = &bare.connection;
        let window = connection.generate_id().expect("a number is free");
        let kind = WindowClass::INPUT_ONLY;
        let looks = CreateWindowAux::new();
        let made = connection.create_window(0, window, bare.root, 0, 0, 1, 1, 0, kind, 0, &looks);
        made.expect("the server listens")
            .check()
            .expect("a window opens");
        let method = Method {
            bare,
            window,
            app: x11rb::NONE,
            contexts: 0,
            more: RefCell::default(),
        };
        let name = method.atom("@server=test");
        let owns = connection.set_selection_owner(window, name, x11rb::CURRENT_TIME);
        owns.expect("the server listens")
            .check()
            .expect("the name is free");
        let list = method.atom("XIM_SERVERS");
        let told = connection.change_property32(
            PropMode::REPLACE,
            bare.root,
            list,
            AtomEnum::ATOM,
            &[name],
        );
        told.expect("the server listens")
            .check()
            .expect("the root window is there");
        method
    }

    fn atom(&self, name: &str) -> u32 {
        let atom = self.bare.connection.intern_atom(false, name.as_bytes());
        let atom = atom.expect("the server listens").reply();
        atom.expect("the server has names").atom
    }

    /// Waits for the next message of the app.
    #[track_caller]
    fn message(&self) -> ClientMessageEvent {
        let next = wait_for(|| {
            let event = self.bare.connection.poll_for_event();
            match event.expect("the server runs")? {
                Event::ClientMessage(event) if event.window == self.window => Some(event),
                _ => None,
            }
        });
        next.expect("the app says something")
    }

    /// Returns what the app asks for next.
    #[track_caller]
    fn next(&self) -> Request {
        loop {
            if let Some(next) = self.more.borrow_mut().pop_front() {
                return next;
            }
            self.receive();
        }
    }

    /// Reads the requests that come with the next message. A property can have those of
    /// the messages that follow as well.
    #[track_caller]
    fn receive(&self) {
        let message = self.message();
        assert_eq!(message.type_, self.atom("_XIM_PROTOCOL"));
        let mut more = self.more.borrow_mut();
        if message.format == 8 {
            more.push_back(read(&message.data.as_data8()).expect("a request"));
            return;
        }
        let carrier = message.data.as_data32()[1];
        let (window, any) = (self.window, AtomEnum::ANY);
        let connection = &self.bare.connection;
        let carried = connection.get_property(true, window, carrier, any, 0, 10_000);
        let carried = carried.expect("the server listens").reply();
        let carried = carried.expect("the window is there").value;
        let mut left = &carried[..];
        while let [_, _, low, high, ..] = *left {
            let length = usize::from(u16::from_ne_bytes([low, high])) * 4 + 4;
            let (one, rest) = left.split_at(length);
            more.push_back(read(one).expect("a request"));
            left = rest;
        }
    }

    fn send(&self, message: ClientMessageEvent) {
        let connection = &self.bare.connection;
        let sent = connection.send_event(false, self.app, EventMask::NO_EVENT, message);
        sent.expect("the server listens")
            .check()
            .expect("the app is there");
    }

    /// Sends `bytes` in a property, whose length it says is `length`.
    fn carry(&self, bytes: &[u8], length: u32) {
        let carrier = self.atom("_XIM_DATA_TEST");
        let (mode, kind) = (PropMode::APPEND, AtomEnum::STRING);
        let connection = &self.bare.connection;
        let _ = connection.change_property8(mode, self.app, carrier, kind, bytes);
        let data = [length, carrier, 0, 0, 0];
        self.send(ClientMessageEvent::new(
            32,
            self.app,
            self.atom("_XIM_PROTOCOL"),
            data,
        ));
    }

    fn say(&self, request: &Request) {
        let bytes = write_to_vec(request);
        if bytes.len() > 20 {
            return self.carry(&bytes, bytes.len() as u32);
        }
        let mut short = [0; 20];
        short[..bytes.len()].copy_from_slice(&bytes);
        let kind = self.atom("_XIM_PROTOCOL");
        self.send(ClientMessageEvent::new(8, self.app, kind, short));
    }

    /// Waits until the app calls, and answers.
    fn meet(&mut self) {
        let call = self.message();
        let kind = self.atom("_XIM_XCONNECT");
        assert_eq!(call.type_, kind);
        self.app = call.data.as_data32()[0];
        let own = [self.window, 0, 0, 20, 0];
        self.send(ClientMessageEvent::new(32, self.app, kind, own));
        assert!(matches!(self.next(), Request::Connect { .. }));
        self.say(&Request::ConnectReply {
            server_major_protocol_version: 1,
            server_minor_protocol_version: 0,
        });
    }

    /// Does what [`meet`](Self::meet) does, and tells what the input method can do.
    fn open(&mut self) {
        self.meet();
        assert_eq!(
            self.next(),
            Request::Open {
                locale: "en_US".into()
            }
        );
        let attributes = [
            (AttributeName::InputStyle, AttrType::Long),
            (AttributeName::ClientWindow, AttrType::Window),
            (AttributeName::FocusWindow, AttrType::Window),
            (AttributeName::PreeditAttributes, AttrType::NestedList),
            (AttributeName::SpotLocation, AttrType::XPoint),
        ];
        let numbered = (1..).zip(attributes);
        self.say(&Request::OpenReply {
            input_method_id: METHOD,
            im_attrs: vec![Attr {
                id: 9,
                ty: AttrType::Style,
                name: AttributeName::QueryInputStyle,
            }],
            ic_attrs: numbered
                .map(|(id, (name, ty))| Attr { id, ty, name })
                .collect(),
        });
        assert!(matches!(self.next(), Request::EncodingNegotiation { .. }));
        self.say(&Request::EncodingNegotiationReply {
            input_method_id: METHOD,
            category: 0,
            index: 0,
        });
        assert!(matches!(
            self.next(),
            Request::GetImValues { im_attributes, .. } if im_attributes == [9]
        ));
        let styles = vec![
            InputStyle::PREEDIT_NOTHING | InputStyle::STATUS_NOTHING,
            InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING,
        ];
        self.say(&Request::GetImValuesReply {
            input_method_id: METHOD,
            im_attributes: vec![Attribute {
                id: 9,
                value: write_to_vec(InputStyleList { styles }),
            }],
        });
    }

    /// Makes the context that the app asks for, and returns where its caret is.
    #[track_caller]
    fn context(&mut self) -> (i16, i16) {
        let Request::CreateIc { ic_attributes, .. } = self.next() else {
            panic!("the app wants no context");
        };
        let style = InputStyle::PREEDIT_CALLBACKS | InputStyle::STATUS_NOTHING;
        assert_eq!(ic_attributes[0].value, write_to_vec(style));
        self.make_context();
        spot(&ic_attributes[3])
    }

    /// Says that the context is there, and waits until its field has the keyboard.
    #[track_caller]
    fn make_context(&mut self) {
        self.contexts += 1;
        self.say(&Request::CreateIcReply {
            input_method_id: METHOD,
            input_context_id: self.contexts,
        });
        let focus = Request::SetIcFocus {
            input_method_id: METHOD,
            input_context_id: self.contexts,
        };
        assert_eq!(self.next(), focus);
    }

    /// Returns the next key that the app hands over, which is `code` and `pressed`, and
    /// skips new places of the caret.
    #[track_caller]
    fn key(&self, code: u32, pressed: bool) -> XEvent {
        loop {
            match self.next() {
                Request::ForwardEvent { xev, .. } => {
                    let kind = if pressed { 2 } else { 3 };
                    let wanted = (code as u8 + 8, kind);
                    assert_eq!((xev.detail, xev.response_type), wanted);
                    return xev;
                }
                Request::SetIcValues { .. } => {}
                other => panic!("{other:?} is no key"),
            }
        }
    }

    /// Waits until the app asks for something that `is_it`, after anything else.
    #[track_caller]
    fn skip_to(&self, is_it: impl Fn(&Request) -> bool) -> Request {
        loop {
            let next = self.next();
            if is_it(&next) {
                return next;
            }
        }
    }

    /// Gives `xev` back, which the input method has no use for.
    fn give_back(&self, xev: XEvent) {
        self.say(&Request::ForwardEvent {
            input_method_id: METHOD,
            input_context_id: self.contexts,
            flag: ForwardEventFlag::empty(),
            serial_number: 0,
            xev,
        });
    }

    /// Composes `text` instead of the `count` characters there are.
    fn compose(&self, text: &str, count: i32) {
        self.compose_with(text, count, Vec::new());
    }

    /// Does what [`compose`](Self::compose) does, with how each character looks.
    fn compose_with(&self, text: &str, count: i32, feedbacks: Vec<Feedback>) {
        let status = if feedbacks.is_empty() {
            PreeditDrawStatus::NO_FEEDBACK
        } else {
            PreeditDrawStatus::empty()
        };
        self.say(&Request::PreeditDraw {
            input_method_id: METHOD,
            input_context_id: self.contexts,
            caret: text.chars().count() as i32,
            chg_first: 0,
            chg_length: count,
            status,
            preedit_string: xim_ctext::utf8_to_compound_text(text),
            feedbacks,
        });
    }

    fn commit(&self, commited: &[u8], syncronous: bool) {
        self.say(&Request::Commit {
            input_method_id: METHOD,
            input_context_id: self.contexts,
            data: CommitData::Chars {
                commited: commited.to_vec(),
                syncronous,
            },
        });
    }

    /// Ends the input method.
    fn end(self) {
        let gone = self.bare.connection.destroy_window(self.window);
        gone.expect("the server listens")
            .check()
            .expect("the window is there");
    }
}

/// Returns the point in the attributes of the composed text.
fn spot(list: &Attribute) -> (i16, i16) {
    assert_eq!(list.id, 4);
    let spot: Attribute = read(&list.value).expect("a place");
    assert_eq!(spot.id, 5);
    let Point { x, y } = read(&spot.value).expect("a point");
    (x, y)
}

/// Starts the app, whose field `a` has the keyboard.
fn start(bare: &Bare) -> (Client, Window) {
    let mut command = bare.command("composes-in-a-window");
    command.env("XMODIFIERS", "@im=test");
    let client = Client::start(command);
    skip_to(&client, "input methods true");
    let window = wait_for(|| bare.windows().first().copied());
    let window = window.expect("the window shows");
    bare.focus(window);
    (client, window)
}

/// Returns the pixels of `area` in `window`.
fn pixels(bare: &Bare, window: Window, area: PixelRect) -> Vec<u8> {
    let (x, y) = (area.x as i16, area.y as i16);
    let (width, height) = (area.width as u16, area.height as u16);
    let kind = ImageFormat::Z_PIXMAP;
    let image = bare
        .connection
        .get_image(kind, window, x, y, width, height, !0);
    let image = image.expect("the server listens").reply();
    image.expect("the window shows").data
}

/// Waits until the field `a` shows something else than `empty`, or that again.
fn shows(bare: &Bare, window: Window, empty: &[u8], filled: bool) -> bool {
    let now = || (pixels(bare, window, FIELD) != empty) == filled;
    wait_for(|| now().then_some(())).is_some()
}

/// The field `a`, right of where a caret in front of its text blinks.
const FIELD: PixelRect = PixelRect {
    x: 20,
    y: 0,
    width: 200,
    height: 40,
};

fn an_input_method_composes_text_in_an_x11_window() -> Result<(), String> {
    let bare = Bare::start("composes-x11")?;
    let mut method = Method::start(&bare);
    let (client, window) = start(&bare);
    method.open();
    let (x, y) = method.context();
    assert!((0..20).contains(&x) && (1..=40).contains(&y), "{x} {y}");
    let empty = pixels(&bare, window, FIELD);
    let shows = |filled| shows(&bare, window, &empty, filled);

    bare.key(A);
    method.key(A, true);
    method.compose("composed text", 0);
    let up = method.key(A, false);
    assert!(shows(true), "the composed text does not show");
    method.give_back(up);
    method.compose("", 13);
    assert!(shows(false), "the composed text stays");

    method.compose("ka", 0);
    method.compose("", 2);
    method.commit("\u{1b}%Gか\u{1b}%@".as_bytes(), true);
    skip_to(&client, "a か");
    let done = |request: &Request| matches!(request, Request::SyncReply { .. });
    method.skip_to(done);
    method.say(&Request::Sync {
        input_method_id: METHOD,
        input_context_id: 1,
    });
    method.skip_to(done);
    method.commit(b"\x1b$(B$J", false);
    skip_to(&client, "a かな");

    bare.key(S);
    bare.key(A);
    let used = method.key(S, true);
    let keys = [(S, false), (A, true), (A, false)];
    let keys = keys.map(|(code, pressed)| method.key(code, pressed));
    for key in keys {
        method.give_back(key);
    }
    skip_to(&client, "a かなa");
    method.give_back(XEvent { time: 0, ..used });
    skip_to(&client, "a かなas");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

/// The caret blinks, and has fewer pixels than the mark.
fn an_x11_window_marks_the_part_that_is_converted() -> Result<(), String> {
    let bare = Bare::start("marks-x11")?;
    let mut method = Method::start(&bare);
    let (client, window) = start(&bare);
    method.open();
    method.context();
    let empty = pixels(&bare, window, FIELD);
    method.compose_with("mmmmmmmm", 0, vec![Feedback::UNDERLINE; 8]);
    assert!(shows(&bare, window, &empty, true), "the text does not show");
    let plain = pixels(&bare, window, FIELD);
    let looks_marked = || {
        let now = pixels(&bare, window, FIELD);
        let pairs = now.chunks(4).zip(plain.chunks(4));
        pairs.filter(|(now, plain)| now != plain).count() > 200
    };
    let mut parts = vec![Feedback::UNDERLINE; 4];
    parts.extend([Feedback::REVERSE | Feedback::UNDERLINE; 4]);
    method.compose_with("mmmmmmmm", 8, parts);
    let marked = wait_for(|| looks_marked().then_some(()));
    assert!(marked.is_some(), "the part looks like the rest");
    method.compose_with("mmmmmmmm", 8, vec![Feedback::UNDERLINE; 8]);
    let same = wait_for(|| (!looks_marked()).then_some(()));
    assert!(same.is_some(), "the mark stays");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_input_method_follows_the_field_and_gets_no_password() -> Result<(), String> {
    let bare = Bare::start("fields-x11")?;
    let mut method = Method::start(&bare);
    let (mut client, window) = start(&bare);
    method.open();
    let (_, first) = method.context();
    let empty = pixels(&bare, window, FIELD);
    method.compose("lost", 0);
    assert!(shows(&bare, window, &empty, true), "the text does not show");

    client.say("b focus");
    let gone = |request: &Request| matches!(request, Request::DestroyIc { .. });
    method.skip_to(gone);
    let Request::CreateIc { ic_attributes, .. } = method.next() else {
        panic!("the app wants no context for the next field");
    };
    let (_, second) = spot(&ic_attributes[3]);
    assert!(second > first, "the caret stays at {second}");
    method.commit(b"late", false);
    bare.key(A);
    method.make_context();
    let keys = [true, false].map(|pressed| method.key(A, pressed));
    for key in keys {
        method.give_back(key);
    }
    skip_to(&client, "b a");

    client.say("b text some more");
    let moved = method.skip_to(|request| matches!(request, Request::SetIcValues { .. }));
    let Request::SetIcValues { ic_attributes, .. } = moved else {
        unreachable!("the request is another one");
    };
    assert!(spot(&ic_attributes[0]).0 > 20, "the caret does not move");

    bare.focus(bare.root);
    method.skip_to(|request| matches!(request, Request::UnsetIcFocus { .. }));
    bare.focus(window);
    let back = |request: &Request| matches!(request, Request::SetIcFocus { .. });
    method.skip_to(back);

    client.say("password focus");
    method.skip_to(gone);
    bare.key(A);
    skip_to(&client, "password a");
    client.say("a print");
    let (before, last) = client.until(|line| line.starts_with("a "));
    assert_eq!(last.as_deref(), Some("a "), "after {before:?}");
    client.say("a focus");
    let next = method.next();
    assert!(
        matches!(next, Request::CreateIc { .. }),
        "the input method hears of {next:?}"
    );
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_app_types_without_the_input_method_that_ended() -> Result<(), String> {
    let bare = Bare::start("ended-method-x11")?;
    let (client, _) = start(&bare);
    bare.key(A);
    skip_to(&client, "a a");

    let mut method = Method::start(&bare);
    method.open();
    let wants = method.next();
    assert!(matches!(wants, Request::CreateIc { .. }));
    bare.key(A);
    method.end();
    skip_to(&client, "a aa");
    bare.key(A);
    skip_to(&client, "a aaa");

    let mut method = Method::start(&bare);
    method.open();
    method.context();
    method.commit(b"b", false);
    skip_to(&client, "a aaab");
    method.end();
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_app_outlives_a_broken_input_method() -> Result<(), String> {
    let bare = Bare::start("broken-method-x11")?;
    let mut method = Method::start(&bare);
    let (client, _) = start(&bare);
    method.meet();
    assert!(matches!(method.next(), Request::Open { .. }));
    bare.key(A);
    skip_to(&client, "a a");
    method.end();

    let mut method = Method::start(&bare);
    method.open();
    method.context();
    let far = |first, count| Request::PreeditDraw {
        input_method_id: METHOD,
        input_context_id: 1,
        caret: i32::MAX,
        chg_first: first,
        chg_length: count,
        status: PreeditDrawStatus::empty(),
        preedit_string: b"xy".to_vec(),
        feedbacks: Vec::new(),
    };
    method.say(&far(i32::MAX, i32::MAX));
    method.say(&far(-1, -1));
    method.commit(b"\x1b$(A\xff\xff", false);
    method.commit(b"\x1b%G\xff", false);
    method.commit(b"", false);
    method.say(&Request::Commit {
        input_method_id: METHOD,
        input_context_id: 77,
        data: CommitData::Chars {
            commited: b"another".to_vec(),
            syncronous: false,
        },
    });
    method.carry(&[0xff; 60_000], u32::MAX);
    method.carry(&[60, 0, 0xff, 0xff], 4);
    method.carry(&[], 0);
    let kind = method.atom("_XIM_PROTOCOL");
    method.send(ClientMessageEvent::new(8, method.app, kind, [0xff; 20]));
    method.send(ClientMessageEvent::new(16, method.app, kind, [0xffff; 10]));
    let connect = method.atom("_XIM_XCONNECT");
    method.send(ClientMessageEvent::new(32, method.app, connect, [1; 5]));
    method.compose("", i32::MAX);
    method.commit(b"b", false);
    skip_to(&client, "a ab");

    for _ in 0..100 {
        bare.key(TAB + 1);
    }
    bare.key(A);
    let last = method.skip_to(|request| {
        let is_it = |xev: &XEvent| (xev.detail, xev.response_type) == (A as u8 + 8, 2);
        matches!(request, Request::ForwardEvent { xev, .. } if is_it(xev))
    });
    let Request::ForwardEvent { xev, .. } = last else {
        unreachable!("the request is another one");
    };
    method.give_back(xev);
    skip_to(&client, "a aba");
    method.end();

    let mut method = Method::start(&bare);
    method.open();
    assert!(matches!(method.next(), Request::CreateIc { .. }));
    for _ in 0..40 {
        bare.key(A);
    }
    skip_to(&client, &format!("a aba{}", "a".repeat(40)));
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}
