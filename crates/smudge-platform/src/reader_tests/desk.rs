//! The desktop of a test: a bus, the registry on it, a reader and the app it reads.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedObjectPath, Structure, Value};
use zbus::{MatchRule, Message, interface, message};

/// The variable that names the app a process shows.
pub(super) const SHOWS: &str = "SMUDGE_TEST_SHOWS";

/// How long anybody may take to do what a test waits for.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long an app that may have lost a question gets before it is asked again.
const KNOCK: Duration = Duration::from_secs(2);

/// How long nothing comes once everything is told.
const QUIET: Duration = Duration::from_millis(60);

/// The configuration of a bus that starts no service.
const BUS: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=@SOCKET@</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// The file with what the app says on its standard error.
const ERRORS: &str = "errors";

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const CACHE: &str = "/org/a11y/atspi/cache";
const NODES: &str = "/org/a11y/atspi/accessible/";
const NODE: &str = "org.a11y.atspi.Accessible";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The roles that a test may operate, by their numbers: checkboxes, combo boxes, menu
/// items, tabs, buttons and toggles. A link would start the browser of the machine.
const OPERATED: [&str; 8] = ["7", "8", "11", "35", "37", "43", "44", "62"];

/// The states in the order of their bits.
const STATES: &str = "invalid active armed busy checked collapsed defunct editable enabled \
    expandable expanded focusable focused has-tooltip horizontal iconified modal multi-line \
    multiselectable opaque pressed resizable selectable selected sensitive showing \
    single-line stale transient vertical visible manages-descendants indeterminate required \
    truncated animated invalid-entry supports-autocompletion selectable-text is-default \
    visited checkable has-popup read-only";

/// Whose an object is, and where it is there.
type Address = (String, OwnedObjectPath);

struct Bus(String);

#[interface(name = "org.a11y.Bus")]
impl Bus {
    fn get_address(&self) -> &str {
        &self.0
    }
}

struct Status(bool);

#[interface(name = "org.a11y.Status")]
impl Status {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        self.0
    }
}

struct Registry(Sender<Address>);

#[interface(name = "org.a11y.atspi.Socket")]
impl Registry {
    fn embed(&self, plug: Address, #[zbus(connection)] bus: &zbus::Connection) -> (Address,) {
        let _ = self.0.send(plug);
        let name = bus.unique_name().expect("a name on the bus").to_string();
        let root = OwnedObjectPath::try_from(ROOT).expect("a path");
        ((name, root),)
    }
}

/// A process that ends with the test.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A directory that ends with the test.
struct Place(PathBuf);

