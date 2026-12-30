//! The desktop of a test: a bus, the registry on it, a reader and the app it reads.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedObjectPath, Structure, Value};
use zbus::{MatchRule, Message, interface, message};

/// The variable that names the app a process shows.
pub(super) const SHOWS: &str = "SMUDGE_TEST_SHOWS";

/// How long anybody may take to do what a test waits for.
const PATIENCE: Duration = Duration::from_secs(20);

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

const ROOT: &str = "/org/a11y/atspi/accessible/root";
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
    signals: Receiver<Message>,
    bus: Connection,
    says: ChildStdin,
    answers: Receiver<String>,
    _shows: Process,
    _daemon: Process,
    _place: Place,
}

impl Desk {
    /// Starts the app `name` on a desktop that has accessibility on. Nothing comes back
    /// on a machine without a message bus.
    pub(super) fn start(name: &str) -> Option<Desk> {
        let place = std::env::temp_dir().join(format!("bus-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&place).expect("the directory is writable");
        let place = Place(place);
        let (socket, config) = (place.0.join("bus"), place.0.join("bus.conf"));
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

        let address = format!("unix:path={}", socket.display());
        let (sender, plugs) = channel();
        let bus = Builder::address(address.as_str())
            .and_then(|bus| {
                bus.method_timeout(PATIENCE)
                    .serve_at("/org/a11y/bus", Bus(address.clone()))?
                    .serve_at("/org/a11y/bus", Status(true))?
                    .serve_at(ROOT, Registry(sender))?
                    .name("org.a11y.Bus")?
                    .name("org.a11y.atspi.Registry")?
                    .build()
            })
            .expect("the bus takes the services");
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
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
        let app = plugs.recv_timeout(PATIENCE).expect("the app comes");
        let mut desk = Desk {
            app,
            names: HashMap::new(),
            objects: Vec::new(),
            signals,
            bus,
            says,
            answers,
            _shows: shows,
            _daemon: daemon,
            _place: place,
        };
        wait_for("a window", || {
            (!desk.children(ROOT).is_empty()).then_some(())
        });
        desk.hear();
        Some(desk)
    }

    /// Waits until the app did everything it heard of.
    fn settle(&mut self) {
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
            match self.signals.recv_timeout(QUIET) {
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

    /// Returns what a reader can do to the objects of the last reading. Only the roles
    /// that are known to stay within the app are operated.
    pub(super) fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        for (object, (path, interfaces)) in self.objects.iter().enumerate() {
            let role = self.answer(path, NODE, "GetRole", &[]);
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
    /// objects of a change are in no order, and neither are the children of one.
    fn follow(&mut self, title: &str) -> String {
        let heard = self.hear();
        let told = heard.iter().map(|one| {
            let header = one.header();
            let path = header.path().map(|path| self.name(path.as_str()));
            let path = path.unwrap_or_default();
            let member = header.member().map(ToString::to_string).unwrap_or_default();
            let text = format!("{path} {member} {}", self.tell(one));
            let key = match member.as_str() {
                "Activate" | "Deactivate" => (0, String::new()),
                "StateChanged" if text.contains("\"focused\"") || text.contains("\"active\"") => {
                    (0, String::new())
                }
                "ChildrenChanged" | "AddAccessible" | "RemoveAccessible" => (2, text.clone()),
                _ => (1, path),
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
