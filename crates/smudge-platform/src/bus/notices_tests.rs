use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use smudge_test::Harness;

use super::super::{Loop, Service};
use super::{
    Capabilities, Click, Clicks, Connection, Notification, NotifyError, PATH, SERVER, Wish,
};
use crate::bus::tests::fake::{Call, Fake, Field, message, put_str, put_u32};

type Heard<T> = Receiver<Result<T, NotifyError>>;

/// The thread of the bus and the server of a desktop, which take turns.
struct Desk {
    app: Loop,
    bus: Fake,
    clicks: Arc<Clicks>,
}

impl Desk {
    fn new() -> Desk {
        let (mut bus, socket) = Fake::pair();
        let bus = thread::spawn(move || {
            bus.accept();
            bus
        });
        let (woken, _) = std::os::unix::net::UnixStream::pair().expect("a pair of sockets");
        let mut app = Loop::new(|| None, woken, Service::default());
        app.session = Connection::enter(socket, 1000);
        let bus = bus.join().expect("the app enters");
        Desk {
            app,
            bus,
            clicks: Arc::default(),
        }
    }

    /// Returns a desk whose server can do `can`, which the app knows.
    fn with(can: &[&str]) -> Desk {
        let mut desk = Desk::new();
        let heard = desk.curious();
        desk.expect_rules();
        desk.answer_capabilities(can);
        assert!(heard.try_recv().expect("an answer").is_ok());
        desk
    }

    fn grant(&mut self, wish: Wish) {
        self.app.grant(wish.into_wish());
        self.flush();
    }

    fn flush(&mut self) {
        if let Some(session) = &mut self.app.session {
            assert!(session.flush());
        }
    }

    fn send(&mut self, notification: Notification) -> Heard<()> {
        let (tell, heard) = channel();
        let answer = Box::new(move |result| {
            let _ = tell.send(result);
        });
        let clicks = Arc::clone(&self.clicks);
        self.grant(Wish::Send(notification, clicks, answer));
        heard
    }

    fn curious(&mut self) -> Heard<Capabilities> {
        let (tell, heard) = channel();
        let answer = Box::new(move |result| {
            let _ = tell.send(result);
        });
        self.grant(Wish::Capabilities(answer));
        heard
    }

    fn cancel(&mut self, id: &str) {
        self.grant(Wish::Cancel(id.into()));
    }

    fn expect_rules(&mut self) {
        for _ in 0..2 {
            assert_eq!(self.bus.call().member, "AddMatch");
        }
    }

    /// Takes the next call to the server.
    fn call(&mut self, member: &str) -> Call {
        let call = self.bus.call();
        assert_eq!((&*call.member, &*call.path), (member, PATH));
        assert_eq!((&*call.interface, &*call.to), (SERVER, SERVER));
        call
    }

    fn hear(&mut self) {
        self.app.hear();
        self.flush();
    }

    fn answer_capabilities(&mut self, can: &[&str]) {
        let call = self.call("GetCapabilities");
        let mut items = Vec::new();
        for one in can {
            put_str(&mut items, one, false);
        }
        let mut body = Vec::new();
        put_u32(&mut body, items.len() as u32, false);
        body.extend(items);
        self.bus.answer(call.serial, "as", &body, false);
        self.hear();
    }

    fn show(&mut self, call: &Call, number: u32) {
        let mut body = Vec::new();
        put_u32(&mut body, number, false);
        self.bus.answer(call.serial, "u", &body, false);
        self.hear();
    }

    fn signal(&mut self, member: &str, number: u32, text: &str) {
        let mut body = Vec::new();
        put_u32(&mut body, number, false);
        put_str(&mut body, text, false);
        self.tell(SERVER, PATH, member, "us", &body);
    }

    fn close(&mut self, number: u32) {
        let mut body = Vec::new();
        put_u32(&mut body, number, false);
        put_u32(&mut body, 2, false);
        self.tell(SERVER, PATH, "NotificationClosed", "uu", &body);
    }

    fn change_owner(&mut self, before: &str, after: &str) {
        let mut body = Vec::new();
        for text in [SERVER, before, after] {
            put_str(&mut body, text, false);
        }
        let bus = "org.freedesktop.DBus";
        self.tell(
            bus,
            "/org/freedesktop/DBus",
            "NameOwnerChanged",
            "sss",
            &body,
        );
    }

    fn tell(&mut self, interface: &str, path: &str, member: &str, kind: &str, body: &[u8]) {
        let fields = [
            (1, Field::Path(path)),
            (2, Field::Str(interface)),
            (3, Field::Str(member)),
            (7, Field::Str(":1.9")),
            (8, Field::Signature(kind)),
        ];
        self.bus.write(&message(4, 5, &fields, body, false));
        self.hear();
    }