impl Drop for Place {
    fn drop(&mut self) {
        if thread::panicking() {
            let errors = std::fs::read_to_string(self.0.join(ERRORS));
            eprintln!("the app said: {}", errors.unwrap_or_default());
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a reader does to an object.
pub(super) struct Step {
    object: usize,
    interface: &'static str,
    member: &'static str,
    arguments: Vec<Value<'static>>,
}

pub(super) struct Desk {
    app: Address,
    /// What every object was called when it was read last.
    names: HashMap<String, usize>,
    objects: Vec<(String, Vec<String>)>,
    plugs: Receiver<Address>,
    signals: Receiver<Message>,
    /// How long nothing comes once everything is told.
    quiet: Duration,
    bus: Connection,
    /// Asks an app with the known adapter whether it listens yet, and waits only shortly.
    /// That adapter can lose what it is asked while it starts. The own one must not, so
    /// nobody asks it in this way.
    knocks: Option<Connection>,
    /// Tells the session whether accessibility is on.
    switch: Connection,
    says: ChildStdin,
    answers: Receiver<String>,
    shows: Process,
    session: Option<Process>,
    access: Option<Process>,
    place: Place,
}

impl Desk {
    /// Starts the app `name` on a desktop that has accessibility on. Nothing comes back
    /// on a machine without a message bus.
    pub(super) fn start(name: &str) -> Option<Desk> {
        Desk::with(name, "own", true)
    }

    /// Starts the app `name` with the adapter that `adapter` names, on a desktop that has
    /// accessibility on or not.
    pub(super) fn with(name: &str, adapter: &str, on: bool) -> Option<Desk> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let place = format!("bus-{name}-{}-{number}", std::process::id());
        let place = std::env::temp_dir().join(place);
        std::fs::create_dir_all(&place).expect("the directory is writable");
        let place = Place(place);
        let (session, address) = daemon(&place.0, "session")?;
        let (access, reached) = daemon(&place.0, "access")?;
        let switch = Builder::address(address.as_str())
            .and_then(|bus| {
                bus.serve_at("/org/a11y/bus", Bus(reached.clone()))?
                    .serve_at("/org/a11y/bus", Status(on))?
                    .name("org.a11y.Bus")?
                    .build()
            })
            .expect("the bus takes the services");
        let (sender, plugs) = channel();
        let bus = Builder::address(reached.as_str())
            .and_then(|bus| {
                bus.method_timeout(PATIENCE)
                    .serve_at(ROOT, Registry(sender))?
                    .name("org.a11y.atspi.Registry")?
                    .build()
            })
            .expect("the bus takes the registry");
        let knocks = (adapter != "own").then(|| {
            Builder::address(reached.as_str())
                .and_then(|bus| bus.method_timeout(KNOCK).build())
                .expect("the bus takes another reader")
        });
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .path_namespace("/org/a11y/atspi")
            .expect("a path")
            .build();
        let heard = MessageIterator::for_match_rule(rule, &bus, Some(1 << 16));
        let heard = heard.expect("the bus takes the rule");
        let (tell, signals) = channel();
        thread::spawn(move || {
            for message in heard.map_while(Result::ok) {
                if tell.send(message).is_err() {
                    return;
                }
            }
        });

        let program = std::env::current_exe().expect("this program has a file");
        let mut shows = Command::new(program);
        shows
            .args(["--exact", "--nocapture", "--test-threads=1"])
            .arg("reader::tests::shows_what_a_test_asks_for")
            .env_clear()
            // Nothing is there, so the app starts no program of the machine.
            .env("PATH", &place.0)
            .env("HOME", &place.0)
            .env("XDG_RUNTIME_DIR", &place.0)
            .env("DBUS_SESSION_BUS_ADDRESS", &address)
            .env(SHOWS, name)
            .env(super::app::ADAPTER, adapter)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(place.0.join(ERRORS)).expect("the directory is writable"));
        let mut shows = shows.spawn().expect("this program starts again");
        let says = shows.stdin.take().expect("the input is a pipe");
        let output = shows.stdout.take().expect("the output is a pipe");
        let (tell, answers) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let _ = tell.send(line);
            }
        });
        let shows = Process(shows);
        let mut desk = Desk {
            app: (
                String::new(),
                OwnedObjectPath::try_from(ROOT).expect("a path"),
            ),
            plugs,
            quiet: if adapter == "own" { QUIET } else { 2 * QUIET },
            names: HashMap::new(),
            objects: Vec::new(),
            signals,
            bus,
            knocks,
            says,
            answers,
            shows,
            switch,
            session: Some(session),
            access: Some(access),
            place,
        };
        if on {
            desk.meet();
        }
        Some(desk)
    }

    /// Waits until the app came to the registry.
    pub(super) fn await_app(&mut self) {
        let plug = self.plugs.recv_timeout(PATIENCE);
        self.app = plug.expect("the app comes");
    }

    /// Waits until the app came to the registry and shows a window. An app that left again
    /// comes back under another name, so the newest one counts.
    pub(super) fn meet(&mut self) {
        self.await_app();
        if let Some(knocks) = &self.knocks {
            let to = Some(self.app.0.as_str());
            wait_for("an answer", || {
                let answer = knocks.call_method(to, ROOT, Some(NODE), "GetChildren", &());
                answer.ok()
            });
        }
        wait_for("a window", || {
            if let Some(plug) = self.plugs.try_iter().last() {
                self.app = plug;
            }
            (self.windows() > 0).then_some(())
        });
        self.hear();
    }

    /// Counts the windows of the app.
    pub(super) fn windows(&self) -> usize {
        self.children(ROOT).len()
    }

    /// Waits until the app left the bus of assistive technology, and asks it nothing.
    pub(super) fn await_leave(&self) {
        let bus = DBusProxy::new(&self.bus).expect("the bus answers");
        wait_for("the app to leave", || {
            let app = self.app.0.as_str().try_into().expect("the name of the app");
            let stays = bus.name_has_owner(app).expect("the bus answers");
            (!stays).then_some(())
        });
    }

    /// Waits until the app shows `count` windows.
    pub(super) fn await_windows(&self, count: usize) {
        wait_for("the windows", || (self.windows() == count).then_some(()));
    }

    /// Focuses the first text of the last reading that can be edited.
    pub(super) fn focus_text(&mut self) {
        let mut all = self.objects.iter();
        let text = all.find(|(_, has)| has.iter().any(|one| one.ends_with("EditableText")));
        let (path, _) = text.expect("the app has a text");
        let answer = self.answer(path, "org.a11y.atspi.Component", "GrabFocus", &[]);
        assert_eq!(answer, "true");
        self.hear();
    }

    /// Turns the accessibility of the desktop on or off.
    pub(super) fn turn(&mut self, on: bool) {
        let server = self.switch.object_server();
        let status = server.interface::<_, Status>("/org/a11y/bus");
        let status = status.expect("the service is there");
        status.get_mut().0 = on;
        let told = zbus::block_on(status.get().is_enabled_changed(status.signal_emitter()));
        told.expect("the bus takes the signal");
    }

    /// Ends the registry and starts another one.
    pub(super) fn restart_registry(&mut self) {
        for change in [
            Connection::release_name::<&str>,
            |bus: &Connection, name| bus.request_name(name).map(|()| true),
        ] {
            change(&self.bus, "org.a11y.atspi.Registry").expect("the bus changes the name");
        }
    }

    /// Returns what the app said on its standard error.
    pub(super) fn errors(&self) -> String {
        std::fs::read_to_string(self.place.0.join(ERRORS)).expect("the app has a file for them")
    }

    /// Whether the app has a thread for the message buses.
    pub(super) fn has_bus_thread(&self) -> bool {
        let tasks = std::fs::read_dir(format!("/proc/{}/task", self.shows.0.id()));
        let mut tasks = tasks.expect("the app runs").flatten();
        tasks.any(|task| {
            std::fs::read_to_string(task.path().join("comm"))
                .is_ok_and(|name| name.trim() == "smudge-bus")
        })
    }

    /// Waits until that thread ended, which it does a moment after the last window went.
    pub(super) fn await_bus_thread_end(&self) {
        wait_for("the end of the thread", || {
            (!self.has_bus_thread()).then_some(())
        });
    }

    /// Ends the bus of assistive technology under everybody.
    pub(super) fn end_access(&mut self) {
        self.access = None;
    }

    /// Ends the bus of the session under everybody.
    pub(super) fn end_session(&mut self) {
        self.session = None;
    }

    /// Returns how many hundredths of a second the app has worked.
    pub(super) fn worked(&self) -> u64 {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.shows.0.id()));
        let stat = stat.expect("the app runs");
        let (_, fields) = stat.rsplit_once(')').expect("a name in brackets");
        let times = fields.split_whitespace().skip(11).take(2);
        times.map(|time| time.parse::<u64>().expect("a time")).sum()
    }

    /// Lets the app do what `line` says, without waiting for it.
    pub(super) fn tell_app(&mut self, line: &str) {
        writeln!(self.says, "{line}").expect("the app listens");
    }

    /// Returns the names of the members that came until nothing is left to tell.
    pub(super) fn told(&mut self) -> Vec<String> {
        let heard = self.hear();
        let member = |one: &Message| one.header().member().map(ToString::to_string);
        heard.iter().filter_map(member).collect()
    }

    /// Asks the app for everything it holds and returns how many objects that is.
    pub(super) fn cached(&self) -> usize {
        let answer = self.ask(CACHE, "org.a11y.atspi.Cache", "GetItems", &[]);
        let items = answer.map(|answer| {
            let body = answer.body();
            let items = body.deserialize::<Structure<'_>>();
            match items.expect("a body").fields() {
                [Value::Array(items)] => items.len(),
                _ => 0,
            }
        });
        items.unwrap_or(0)
    }

    /// Returns the interfaces, methods and properties that an object describes. Signals are
    /// left out, because readers follow them without a description.
    fn described(&self, path: &str) -> String {
        let answer = self.ask(
            path,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            &[],
        );
        let text = answer.and_then(|answer| answer.body().deserialize::<String>());
        let text = text.expect("the object describes itself");
        let named = text.split('<').filter_map(|tag| {
            let (kind, rest) = tag.split_once(" name=\"")?;
            let member = matches!(kind, "interface" | "method" | "property");
            member.then(|| rest.split('"').next().unwrap_or_default())
        });
        let mut named: Vec<_> = named.collect();
        named.sort_unstable();
        named.join(" ")
    }

    /// Returns the objects of the last reading with their numbers, at most `most` of each
    /// role.
    fn some(&self, most: usize) -> Vec<(usize, String, Vec<String>)> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut some = Vec::new();
        for (number, (path, interfaces)) in self.objects.iter().enumerate() {
            let role = self.answer(path, NODE, "GetRole", &[]);
            let seen = seen.entry(role).or_default();
            *seen += 1;
            if *seen <= most {
                some.push((number, path.clone(), interfaces.clone()));
            }
        }
        some
    }

    /// Asks objects of every role in the last reading for all that its interfaces have, also with
    /// arguments that make no sense.
    pub(super) fn question(&self) -> Vec<String> {
        let mut record = Vec::new();
        let i = |number: i32| Value::I32(number);
        let u = |number: u32| Value::U32(number);
        for (number, path, interfaces) in &self.some(2) {
            record.push(format!("#{number} has {}", self.described(path)));
            let mut ask = |interface: &str, member: &str, arguments: &[Value<'static>]| {
                let answer = self.answer(path, interface, member, arguments);
                let with: Vec<_> = arguments.iter().map(|one| self.show(one)).collect();
                let short = interface.rsplit('.').next().unwrap_or_default();
                let with = with.join(", ");
                record.push(format!("#{number} {short}.{member}({with}) {answer}"));
            };
            for member in ["GetRole", "GetChildren", "GetApplication", "GetInterfaces"] {
                ask(NODE, member, &[]);
            }
            for member in ["GetLocalizedRoleName", "GetAttributes", "Nothing"] {
                ask(NODE, member, &[]);
            }
            for index in [0, 1, 1000, -1] {
                ask(NODE, "GetChildAtIndex", &[i(index)]);
            }
            ask(NODE, "GetChildAtIndex", &["0".into()]);
            ask("org.example.Nothing", "Nothing", &[]);
            ask("org.freedesktop.DBus.Peer", "Ping", &[]);
            for name in ["Name", "Parent", "Nothing"] {
                ask(PROPERTIES, "Get", &[NODE.into(), name.into()]);
            }
            let name = Value::Value(Box::new("new".into()));
            ask(PROPERTIES, "Set", &[NODE.into(), "Name".into(), name]);
            for interface in interfaces {
                let points = [(0, 0), (30, 90), (-5, 5000)];
                match interface.rsplit('.').next().unwrap_or_default() {
                    "Component" => {
                        for space in 0..4 {
                            ask(interface, "GetExtents", &[u(space)]);
                            for (x, y) in points {
                                let at = [i(x), i(y), u(space)];
                                ask(interface, "Contains", &at);
                                ask(interface, "GetAccessibleAtPoint", &at);
                            }
                        }
                        ask(interface, "GetLayer", &[]);
                    }
                    "Action" => {
                        for member in [
                            "GetName",
                            "GetLocalizedName",
                            "GetDescription",
                            "GetKeyBinding",
                        ] {
                            ask(interface, member, &[i(0)]);
                            ask(interface, member, &[i(1)]);
                        }
                        ask(interface, "DoAction", &[i(1)]);
                    }
                    "Image" => {
                        for space in 0..3 {
                            ask(interface, "GetImageExtents", &[u(space)]);
                            ask(interface, "GetImagePosition", &[u(space)]);
                        }
                        ask(interface, "GetImageSize", &[]);
                    }
                    "Selection" => {
                        for index in [0, 1, 1000, -1] {
                            ask(interface, "GetSelectedChild", &[i(index)]);
                            ask(interface, "IsChildSelected", &[i(index)]);
                        }
                        ask(interface, "SelectAll", &[]);
                        ask(interface, "ClearSelection", &[]);
                    }
                    "Text" => {
                        for offset in [0, 1, 4, 7, 40, 100_000, -1] {
                            for unit in 0..6 {
                                ask(interface, "GetStringAtOffset", &[i(offset), u(unit)]);
                            }
                            ask(interface, "GetText", &[i(offset), i(offset + 3)]);
                            ask(interface, "GetText", &[i(offset), i(-1)]);
                            ask(interface, "GetAttributes", &[i(offset)]);
                            ask(interface, "GetAttributeRun", &[i(offset), true.into()]);
                            ask(interface, "GetAttributeValue", &[i(offset), "size".into()]);
                            for space in 0..3 {
                                let at = [i(offset), u(space)];
                                ask(interface, "GetCharacterExtents", &at);
                                let range = [i(0), i(offset), u(space)];
                                ask(interface, "GetRangeExtents", &range);
                            }
                        }
                        for (x, y) in points {
                            ask(interface, "GetOffsetAtPoint", &[i(x), i(y), u(1)]);
                        }
                        ask(interface, "GetDefaultAttributes", &[]);
                        for index in [0, 1, -1] {
                            ask(interface, "GetSelection", &[i(index)]);
                        }
                        ask(interface, "SetCaretOffset", &[i(100_000)]);
                        ask(interface, "RemoveSelection", &[i(1)]);
                    }
                    "EditableText" => {
                        ask(interface, "CopyText", &[i(0), i(1)]);
                        ask(interface, "DeleteText", &[i(0), i(1)]);
                    }
                    _ => {}
                }
            }
        }
        record
    }

    /// Waits until the app did everything it heard of.
    pub(super) fn settle(&mut self) {
        writeln!(self.says, "answer").expect("the app listens");
        loop {
            let line = self.answers.recv_timeout(PATIENCE);
            if line.expect("the app answers").ends_with("answer") {
                return;
            }
        }
    }

    /// Returns the signals up to the moment when nothing is left to tell.
    fn hear(&mut self) -> Vec<Message> {
        self.settle();
        let mut heard = Vec::new();
        loop {
            match self.signals.recv_timeout(self.quiet) {
                Ok(message) => heard.push(message),
                Err(RecvTimeoutError::Timeout) => return heard,
                Err(RecvTimeoutError::Disconnected) => panic!("the bus ended"),
            }
        }
    }

    /// Asks the object at `path` for `member` and returns the answer.
    fn ask(
        &self,
        path: &str,
        interface: &str,
        member: &str,
        arguments: &[Value<'static>],
    ) -> zbus::Result<Message> {
        let to = Some(self.app.0.as_str());
        if arguments.is_empty() {
            return self.bus.call_method(to, path, Some(interface), member, &());
        }
        let mut all = zbus::zvariant::StructureBuilder::new();
        for one in arguments {
            all = all.append_field(one.try_clone().expect("a plain value"));
        }
        let all: Structure<'static> = all.build().expect("there is an argument");
        self.bus
            .call_method(to, path, Some(interface), member, &all)
    }

    fn children(&self, path: &str) -> Vec<String> {
        let answer = self.ask(path, NODE, "GetChildren", &[]);
        let children = answer.and_then(|answer| answer.body().deserialize::<Vec<Address>>());
        let children = children.unwrap_or_default().into_iter();
        children.map(|(_, path)| path.to_string()).collect()
    }

    /// Writes what `path` answers to a question, in the names of the last reading.
    fn answer(
        &self,
        path: &str,
        interface: &str,
        member: &str,
        arguments: &[Value<'static>],
    ) -> String {
        match self.ask(path, interface, member, arguments) {
            Ok(answer) => self.tell(&answer),
            Err(zbus::Error::MethodError(name, ..)) => {
                format!("fails with {}", name.rsplit('.').next().unwrap_or_default())
            }
            Err(error) => format!("fails with {error}"),
        }
    }

    /// Writes the body of `message`.
    fn tell(&self, message: &Message) -> String {
        let body = message.body();
        let Ok(body) = body.deserialize::<Structure<'_>>() else {
            return String::new();
        };
        let fields: Vec<_> = body.fields().iter().map(|one| self.show(one)).collect();
        fields.join(", ")
    }

    fn show(&self, value: &Value<'_>) -> String {
        let all = |values: &mut dyn Iterator<Item = &Value<'_>>| {
            let each: Vec<_> = values.map(|one| self.show(one)).collect();
            each.join(", ")
        };
        match value {
            Value::Str(text) => {
                let desk = self.bus.unique_name().map(|name| name.as_str());
                let program = std::env::current_exe().ok();
                let program = program.as_ref().and_then(|path| path.file_name()?.to_str());
                match text.as_str() {
                    text if text == self.app.0 => "app".into(),
                    text if Some(text) == desk => "desk".into(),
                    text if Some(text) == program => "program".into(),
                    text => format!("{text:?}"),
                }
            }
            Value::ObjectPath(path) => self.name(path.as_str()),
            Value::Array(array) => format!("[{}]", all(&mut array.iter())),
            Value::Structure(one) => format!("({})", all(&mut one.fields().iter())),
            Value::Dict(dict) => {
                let pairs = dict.iter();
                let pair = |(key, value)| format!("{}: {}", self.show(key), self.show(value));
                let mut pairs: Vec<_> = pairs.map(pair).collect();
                pairs.sort_unstable();
                format!("{{{}}}", pairs.join(", "))
            }
            Value::Value(one) => self.show(one),
            Value::F64(number) => format!("{number:?}"),
            Value::I32(number) => number.to_string(),
            Value::U32(number) => number.to_string(),
            Value::Bool(is) => is.to_string(),
            other => format!("{other:?}"),
        }
    }

    /// Names an object by its number in the last reading.
    fn name(&self, path: &str) -> String {
        match self.names.get(path) {
            Some(number) => format!("#{number}"),
            None if path.starts_with(NODES) && path != ROOT => "#new".into(),
            None => path.rsplit('/').next().unwrap_or_default().into(),
        }
    }

    /// Finds every object of the app and numbers them from the top.
    fn walk(&mut self) {
        self.names.clear();
        self.objects.clear();
        let mut left = vec![String::from(ROOT)];
        while let Some(path) = left.pop() {
            let children = self.children(&path);
            left.extend(children.into_iter().rev());
            let interfaces = self.ask(&path, NODE, "GetInterfaces", &[]);
            let interfaces = interfaces.and_then(|answer| answer.body().deserialize());
            self.names.insert(path.clone(), self.objects.len());
            self.objects.push((path, interfaces.unwrap_or_default()));
        }
    }

    /// Records every object with what it says of itself.
    pub(super) fn read(&mut self) -> String {
        self.walk();
        let mut record = String::new();
        for (number, (path, interfaces)) in self.objects.iter().enumerate() {
            let ask = |interface: &str, member: &str, arguments: &[Value<'static>]| {
                self.answer(path, interface, member, arguments)
            };
            let states = self.ask(path, NODE, "GetState", &[]);
            let states = states.and_then(|answer| answer.body().deserialize::<Vec<u32>>());
            let states = states.unwrap_or_default();
            let on = STATES.split_whitespace().enumerate().filter(|(bit, _)| {
                states
                    .get(bit / 32)
                    .is_some_and(|word| word >> (bit % 32) & 1 == 1)
            });
            let on: Vec<_> = on.map(|(_, name)| name).collect();
            let role = ask(NODE, "GetRole", &[]);
            let _ = writeln!(record, "#{number} role {role} is {}", on.join(" "));
            for interface in interfaces {
                let short = interface.rsplit('.').next().unwrap_or_default();
                let all = ask(PROPERTIES, "GetAll", &[Value::from(interface.clone())]);
                let _ = writeln!(record, "    {short} {all}");
                let more: &[(&str, &[Value<'static>])] = match short {
                    "Accessible" => &[
                        ("GetIndexInParent", &[]),
                        ("GetRelationSet", &[]),
                        ("GetAttributes", &[]),
                    ],
                    "Action" => &[("GetActions", &[])],
                    "Component" => &[("GetExtents", &[Value::U32(1)])],
                    "Text" => &[
                        ("GetText", &[Value::I32(0), Value::I32(-1)]),
                        ("GetNSelections", &[]),
                        ("GetStringAtOffset", &[Value::I32(1), Value::U32(1)]),
                        ("GetStringAtOffset", &[Value::I32(1), Value::U32(3)]),
                        ("GetAttributes", &[Value::I32(0)]),
                    ],
                    "Selection" => &[("GetSelectedChild", &[Value::I32(0)])],
                    _ => &[],
                };
                for (member, arguments) in more {
                    let answer = ask(interface, member, arguments);
                    let _ = writeln!(record, "        {member} {answer}");
                }
            }
        }
        record
    }

    /// Returns what a reader can do to `most` objects of each role in the last reading. Only the roles
    /// that are known to stay within the app are operated.
    pub(super) fn steps(&self, most: usize) -> Vec<Step> {
        let mut steps = Vec::new();
        for (object, path, interfaces) in self.some(most) {
            let role = self.answer(&path, NODE, "GetRole", &[]);
            let operated = OPERATED.contains(&role.as_str());
            let mut step = |interface, member, arguments| {
                steps.push(Step {
                    object,
                    interface,
                    member,
                    arguments,
                });
            };
            for interface in interfaces {
                match interface.rsplit('.').next().unwrap_or_default() {
                    "Component" => step("org.a11y.atspi.Component", "GrabFocus", vec![]),
                    "EditableText" => {
                        let text = vec![Value::from("na\u{ef}ve \u{1f469}\u{200d}\u{1f680} words")];
                        step("org.a11y.atspi.EditableText", "SetTextContents", text);
                        let offset = vec![Value::I32(3)];
                        step("org.a11y.atspi.Text", "SetCaretOffset", offset);
                        let range = vec![Value::I32(0), Value::I32(2), Value::I32(6)];
                        step("org.a11y.atspi.Text", "SetSelection", range);
                    }
                    "Value" => {
                        let more = Value::Value(Box::new(Value::F64(5.0)));
                        let name = Value::from("org.a11y.atspi.Value");
                        step(PROPERTIES, "Set", vec![name, "CurrentValue".into(), more]);
                    }
                    "Selection" => {
                        step(
                            "org.a11y.atspi.Selection",
                            "SelectChild",
                            vec![Value::I32(1)],
                        );
                    }
                    "Action" if operated => {
                        step("org.a11y.atspi.Action", "DoAction", vec![Value::I32(0)])
                    }
                    _ => {}
                }
            }
        }
        steps
    }

    /// Takes `step` and records the answer with every signal that follows.
    pub(super) fn take(&mut self, step: &Step) -> String {
        let Some((path, _)) = self.objects.get(step.object) else {
            return String::new();
        };
        let arguments: Vec<_> = step.arguments.iter().map(|one| self.show(one)).collect();
        let answer = self.answer(path, step.interface, step.member, &step.arguments);
        let what = format!("#{} {}", step.object, step.member);
        let title = format!("{what}({}) {answer}", arguments.join(", "));
        self.follow(&title)
    }

    /// Lets the app do what `line` says and records every signal that follows.
    pub(super) fn say(&mut self, line: &str) -> String {
        writeln!(self.says, "{line}").expect("the app listens");
        self.follow(line)
    }

    /// Records the signals that follow what `title` names.
    ///
    /// The focus and the windows are told of in order, and so is all of one object. The
    /// objects of a change are in no order, and neither are the children of one, so they
    /// are ordered by what is told of them.
    fn follow(&mut self, title: &str) -> String {
        let heard = self.hear();
        let heard = heard.iter().map(|one| {
            let header = one.header();
            let path = header.path().map(ToString::to_string).unwrap_or_default();
            let member = header.member().map(ToString::to_string).unwrap_or_default();
            let text = format!("{} {member} {}", self.name(&path), self.tell(one));
            (path, member, text)
        });
        let heard: Vec<_> = heard.collect();
        let told = heard.iter().map(|(path, member, text)| {
            let key = match member.as_str() {
                "Activate" | "Deactivate" => (0, String::new()),
                "StateChanged" if text.contains("\"focused\"") || text.contains("\"active\"") => {
                    (0, String::new())
                }
                "ChildrenChanged" | "AddAccessible" | "RemoveAccessible" => (2, text.clone()),
                _ => {
                    let own = heard.iter().filter(|(other, ..)| other == path);
                    (1, own.map(|(.., text)| text.as_str()).collect())
                }
            };
            (key, text)
        });
        let mut told: Vec<_> = told.collect();
        told.sort_by(|(one, _), (other, _)| one.cmp(other));
        let mut record = format!("\n{title}\n");
        for (_, text) in told {
            let _ = writeln!(record, "    {text}");
        }
        record
    }
}

/// Starts the bus `name` in `place` and returns it with its address. Nothing comes back
/// on a machine without a message bus.
fn daemon(place: &Path, name: &str) -> Option<(Process, String)> {
    let (socket, config) = (place.join(name), place.join(format!("{name}.conf")));
    let text = BUS.replace("@SOCKET@", &socket.to_string_lossy());
    std::fs::write(&config, text).expect("the directory is writable");
    let mut daemon = Command::new("dbus-daemon");
    daemon.arg("--nofork").arg("--config-file").arg(&config);
    let daemon = match daemon.stdin(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(daemon) => Process(daemon),
        Err(error) => {
            let required = std::env::var_os("SMUDGE_REQUIRE_SERVERS");
            assert!(required.is_none_or(|value| value != "1"), "{error}");
            eprintln!("skipped, because dbus-daemon does not start: {error}");
            return None;
        }
    };
    wait_for("the bus", || socket.exists().then_some(()));
    Some((daemon, format!("unix:path={}", socket.display())))
}

/// Waits until `found` finds something.
fn wait_for<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(Instant::now() < end, "nobody sees {what}");
        thread::sleep(Duration::from_millis(5));
    }
}
