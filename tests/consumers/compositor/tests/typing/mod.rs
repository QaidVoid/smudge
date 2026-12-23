//! An input method that types into the clients and into the compositor's own
//! field.

use super::*;

use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;

use wayland_client::globals::GlobalList;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_keyboard_grab_v2::{
    self, ZwpInputMethodKeyboardGrabV2,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

const F2: u32 = 68;

/// What a client heard from the input method.
#[derive(Default)]
pub struct Heard {
    commits: Vec<String>,
    preedits: Vec<String>,
    /// Where the cursor of each composed text starts and ends.
    cursors: Vec<(i32, i32)>,
    deleted: Vec<(u32, u32)>,
    dones: Vec<u32>,
    /// How often its fields got the keyboard and lost it.
    enters: usize,
    leaves: usize,
}

/// The program that is the input method.
pub struct Typist {
    connection: Connection,
    queue: EventQueue<Knows>,
    knows: Knows,
    method: ZwpInputMethodV2,
    methods: ZwpInputMethodManagerV2,
    keyboards: ZwpVirtualKeyboardManagerV1,
    seat: WlSeat,
    surfaces: WlCompositor,
    shm: wl_shm::WlShm,
}

/// What the input method knows of the field.
struct Knows {
    is_active: bool,
    text: Option<(String, u32, u32)>,
    cause: Option<ChangeCause>,
    hint: ContentHint,
    purpose: Option<ContentPurpose>,
    dones: u32,
    /// How many of its objects are not the input method.
    unavailable: usize,
    /// The keys that it got, and whether it hands them back.
    keys: Vec<(u32, bool)>,
    hands_back: bool,
    held: Held,
    /// The keys that it hands back only later, if it does that.
    waiting: Option<Vec<(u32, bool, u32)>>,
    /// The modifiers that are held, as far as it heard.
    modifiers: u32,
    /// Whether it broke a rule of the protocol on purpose.
    breaks_a_rule: bool,
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    keyboard: ZwpVirtualKeyboardV1,
}

impl Typist {
    fn connect(connection: Connection) -> Typist {
        let (globals, queue) =
            registry_queue_init::<Knows>(&connection).expect("the compositor has globals");
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=5, ()).expect("a seat");
        let methods: ZwpInputMethodManagerV2 =
            globals.bind(&handle, 1..=1, ()).expect("input methods");
        let keyboards: ZwpVirtualKeyboardManagerV1 =
            globals.bind(&handle, 1..=1, ()).expect("keyboards");
        let method = methods.get_input_method(&seat, &handle, ());
        let keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
        connection.flush().expect("the program is connected");
        Typist {
            surfaces: globals.bind(&handle, 1..=4, ()).expect("surfaces"),
            shm: globals.bind(&handle, 1..=1, ()).expect("shared memory"),
            connection,
            queue,
            method,
            methods,
            keyboards,
            seat,
            knows: Knows {
                is_active: false,
                text: None,
                cause: None,
                hint: ContentHint::None,
                purpose: None,
                dones: 0,
                unavailable: 0,
                keys: Vec::new(),
                hands_back: true,
                held: Held::default(),
                waiting: None,
                modifiers: 0,
                breaks_a_rule: false,
                grab: None,
                keyboard,
            },
        }
    }

    /// Hands on what the compositor sent and sends the replies to it.
    pub fn answer(&mut self) {
        if let Some(waiting) = self.queue.prepare_read() {
            let _ = waiting.read();
        }
        let read = self.queue.dispatch_pending(&mut self.knows);
        if self.knows.breaks_a_rule && read.is_err() {
            return;
        }
        read.expect("the compositor accepts the input method");
        let sent = self.connection.flush();
        assert!(sent.is_ok() || self.knows.breaks_a_rule, "{sent:?}");
    }

    fn commit(&self) {
        self.method.commit(self.knows.dones);
    }

    fn compose(&self, text: &str) {
        let end = text.len() as i32;
        self.method.set_preedit_string(text.to_owned(), end, end);
        self.commit();
    }

    /// Types a finished text in one go.
    pub fn write(&self, text: &str) {
        self.method.commit_string(text.to_owned());
        self.commit();
    }

    fn grab_keys(&mut self) {
        self.knows.held = Held::default();
        self.knows.grab = Some(self.method.grab_keyboard(&self.queue.handle(), ()));
    }

    fn leave_keys(&mut self) {
        if let Some(grab) = self.knows.grab.take() {
            grab.release();
        }
    }

    /// Types a key with the keyboard of its own.
    fn press(&self, code: u32, pressed: bool) {
        self.hand_back(vec![(code, pressed, 0)]);
    }

    /// Makes another keyboard and ends it, which touches no key.
    fn try_keyboard(&mut self) {
        let (seat, handle) = (&self.seat, self.queue.handle());
        let keyboard = self.keyboards.create_virtual_keyboard(seat, &handle, ());
        keyboard.destroy();
    }

    /// Hands back keys that it got at some time.
    fn hand_back(&self, keys: Vec<(u32, bool, u32)>) {
        for (code, pressed, time) in keys {
            let keyboard = &self.knows.keyboard;
            keyboard.key(time, code - 8, u32::from(pressed));
        }
    }

    /// Shows a window of suggestions in red.
    pub fn suggest(&mut self) {
        self.show_popup(RED);
    }

    fn show_popup(&self, color: [u8; 4]) -> (WlSurface, ZwpInputPopupSurfaceV2) {
        let handle = self.queue.handle();
        let surface = self.surfaces.create_surface(&handle, ());
        let method = &self.method;
        let popup = method.get_input_popup_surface(&surface, &handle, ());
        let pixels = buffer(&self.shm, (30, 20), color, &handle);
        surface.attach(Some(&pixels), 0, 0);
        surface.commit();
        (surface, popup)
    }

    fn text(&self) -> (&str, u32, u32) {
        let (text, cursor, anchor) = self.knows.text.as_ref().expect("the field has text");
        (text, *cursor, *anchor)
    }
}