    /// Returns the clicks that came, as an app hears them.
    fn heard(&self) -> Vec<Click> {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let (clicks, ear) = (Arc::clone(&self.clicks), Rc::clone(&heard));
        let mut app = Harness::new(10.0, 10.0, 1.0, move || {
            clicks.listen(smudge_core::channel::channel(move |click| {
                ear.borrow_mut().push(click);
            }));
            smudge_core::widget::panel()
        });
        app.settle();
        heard.take()
    }

    /// Fails if the app has something more to say.
    fn is_quiet(&mut self) {
        self.bus.0.set_nonblocking(true).expect("a socket");
        let mut byte = [0];
        let more = std::io::Read::read(&mut self.bus.0, &mut byte);
        assert!(more.is_err(), "the app says no more");
        self.bus.0.set_nonblocking(false).expect("a socket");
    }
}

fn note(id: &str, title: &str) -> Notification {
    Notification::new(id, title, "")
}

fn number(call: &Call, at: usize) -> u32 {
    u32::from_le_bytes(call.body[at..at + 4].try_into().expect("four bytes"))
}

/// Returns the number that a `Notify` replaces, and the texts before its hints.
fn notified(call: &Call) -> (u32, Vec<String>) {
    assert_eq!(call.signature, "susssasa{sv}i");
    let mut at = 0;
    let text = |at: &mut usize| {
        *at = at.next_multiple_of(4);
        let end = *at + 4 + number(call, *at) as usize;
        let text = String::from_utf8(call.body[*at + 4..end].to_vec()).expect("a text");
        *at = end + 1;
        text
    };
    text(&mut at);
    at = at.next_multiple_of(4);
    let replaced = number(call, at);
    at += 4;
    let mut texts: Vec<_> = (0..3).map(|_| text(&mut at)).collect();
    at = at.next_multiple_of(4);
    let end = at + 4 + number(call, at) as usize;
    at += 4;
    while at < end {
        texts.push(text(&mut at));
    }
    texts.remove(0);
    (replaced, texts)
}

#[test]
fn a_notification_shows_and_a_second_one_takes_its_place() {
    let mut desk = Desk::with(&["body", "actions"]);
    let first = desk.send(Notification::new("mail", "One", "a < b").action("read", "Read it"));
    let call = desk.call("Notify");
    let texts = ["One", "a < b", "default", "Open", "read", "Read it"];
    assert_eq!(notified(&call), (0, texts.map(String::from).to_vec()));
    assert!(first.try_recv().is_err(), "the server did not answer yet");
    desk.show(&call, 7);
    assert_eq!(first.try_recv(), Ok(Ok(())));

    let second = desk.send(note("mail", "Two"));
    let call = desk.call("Notify");
    assert_eq!(notified(&call).0, 7);
    desk.show(&call, 7);
    assert_eq!(second.try_recv(), Ok(Ok(())));

    desk.send(note("other", "Three"));
    assert_eq!(notified(&desk.call("Notify")).0, 0);
}

#[test]
fn what_comes_before_the_answer_waits_and_only_the_last_counts() {
    let mut desk = Desk::with(&[]);
    let first = desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    let second = desk.send(note("mail", "Two"));
    let third = desk.send(note("mail", "Three"));
    desk.is_quiet();
    desk.show(&call, 3);
    assert_eq!(first.try_recv(), Ok(Ok(())));
    let call = desk.call("Notify");
    assert_eq!(notified(&call), (3, vec!["Three".into(), String::new()]));
    desk.show(&call, 3);
    assert_eq!(second.try_recv(), Ok(Ok(())));
    assert_eq!(third.try_recv(), Ok(Ok(())));
    desk.is_quiet();
}