impl Desk {
    fn typist(&mut self) -> &mut Typist {
        self.typist.as_mut().expect("an input method")
    }

    /// Starts an input method that asks for no keys yet.
    pub fn start_typist(&mut self) {
        let (ours, theirs) = UnixStream::pair().expect("a socket pair");
        let connected = self.compositor.connect_input_method(ours);
        connected.expect("the program connects");
        let connection = Connection::from_socket(theirs).expect("the program connects");
        let opening = std::thread::spawn(move || Typist::connect(connection));
        while !opening.is_finished() {
            self.round(Duration::from_millis(1));
        }
        self.typist = Some(opening.join().expect("the program connects"));
        self.rest();
    }

    /// Opens the field for the name of the active window.
    fn open_rename(&mut self) {
        self.key_goes(LOGO, KeyState::Pressed);
        self.key(F2);
        self.key_goes(LOGO, KeyState::Released);
        self.rest();
    }

    /// Whether the output looks like this now or after the caret blinked.
    fn looks_like(&mut self, pixels: &[[u8; 4]]) -> bool {
        let start = Instant::now();
        while self.area((0, 0), OUTPUT) != pixels {
            if start.elapsed() > Duration::from_secs(2) {
                return false;
            }
            self.round(Duration::from_millis(10));
        }
        true
    }

    /// Lets the input method do something and waits for what follows.
    pub fn types(&mut self, act: impl FnOnce(&mut Typist)) {
        act(self.typist());
        self.rest();
    }

    /// Lets the first client have a field with some text.
    pub fn enable_field(&mut self, text: &str) -> ZwpTextInputV3 {
        let client = &self.clients[0];
        let handle = client.queue.handle();
        let field = client.text_inputs.get_text_input(&client.seat, &handle, ());
        self.rest();
        self.tell_field(&field, text);
        field
    }

    fn tell_field(&mut self, field: &ZwpTextInputV3, text: &str) {
        field.enable();
        let end = text.len() as i32;
        field.set_surrounding_text(text.to_owned(), end, end);
        field.set_cursor_rectangle(10, 20, 1, 12);
        field.commit();
        self.rest();
    }
}

#[test]
fn an_input_method_types_into_the_field_of_a_client() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    assert!(!desk.typist().knows.is_active);
    let field = desk.enable_field("にほ");
    assert!(desk.typist().knows.is_active);
    assert_eq!(desk.typist().text(), ("にほ", 6, 6));

    desk.types(|typist| {
        typist.method.delete_surrounding_text(6, 0);
        typist.method.commit_string("日本".to_owned());
        typist.method.set_preedit_string("go".to_owned(), 2, 2);
    });
    let heard = &desk.clients[0].told.heard;
    assert_eq!((&heard.commits[..], &heard.dones[..]), (&[][..], &[][..]));
    assert_eq!((heard.preedits.len(), heard.deleted.len()), (0, 0));
    desk.types(|typist| typist.commit());
    let heard = &desk.clients[0].told.heard;
    assert_eq!(heard.commits, ["日本"]);
    assert_eq!(heard.preedits, ["go"]);
    assert_eq!(heard.deleted, [(6, 0)]);
    assert_eq!(heard.dones, [1], "the client had one commit");

    field.disable();
    field.commit();
    desk.rest();
    assert!(!desk.typist().knows.is_active);
}

#[test]
fn an_input_method_types_into_the_field_of_the_compositor() {
    let mut desk = Desk::new(1.0);
    desk.open("Shell");
    let renamed = desk.area(TITLE.0, TITLE.1);
    desk.clients[0].window.set_title("Term".to_owned());
    desk.start_typist();
    let text_input = desk.enable_field("client");
    desk.open_rename();
    let typist = desk.typist();
    assert!(typist.knows.is_active);
    assert_eq!(typist.text().0, "Term");
    assert_eq!(typist.knows.purpose, Some(ContentPurpose::Normal));
    assert_eq!(typist.knows.cause, Some(ChangeCause::Other));
    assert_eq!(typist.knows.hint, ContentHint::None);

    desk.key(END);
    desk.types(|typist| typist.compose("Sh"));
    assert_eq!(desk.typist().text(), ("Term", 4, 4), "it is not text yet");
    desk.types(|typist| {
        typist.method.delete_surrounding_text(4, 0);
        typist.write("Shell");
    });
    assert_eq!(desk.typist().text(), ("Shell", 5, 5));
    assert_eq!(desk.typist().knows.cause, Some(ChangeCause::InputMethod));
    assert_eq!(desk.clients[0].told.heard.commits, [""; 0]);

    desk.key(ENTER);
    desk.rest();
    assert!(!desk.typist().knows.is_active);
    assert!(desk.area(TITLE.0, TITLE.1) == renamed);

    desk.tell_field(&text_input, "client");
    assert_eq!(desk.typist().text().0, "client");
    desk.types(|typist| typist.write("!"));
    let heard = &desk.clients[0].told.heard;
    assert_eq!(heard.commits, ["!"]);
    assert_eq!(heard.dones, [2], "the client had two commits");
}

#[test]
fn an_input_method_gets_the_keys_first_and_hands_back_what_it_does_not_use() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.open_rename();
    desk.key(END);
    desk.rest();
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.typist().text().0, "Terma");
    assert!(desk.typist().knows.keys.contains(&(LETTER, true)));

    desk.typist().knows.hands_back = false;
    let plain = desk.area((0, 0), OUTPUT);
    for key in [LETTER, ESCAPE] {
        desk.key(key);
        desk.rest();
    }
    assert_eq!(desk.typist().text().0, "Terma");
    assert!(desk.looks_like(&plain), "the field stays open");

    desk.typist().knows.hands_back = true;
    desk.key(ESCAPE);
    desk.rest();
    assert!(!desk.typist().knows.is_active);
    assert_eq!(desk.clients[0].told.keys, [], "no key was for the client");
    desk.key(LETTER);
    desk.rest();
    assert_eq!(
        desk.clients[0].told.keys,
        [(LETTER, true), (LETTER, false)],
        "the next one is"
    );
}

#[test]
fn a_late_answer_of_the_input_method_deletes_nothing_newer() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.open_rename();
    desk.key(END);
    desk.rest();
    desk.types(|typist| typist.write("s"));
    let before = desk.typist().knows.dones;
    desk.key(LETTER);
    desk.rest();
    desk.types(|typist| {
        typist.method.delete_surrounding_text(5, 0);
        typist.method.commit_string("!".to_owned());
        typist.method.commit(before);
    });
    assert_eq!(desk.typist().text().0, "Termsa!");
}

#[test]
fn an_input_method_that_ends_leaves_the_field_to_the_keys() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.open_rename();
    desk.key(END);
    desk.rest();
    let plain = desk.area((0, 0), OUTPUT);
    desk.start_typist();
    assert_eq!(desk.typist().text(), ("Term", 4, 4), "it joins the field");
    desk.types(Typist::grab_keys);
    desk.types(|typist| typist.compose("xyz"));
    assert!(!desk.looks_like(&plain), "the composed text shows");
    desk.typist().knows.hands_back = false;
    desk.key_goes(LETTER, KeyState::Pressed);
    desk.rest();
    desk.typist = None;
    desk.rest();
    desk.key_goes(LETTER, KeyState::Released);
    desk.rest();
    assert!(desk.looks_like(&plain), "the composed text is gone");

    desk.key(LETTER);
    desk.rest();
    assert!(!desk.looks_like(&plain), "a key types");
    desk.start_typist();
    assert_eq!(desk.typist().text().0, "Terma");
}

#[test]
fn a_client_in_the_background_that_ends_leaves_the_field_alone() {
    let mut desk = Desk::new(1.0);
    desk.open("Gone");
    desk.start_typist();
    desk.enable_field("text");
    desk.open("Term");
    desk.open_rename();
    desk.key(END);
    desk.clients.remove(0);
    desk.rest();
    assert!(desk.typist().knows.is_active);
    desk.types(|typist| typist.write("s"));
    assert_eq!(desk.typist().text().0, "Terms");
}

#[test]
fn a_client_that_quits_leaves_the_composed_text_of_the_compositor_alone() {
    let mut desk = Desk::new(1.0);
    desk.open("Gone");
    desk.start_typist();
    desk.enable_field("text");
    desk.open("Term");
    desk.open_rename();
    desk.key(END);
    desk.rest();
    desk.clients[0].window.set_minimized();
    desk.clients[0].hide();
    desk.rest();
    desk.types(|typist| typist.compose("xyz"));
    let composed = desk.area((0, 0), OUTPUT);
    desk.clients.remove(0);
    desk.rest();
    assert!(desk.looks_like(&composed), "the composed text stays");
    assert!(desk.typist().knows.is_active);
    desk.types(|typist| typist.write("s"));
    assert_eq!(desk.typist().text().0, "Terms");
}

#[test]
fn a_menu_takes_the_field_from_the_client_below_it_for_a_while() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.enable_field("text");
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F10);
    desk.key_goes(LOGO, KeyState::Released);
    desk.rest();
    assert!(!desk.typist().knows.is_active);
    desk.types(|typist| typist.write("late"));
    assert_eq!(desk.clients[0].told.heard.commits, [""; 0]);
    desk.key(ESCAPE);
    desk.rest();
    desk.enable_field("text");
    assert!(desk.typist().knows.is_active);
}