#[test]
fn a_cancelled_notification_goes_away_even_before_the_answer() {
    let mut desk = Desk::with(&[]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.cancel("mail");
    desk.is_quiet();
    desk.show(&call, 3);
    assert_eq!(number(&desk.call("CloseNotification"), 0), 3);
    assert!(desk.app.is_done(), "nothing shows any more");

    desk.send(note("mail", "Two"));
    let call = desk.call("Notify");
    assert_eq!(notified(&call).0, 0);
    desk.show(&call, 4);
    desk.cancel("mail");
    assert_eq!(number(&desk.call("CloseNotification"), 0), 4);
    desk.cancel("mail");
    desk.is_quiet();
}

#[test]
fn a_notification_after_a_cancel_shows() {
    let mut desk = Desk::with(&[]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.cancel("mail");
    let again = desk.send(note("mail", "Two"));
    desk.show(&call, 3);
    let call = desk.call("Notify");
    assert_eq!(notified(&call), (3, vec!["Two".into(), String::new()]));
    desk.show(&call, 3);
    assert_eq!(again.try_recv(), Ok(Ok(())));
}

#[test]
fn clicks_name_the_notification_the_action_and_the_token() {
    let mut desk = Desk::with(&["actions"]);
    desk.send(note("mail", "One").action("read", "Read"));
    let call = desk.call("Notify");
    desk.show(&call, 7);
    desk.signal("ActionInvoked", 8, "read");
    desk.signal("ActivationToken", 7, "token");
    desk.signal("ActionInvoked", 7, "read");
    desk.signal("ActionInvoked", 7, "default");
    desk.close(7);
    desk.signal("ActionInvoked", 7, "read");
    let click = |action: Option<&str>, token: Option<&str>| Click {
        notification: "mail".into(),
        action: action.map(String::from),
        token: token.map(String::from),
    };
    let clicks = [click(Some("read"), Some("token")), click(None, None)];
    assert_eq!(desk.heard(), clicks);
    assert_eq!(desk.heard(), [], "each click arrives once");
}

#[test]
fn a_closed_notification_is_not_replaced() {
    let mut desk = Desk::with(&[]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.show(&call, 7);
    assert!(!desk.app.is_done(), "a click can come");
    desk.close(7);
    assert!(desk.app.is_done());
    desk.send(note("mail", "Two"));
    assert_eq!(notified(&desk.call("Notify")).0, 0);
}

#[test]
fn a_server_that_starts_again_knows_nothing_of_the_app() {
    let mut desk = Desk::with(&["actions"]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.show(&call, 7);
    desk.change_owner(":1.9", "");
    desk.change_owner("", ":1.10");
    desk.signal("ActionInvoked", 7, "default");
    assert_eq!(desk.heard(), []);
    desk.send(note("mail", "Two"));
    desk.answer_capabilities(&["body-markup"]);
    assert_eq!(
        notified(&desk.call("Notify")),
        (0, vec!["Two".into(), String::new()])
    );
}

#[test]
fn a_server_that_starts_for_the_call_keeps_it() {
    let mut desk = Desk::with(&[]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.change_owner("", ":1.9");
    desk.show(&call, 1);
    desk.send(note("mail", "Two"));
    assert_eq!(notified(&desk.call("Notify")).0, 1);
}

#[test]
fn a_body_is_text_also_for_a_server_that_reads_markup() {
    let mut desk = Desk::with(&["body", "body-markup"]);
    desk.send(Notification::new("mail", "<b>", "<b>a</b> & b"));
    let texts = vec!["<b>".into(), "&lt;b&gt;a&lt;/b&gt; &amp; b".into()];
    assert_eq!(notified(&desk.call("Notify")), (0, texts));
}

#[test]
fn a_desktop_without_a_server_answers_so() {
    let mut desk = Desk::new();
    let (sent, can) = (desk.send(note("mail", "One")), desk.curious());
    desk.expect_rules();
    let call = desk.call("GetCapabilities");
    desk.bus.refuse(call.serial);
    desk.hear();
    assert_eq!(sent.try_recv(), Ok(Err(NotifyError::Unavailable)));
    assert_eq!(can.try_recv(), Ok(Err(NotifyError::Unavailable)));
    assert!(desk.app.is_done());

    desk.app.session = None;
    let sent = desk.send(note("mail", "One"));
    assert_eq!(sent.try_recv(), Ok(Err(NotifyError::Unavailable)));
}

#[test]
fn a_refused_replacement_leaves_the_one_that_shows() {
    let mut desk = Desk::with(&[]);
    desk.send(note("mail", "One"));
    let call = desk.call("Notify");
    desk.show(&call, 7);
    let second = desk.send(note("mail", "Two"));
    let call = desk.call("Notify");
    desk.bus.refuse(call.serial);
    desk.hear();
    assert_eq!(second.try_recv(), Ok(Err(NotifyError::Unavailable)));
    desk.cancel("mail");
    assert_eq!(number(&desk.call("CloseNotification"), 0), 7);
}

#[test]
fn a_bus_that_goes_answers_whoever_waits() {
    let mut desk = Desk::with(&[]);
    let sent = desk.send(note("mail", "One"));
    desk.call("Notify");
    let waits = desk.send(note("mail", "Two"));
    desk.bus
        .0
        .shutdown(std::net::Shutdown::Both)
        .expect("a socket");
    desk.hear();
    assert_eq!(sent.try_recv(), Ok(Err(NotifyError::Unavailable)));
    assert_eq!(waits.try_recv(), Ok(Err(NotifyError::Unavailable)));
}

#[test]
fn the_server_says_what_it_can_do() {
    let mut desk = Desk::new();
    let heard = desk.curious();
    desk.expect_rules();
    desk.answer_capabilities(&["persistence", "sound", "actions"]);
    let mut can = Capabilities::default();
    (can.actions, can.persistence) = (true, true);
    assert_eq!(heard.try_recv(), Ok(Ok(can)));
    let again = desk.curious();
    assert_eq!(again.try_recv(), Ok(Ok(can)));
    desk.is_quiet();
}