#[test]
fn an_answer_goes_only_to_the_field_that_it_was_made_for() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.start_typist();
    desk.enable_field("one");
    let for_one = desk.typist().knows.dones;
    desk.open("Two");
    let client = &desk.clients[1];
    let handle = client.queue.handle();
    let field = client.text_inputs.get_text_input(&client.seat, &handle, ());
    desk.rest();
    desk.tell_field(&field, "two");
    assert_eq!(desk.typist().text().0, "two");
    desk.types(|typist| {
        typist.method.commit_string("late".to_owned());
        typist.method.commit(for_one);
        typist.write("now");
    });
    assert_eq!(desk.clients[0].told.heard.commits, [""; 0]);
    assert_eq!(desk.clients[1].told.heard.commits, ["now"]);

    let for_two = desk.typist().knows.dones;
    desk.tell_field(&field, "another field of this client");
    desk.types(|typist| {
        typist.method.commit_string("late".to_owned());
        typist.method.commit(for_two);
    });
    assert_eq!(desk.clients[1].told.heard.commits, ["now"]);
}

#[test]
fn a_client_that_goes_on_keeps_a_late_word_and_loses_no_text() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    let field = desk.enable_field("text");
    let before = desk.typist().knows.dones;
    field.set_surrounding_text("text and more".to_owned(), 13, 13);
    field.commit();
    desk.rest();
    desk.types(|typist| {
        typist.method.delete_surrounding_text(4, 0);
        typist.method.commit_string("word".to_owned());
        typist.method.commit(before);
    });
    let heard = &desk.clients[0].told.heard;
    assert_eq!(heard.commits, ["word"]);
    assert_eq!(heard.deleted, [], "it was counted in the old text");
    assert_eq!(heard.dones, [2]);
}

#[test]
fn an_answer_to_a_state_that_is_long_gone_is_too_late() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    let field = desk.enable_field("0");
    let first = desk.typist().knows.dones;
    for text in 1..=16 {
        field.set_surrounding_text(text.to_string(), 0, 0);
        field.commit();
    }
    desk.rest();
    assert_eq!(desk.typist().knows.dones, first + 16);
    for (serial, word) in [(first, "gone"), (first + 1, "late")] {
        desk.types(|typist| {
            typist.method.commit_string(word.to_owned());
            typist.method.commit(serial);
        });
    }
    assert_eq!(desk.clients[0].told.heard.commits, ["late"]);
}

#[test]
fn values_that_make_no_sense_count_as_left_out_and_end_nothing() {
    use zwp_text_input_v3::Request;
    let mut desk = Desk::new(1.0);
    desk.open("Other");
    desk.open("Garbage");
    desk.start_typist();
    let client = &desk.clients[1];
    let handle = client.queue.handle();
    let field = client.text_inputs.get_text_input(&client.seat, &handle, ());
    field.set_surrounding_text("early".to_owned(), 0, 0);
    field.commit();
    desk.rest();
    assert!(!desk.typist().knows.is_active, "nothing is enabled");

    let sends = |field: &ZwpTextInputV3, request: Request<'_>| {
        field.send_request(request).expect("the field is there");
    };
    let odd = |hint: u32, purpose: u32| Request::SetContentType {
        hint: WEnum::Unknown(hint),
        purpose: WEnum::Unknown(purpose),
    };
    field.enable();
    let multiline: u32 = ContentHint::Multiline.bits();
    sends(&field, odd(1 << 20 | multiline, 99));
    let cause = WEnum::Unknown(7);
    sends(&field, Request::SetTextChangeCause { cause });
    field.set_cursor_rectangle(i32::MAX, i32::MIN, i32::MAX, -1);
    field.commit();
    desk.rest();
    let knows = &desk.typist().knows;
    assert!(knows.is_active);
    assert_eq!(knows.hint, ContentHint::Multiline);
    assert_eq!(knows.purpose, Some(ContentPurpose::Normal));
    assert_eq!(knows.text, None);
    desk.types(Typist::suggest);

    let long = "a".repeat(4001);
    for (text, cursor, anchor) in [
        ("日本", 7, 0),
        ("日本", 0, 7),
        ("日本", 1, 0),
        ("日本", 0, -1),
        ("", i32::MAX, i32::MIN),
        (&long, 0, 0),
    ] {
        field.enable();
        field.set_surrounding_text(text.to_owned(), cursor, anchor);
        field.commit();
        desk.rest();
        assert_eq!(desk.typist().knows.text, None, "{cursor} and {anchor}");
    }
    desk.tell_field(&field, "日本");
    assert_eq!(desk.typist().text(), ("日本", 6, 6));

    let client = &desk.clients[1];
    client.window.destroy();
    client.role.destroy();
    client.surface.destroy();
    desk.rest();
    assert!(!desk.typist().knows.is_active);
    desk.tell_field(&field, "nowhere");
    assert!(!desk.typist().knows.is_active);
    desk.types(|typist| typist.write("lost"));
    for client in &desk.clients {
        assert!(client.connection.protocol_error().is_none());
        assert_eq!(client.told.heard.commits, [""; 0]);
    }
    assert!(desk.clients[0].told.has_keys, "the session goes on");
}

#[test]
fn a_key_of_the_input_method_that_no_keyboard_has_is_dropped() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.types(|typist| typist.knows.keyboard.key(0, u32::MAX, 1));
    assert_eq!(desk.clients[0].told.keys, []);
}

#[test]
fn a_popup_answers_a_key_that_came_back_and_leaves_the_keys_to_the_input_method() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.key_goes(LETTER, KeyState::Pressed);
    desk.rest();
    desk.open_menu(0, (20, 20));
    let is_dismissed = |desk: &Desk| desk.clients[0].told.popups[0].is_dismissed;
    assert!(!is_dismissed(&desk));
    desk.key_goes(LETTER, KeyState::Released);
    desk.rest();
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.typist().knows.keys.len(), 4, "it hears of every key");
    desk.clients[0].close_popup();
    desk.rest();

    desk.open_rename();
    desk.key(END);
    desk.rest();
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.typist().text().0, "Terma");
    desk.key(ESCAPE);
    desk.rest();
    assert!(!desk.typist().knows.is_active);

    desk.types(|typist| typist.press(LETTER, true));
    desk.open_menu(0, (20, 20));
    assert!(!is_dismissed(&desk), "a key that the input method typed");
}

#[test]
fn a_key_that_comes_back_late_goes_to_no_other_field() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.open_rename();
    desk.typist().knows.waiting = Some(Vec::new());
    desk.key(LETTER);
    desk.rest();
    desk.typist().knows.waiting = None;
    desk.open_rename();
    desk.types(|typist| {
        typist.press(LETTER, true);
        typist.press(LETTER, false);
    });
    assert_eq!(desk.typist().text().0, "Term");
    desk.key(LETTER);
    desk.rest();
    assert!(desk.typist().text().0.contains('a'), "the next one types");
}

#[test]
fn a_renamed_window_opens_its_field_with_the_new_name() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.open_rename();
    desk.key(END);
    desk.rest();
    desk.types(|typist| typist.write("inal"));
    desk.key(ENTER);
    desk.rest();
    desk.open_rename();
    assert_eq!(desk.typist().text().0, "Terminal");
}

/// Picks numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

/// Each program fails the test itself when a key goes down twice or comes up
/// without having been down, so this only looks for what stays down.
#[test]
fn whoever_hears_a_key_go_down_hears_it_come_up_once() {
    const KEYS: [u32; 4] = [LETTER, ENTER, END, SHIFT];
    for seed in 1..=8 {
        let mut dice = Dice(seed << 32 | 0x9E37_79B9);
        let mut desk = Desk::new(1.0);
        desk.open("One");
        desk.open("Two");
        for step in 0..120 {
            let code = KEYS[dice.roll(4)];
            let state = match dice.roll(2) {
                0 => KeyState::Pressed,
                _ => KeyState::Released,
            };
            match dice.roll(25) {
                0..10 => desk.key_goes(code, state),
                10 => desk.open_rename(),
                11 => desk.key(ESCAPE),
                12 | 13 => {
                    let places = [(20, 60), (380, 280), (150, 100)];
                    desk.click(places[dice.roll(3)], LEFT_BUTTON);
                }
                14 => {
                    let opens = |one: &Client| one.told.has_keys && one.told.popups.is_empty();
                    if let Some(active) = desk.clients.iter().position(opens) {
                        desk.key(LETTER);
                        desk.rest();
                        let told = &desk.clients[active].told;
                        if told.has_keys && !told.serials.is_empty() {
                            desk.open_menu(active, (20, 20));
                        }
                    }
                }
                15 => {
                    let mut clients = desk.clients.iter_mut();
                    if let Some(client) = clients.find(|one| !one.told.popups.is_empty()) {
                        client.close_popup();
                    }
                }
                16 if step % 3 == 0 => {
                    desk.clients.remove(0);
                    desk.rest();
                    desk.open("Next");
                }
                17 => {
                    desk.typist = None;
                    desk.rest();
                }
                _ if desk.typist.is_none() => {
                    desk.start_typist();
                    desk.types(Typist::grab_keys);
                }
                18 => desk.types(Typist::leave_keys),
                19 => {
                    if desk.typist().knows.grab.is_none() {
                        desk.types(Typist::grab_keys);
                    }
                }
                20 => {
                    let knows = &mut desk.typist().knows;
                    knows.hands_back = !knows.hands_back;
                }
                21 | 22 => {
                    let knows = &mut desk.typist().knows;
                    match knows.waiting.take() {
                        None => knows.waiting = Some(Vec::new()),
                        Some(keys) => desk.types(|typist| typist.hand_back(keys)),
                    }
                }
                23 => desk.types(Typist::try_keyboard),
                _ => desk.types(|typist| typist.press(code, state == KeyState::Pressed)),
            }
            if dice.roll(3) > 0 {
                desk.rest();
            }
        }
        for code in KEYS {
            desk.key_goes(code, KeyState::Released);
        }
        desk.rest();
        if let Some(typist) = desk.typist.take() {
            let has_grab = typist.knows.grab.is_some();
            assert!(
                !has_grab || typist.knows.held == Held::default(),
                "seed {seed}"
            );
        }
        desk.rest();
        for client in &desk.clients {
            assert_eq!(client.told.held, Held::default(), "seed {seed}");
            assert!(client.connection.protocol_error().is_none());
        }
    }
}

#[test]
fn a_field_from_before_the_input_method_works_with_it_and_outlives_it() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    let field = desk.enable_field("text");
    assert_eq!(desk.clients[0].told.heard.enters, 1);
    for word in ["one", "two"] {
        desk.start_typist();
        assert_eq!(desk.typist().text().0, "text");
        desk.types(|typist| {
            typist.write(word);
            typist.compose("rest");
        });
        assert_eq!(desk.clients[0].told.heard.dones.len(), 2);
        desk.typist = None;
        desk.rest();
        let heard = &mut desk.clients[0].told.heard;
        assert_eq!(std::mem::take(&mut heard.commits), [word]);
        assert_eq!(
            std::mem::take(&mut heard.dones),
            [1; 3],
            "an empty one ends it"
        );
        assert_eq!((heard.enters, heard.leaves), (1, 0));
    }
    drop(field);
}

#[test]
fn a_new_grab_knows_the_modifiers_that_are_held() {
    let mut desk = Desk::new(1.0);
    desk.start_typist();
    desk.key_goes(SHIFT, KeyState::Pressed);
    desk.types(Typist::grab_keys);
    assert_eq!(desk.typist().knows.modifiers, 1);
    desk.key_goes(SHIFT, KeyState::Released);
    desk.rest();
    assert_eq!(desk.typist().knows.modifiers, 0);
}

#[test]
fn a_key_pressed_again_elsewhere_leaves_the_late_one_out() {
    let mut desk = Desk::new(1.0);
    desk.open("One");
    desk.open("Two");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.typist().knows.waiting = Some(Vec::new());
    desk.key(LETTER);
    desk.click((25, 45), LEFT_BUTTON);
    assert!(desk.clients[0].told.has_keys);
    desk.key(LETTER);
    desk.rest();
    let mut keys = desk.typist().knows.waiting.take().expect("it kept them");
    let again = keys.split_off(2);
    desk.types(|typist| typist.hand_back(keys));
    for client in &desk.clients {
        assert_eq!(client.told.keys, [], "the first one is too late");
    }
    desk.types(|typist| typist.hand_back(again));
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true), (LETTER, false)]);
    assert_eq!(desk.clients[1].told.keys, []);
}

#[test]
fn a_keyboard_bound_while_a_key_is_typed_hears_of_that_key() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.types(|typist| typist.press(LETTER, true));
    desk.enable_field("text");
    let client = &mut desk.clients[0];
    let keyboard = client.seat.get_keyboard(&client.queue.handle(), ());
    client.told.second = Some((keyboard, Held::default()));
    desk.rest();
    let second = |desk: &Desk| {
        let second = desk.clients[0].told.second.as_ref();
        second.expect("a keyboard").1.0.clone()
    };
    assert_eq!(second(&desk), [LETTER]);
    assert!(desk.typist().knows.is_active, "the field goes on");
    desk.types(|typist| typist.press(LETTER, false));
    assert_eq!(second(&desk), []);
    assert_eq!(desk.clients[0].told.held, Held::default());
}

#[test]
fn a_key_comes_up_when_the_input_method_gives_the_keyboard_back() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.key_goes(LETTER, KeyState::Pressed);
    desk.rest();
    desk.typist().knows.hands_back = false;
    desk.key_goes(LETTER, KeyState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true)]);
    desk.types(Typist::leave_keys);
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true), (LETTER, false)]);
}

#[test]
fn an_input_method_releases_only_what_it_typed_and_sets_the_modifiers() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.key_goes(LETTER, KeyState::Pressed);
    desk.rest();
    desk.types(Typist::grab_keys);
    desk.types(|typist| typist.press(LETTER, false));
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true)]);
    desk.key_goes(LETTER, KeyState::Released);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys, [(LETTER, true), (LETTER, false)]);
    desk.types(|typist| typist.knows.keyboard.modifiers(4, 0, 0, 0));
    assert_eq!(desk.clients[0].told.modifiers, 4);
}

#[test]
fn a_field_ends_with_its_surface_and_only_one_is_active() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    let client = &desk.clients[0];
    let handle = client.queue.handle();
    let staged = client.text_inputs.get_text_input(&client.seat, &handle, ());
    staged.enable();
    staged.set_surrounding_text("old".to_owned(), 0, 0);
    desk.rest();
    desk.clients[0].open_window();
    desk.rest();
    staged.commit();
    desk.rest();
    assert_eq!(desk.clients[0].told.heard.leaves, 1);
    assert!(
        !desk.typist().knows.is_active,
        "it was for the other surface"
    );

    desk.tell_field(&staged, "first");
    let client = &desk.clients[0];
    let second = client.text_inputs.get_text_input(&client.seat, &handle, ());
    desk.tell_field(&second, "second");
    assert_eq!(desk.typist().text().0, "first");
    desk.types(|typist| typist.write("a"));
    assert_eq!(desk.clients[0].told.heard.dones, [2]);

    staged.disable();
    staged.commit();
    desk.tell_field(&second, "second");
    assert_eq!(desk.typist().text().0, "second");
    desk.types(|typist| typist.write("b"));
    assert_eq!(
        desk.clients[0].told.heard.dones,
        [2, 2],
        "each counts its own"
    );
}

#[test]
fn a_keymap_that_is_cut_short_or_another_one_types_nothing() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    let path = concat!(env!("CARGO_TARGET_TMPDIR"), "/keymap");
    for (content, size) in [
        ("", 60_000),
        ("xkb_keymap {};", 14),
        ("", u32::MAX),
        ("", 0),
    ] {
        std::fs::write(path, content).expect("the file of the test");
        let file = File::open(path).expect("the file of the test");
        desk.types(|typist| {
            typist.knows.keyboard.keymap(1, file.as_fd(), size);
            typist.press(LETTER, true);
            typist.press(LETTER, false);
        });
        assert_eq!(desk.clients[0].told.keys, []);
    }
    desk.types(Typist::grab_keys);
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys.len(), 2, "that of the grab does");
}

#[test]
fn a_cursor_inside_a_character_is_hidden() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    desk.enable_field("text");
    for (begin, end) in [(1, 1), (0, 2), (2, 9), (-1, -1)] {
        desk.types(|typist| {
            let method = &typist.method;
            method.set_preedit_string("é".to_owned(), begin, end);
            typist.commit();
        });
    }
    let hidden = (-1, -1);
    let heard = &desk.clients[0].told.heard;
    assert_eq!(heard.cursors, [hidden, (0, 2), hidden, hidden]);
}

#[test]
fn an_answer_to_a_state_that_nobody_told_is_dropped() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    desk.enable_field("text");
    desk.types(|typist| {
        typist.method.commit_string("early".to_owned());
        typist.method.commit(typist.knows.dones + 1);
        typist.write("now");
    });
    assert_eq!(desk.clients[0].told.heard.commits, ["now"]);
}

#[test]
fn a_second_input_method_changes_nothing() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    desk.enable_field("text");
    desk.types(|typist| {
        let handle = typist.queue.handle();
        let second = typist.methods.get_input_method(&typist.seat, &handle, ());
        typist.method.commit_string("one".to_owned());
        second.commit_string("two".to_owned());
        second.grab_keyboard(&handle, ());
        typist.commit();
    });
    assert_eq!(desk.typist().knows.unavailable, 1);
    assert_eq!(desk.clients[0].told.heard.commits, ["one"]);
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys.len(), 2);
}

#[test]
fn a_popup_needs_a_key_that_its_client_heard() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.start_typist();
    desk.types(Typist::grab_keys);
    desk.types(|typist| typist.press(LETTER, true));
    let told = &desk.clients[0].told;
    let old = *told.serials.last().expect("a key");
    desk.types(|typist| {
        typist.press(LETTER, false);
        typist.press(LETTER, true);
    });
    let told = &desk.clients[0].told;
    let heard = *told.serials.last().expect("a key");
    for (serial, is_dismissed) in [(old, true), (heard - 1, true), (heard, false)] {
        desk.clients[0].told.serials.push(serial);
        desk.open_menu(0, (20, 20));
        let told = &mut desk.clients[0].told;
        told.serials.pop();
        assert_eq!(told.popups[0].is_dismissed, is_dismissed);
        desk.clients[0].close_popup();
        desk.rest();
    }
}

#[test]
fn a_value_that_makes_no_sense_leaves_the_last_good_one() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    desk.types(Typist::suggest);
    let field = desk.enable_field("text");
    let place = desk.shown(RED);
    field.set_surrounding_text("good".to_owned(), 4, 4);
    field.set_surrounding_text("bad".to_owned(), 4, 0);
    field.set_text_change_cause(ChangeCause::Other);
    field.set_cursor_rectangle(90, 20, -1, 12);
    field.set_content_type(ContentHint::None, ContentPurpose::Email);
    for request in [
        zwp_text_input_v3::Request::SetTextChangeCause {
            cause: WEnum::Unknown(7),
        },
        zwp_text_input_v3::Request::SetContentType {
            hint: WEnum::Value(ContentHint::None),
            purpose: WEnum::Unknown(99),
        },
    ] {
        field.send_request(request).expect("the field is there");
    }
    field.commit();
    desk.rest();
    assert_eq!(desk.typist().text(), ("good", 4, 4));
    let knows = &desk.typist().knows;
    assert_eq!(knows.cause, Some(ChangeCause::Other));
    assert_eq!(knows.purpose, Some(ContentPurpose::Email));
    assert_eq!(desk.shown(RED), place);
}

#[test]
fn the_newest_suggestions_show_until_they_or_their_field_go() {
    let nothing = (OUTPUT.0, OUTPUT.1, 0, 0);
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    let field = desk.enable_field("text");
    desk.types(Typist::suggest);
    let place = desk.shown(RED);
    let (surface, popup) = desk.typist().show_popup(YELLOW);
    desk.rest();
    assert_eq!((desk.shown(YELLOW), desk.shown(RED)), (place, nothing));
    popup.destroy();
    surface.destroy();
    desk.rest();
    assert_eq!((desk.shown(YELLOW), desk.shown(RED)), (nothing, place));
    field.destroy();
    desk.rest();
    assert_eq!(desk.shown(RED), nothing);
}

#[test]
fn a_surface_shows_suggestions_only_once() {
    let mut desk = Desk::new(1.0);
    desk.open("Editor");
    desk.start_typist();
    desk.types(|typist| {
        typist.knows.breaks_a_rule = true;
        let (surface, _) = typist.show_popup(RED);
        let handle = typist.queue.handle();
        typist.method.get_input_popup_surface(&surface, &handle, ());
    });
    let error = desk.typist().connection.protocol_error();
    assert_eq!(error.expect("it broke a rule").code, 0);
    desk.key(LETTER);
    desk.rest();
    assert_eq!(desk.clients[0].told.keys.len(), 2, "the session goes on");
}

#[test]
fn suggestions_show_next_to_the_caret() {
    let mut desk = Desk::new(1.0);
    desk.open("A name that fills the field");
    desk.start_typist();
    desk.enable_field("text");
    desk.types(Typist::suggest);
    assert_eq!(
        desk.shown(RED),
        (30, 82, 60, 102),
        "below that of the client"
    );

    desk.open_rename();
    desk.key(END);
    desk.rest();
    let (left, top, right, bottom) = desk.shown(RED);
    assert_eq!((right - left, bottom - top), (30, 20));
    assert!(
        left > 100 && top > 60,
        "below the compositor's own: {left}, {top}"
    );
    desk.key(HOME);
    desk.rest();
    assert!(desk.shown(RED).0 < left, "it follows the caret");
    desk.key(ESCAPE);
    desk.rest();
    assert_eq!(desk.shown(RED), (OUTPUT.0, OUTPUT.1, 0, 0));
}

#[test]
fn a_program_that_the_compositor_did_not_start_cannot_be_the_input_method() {
    let mut desk = Desk::new(1.0);
    let (ours, theirs) = UnixStream::pair().expect("a socket pair");
    desk.compositor.connect(ours).expect("the client connects");
    let connection = Connection::from_socket(theirs).expect("the client connects");
    let listing = std::thread::spawn(move || {
        let globals: (GlobalList, EventQueue<Told>) =
            registry_queue_init(&connection).expect("the compositor has globals");
        let names = globals.0.contents().clone_list();
        names.into_iter().map(|global| global.interface).collect()
    });
    while !listing.is_finished() {
        desk.round(Duration::from_millis(1));
    }
    let names: Vec<String> = listing.join().expect("the client connects");
    assert!(names.contains(&ZwpTextInputManagerV3::interface().name.to_owned()));
    for secret in [
        ZwpInputMethodManagerV2::interface().name,
        ZwpVirtualKeyboardManagerV1::interface().name,
    ] {
        assert!(!names.iter().any(|name| name == secret));
    }
}

/// The codes of the keys that put the caret at the start and at the end.
const HOME: u32 = 110;
const END: u32 = 115;

impl Dispatch<ZwpInputMethodV2, ()> for Knows {
    fn event(
        knows: &mut Knows,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Knows>,
    ) {
        use zwp_input_method_v2::Event;
        match event {
            Event::Activate => (knows.is_active, knows.text) = (true, None),
            Event::Deactivate => knows.is_active = false,
            Event::SurroundingText {
                text,
                cursor,
                anchor,
            } => knows.text = Some((text, cursor, anchor)),
            Event::TextChangeCause { cause } => knows.cause = cause.into_result().ok(),
            Event::ContentType { hint, purpose } => {
                knows.hint = hint.into_result().expect("a known hint");
                knows.purpose = purpose.into_result().ok();
            }
            Event::Done => knows.dones += 1,
            Event::Unavailable => knows.unavailable += 1,
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for Knows {
    fn event(
        knows: &mut Knows,
        grab: &ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Knows>,
    ) {
        use zwp_input_method_keyboard_grab_v2::Event;
        match event {
            Event::Keymap { format, fd, size } => {
                let file = File::from(fd);
                let mut keymap = vec![0; size as usize];
                let read = file.read_exact_at(&mut keymap, 0);
                read.expect("the file is as long as it says");
                let end = keymap.iter().position(|byte| *byte == 0);
                assert_eq!(end, Some(keymap.len() - 1), "a zero ends the keymap");
                let fd: OwnedFd = file.into();
                knows.keyboard.keymap(format.into(), fd.as_fd(), size);
            }
            Event::Key {
                time, key, state, ..
            } => {
                if knows.grab.as_ref() != Some(grab) {
                    return;
                }
                let state: u32 = state.into();
                knows.keys.push((key + 8, state == 1));
                knows.held.hears(key + 8, state == 1);
                if let Some(waiting) = &mut knows.waiting {
                    waiting.push((key + 8, state == 1, time));
                } else if knows.hands_back {
                    knows.keyboard.key(time, key, state);
                }
            }
            Event::Modifiers { mods_depressed, .. } => knows.modifiers = mods_depressed,
            _ => {}
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Told {
    fn event(
        told: &mut Told,
        _: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Told>,
    ) {
        use zwp_text_input_v3::Event;
        let heard = &mut told.heard;
        match event {
            Event::CommitString { text } => heard.commits.extend(text),
            Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => {
                heard.preedits.extend(text);
                heard.cursors.push((cursor_begin, cursor_end));
            }
            Event::Enter { .. } => heard.enters += 1,
            Event::Leave { .. } => heard.leaves += 1,
            Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => heard.deleted.push((before_length, after_length)),
            Event::Done { serial } => heard.dones.push(serial),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Knows {
    fn event(
        _: &mut Knows,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Knows>,
    ) {
    }
}

delegate_noop!(Knows: ZwpInputMethodManagerV2);
delegate_noop!(Knows: ignore ZwpInputPopupSurfaceV2);
delegate_noop!(Knows: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Knows: ZwpVirtualKeyboardV1);
delegate_noop!(Knows: ignore WlSeat);
delegate_noop!(Knows: WlCompositor);
delegate_noop!(Knows: ignore WlSurface);
delegate_noop!(Knows: ignore wl_shm::WlShm);
delegate_noop!(Knows: WlShmPool);
delegate_noop!(Knows: ignore WlBuffer);
