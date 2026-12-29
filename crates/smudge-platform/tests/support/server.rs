//! Window systems for tests: headless servers that reach neither the session
//! nor the screen of whoever runs them.
//!
//! Every server and every client starts with an empty environment, without
//! the descriptors its parent may have left open, and with a private directory
//! for its sockets and a message bus of its own that starts no service.
//!
//! The servers have no network and a `/tmp` of their own, which `bwrap` gives
//! them. The compositor starts an X server beside it, whose lock and socket go
//! to `/tmp` whatever the environment says.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::fd::AsFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::globals::{BindError, GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::KeymapFormat;
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

#[path = "mutter.rs"]
pub(crate) mod mutter;
#[path = "screen.rs"]
pub(crate) mod screen;

/// The compositor's version in the checks that may not skip.
const COMPOSITOR: &str = "labwc 0.20.3 ";

/// How long a server or a client may take to do what a test waits for.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);

/// Closes every descriptor above the standard three, then becomes the program
/// in the arguments. A shell does it, because closing a descriptor by its
/// number is not safe in Rust.
const CLOSED: &str = r#"
for fd in /proc/self/fd/*; do
  fd=${fd##*/}
  if [ "$fd" -gt 2 ]; then eval "exec $fd>&-"; fi
done
exec "$@"
"#;

/// Runs the program in the arguments until the input ends, then kills it.
const GUARDED: &str =
    r#"trap '' HUP INT TERM; "$0" "$@" </dev/null & read -r _; kill -KILL $!; wait"#;

/// The configuration of a bus that everyone in the test may use and that
/// knows no service it could start.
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

/// The keys of the session's keyboard, which the compositor completes from the
/// files it is installed with.
const KEYMAP: &str = r#"xkb_keymap {
  xkb_keycodes { include "evdev+aliases(qwerty)" };
  xkb_types { include "complete" };
  xkb_compat { include "complete" };
  xkb_symbols {
    include "pc+us(altgr-intl)+ru:2+inet(evdev)+compose(menu)"
    replace key <FK16> { [ ISO_Enter ] };
    replace key <FK17> { [ 0xfd1e ] };
    replace key <FK18> { [ KP_Space ] };
  };
};
"#;

/// Returns whether a missing server fails a test instead of skipping it.
pub(crate) fn required() -> bool {
    std::env::var_os("SMUDGE_REQUIRE_SERVERS").is_some_and(|value| value == "1")
}

/// A process that ends with the test.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A server that ends with the test.
///
/// It runs below a shell that waits for the end of its input and then kills
/// it. The system closes that input however the test ends, so a test that is
/// killed leaves no server behind either.
pub(crate) struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

impl Server {
    /// Starts `program` with `variables` in the sandbox of `dir`, where its
    /// errors go to the file `errors`.
    fn start(
        program: &Command,
        variables: &[(&str, &str)],
        dir: &Path,
        errors: &str,
    ) -> Result<Server, String> {
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", GUARDED])
            .arg(program.get_program())
            .args(program.get_args());
        sandboxed(&shell, dir)
            .envs(variables.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(log(dir, errors)?)
            .spawn()
            .map(Server)
            .map_err(|error| format!("no shell starts: {error}"))
    }
}

/// Connects to `socket`, unless nobody takes the connection in time.
///
/// The system lets a connection wait for as long as the server is busy, so
/// another thread waits for it, which ends with the server.
fn connect(socket: PathBuf) -> Option<UnixStream> {
    let (answer, answered) = channel();
    thread::spawn(move || {
        let connected = wait_for(|| UnixStream::connect(&socket).ok());
        let _ = answer.send(connected);
    });
    answered.recv_timeout(PATIENCE).ok().flatten()
}

/// Returns what `program` says about its version.
///
/// # Errors
///
/// Returns that the program does not start in its sandbox.
fn version(program: &str, dir: &Path) -> Result<String, String> {
    let mut command = Command::new(program);
    command.arg("--version");
    let missing = || format!("{program} does not start, or bwrap does not");
    let mut command = sandboxed(&command, dir);
    let child = command.stdout(log(dir, "version")?).spawn();
    let mut process = Process(child.map_err(|_| missing())?);
    let ended = wait_for(|| process.0.try_wait().ok().flatten());
    if !ended.is_some_and(|status| status.success()) {
        return Err(missing());
    }
    fs::read_to_string(dir.join("version")).map_err(|_| missing())
}

/// A headless Wayland session: a compositor with two outputs, a seat with a
/// pointer and a keyboard, and a bus.
pub(crate) struct Wayland {
    _compositor: Server,
    _bus: Server,
    connection: Connection,
    globals: GlobalList,
    keyboard: ZwpVirtualKeyboardV1,
    pointer: ZwlrVirtualPointerV1,
    dir: PathBuf,
    socket: String,
}

impl Wayland {
    /// Starts a compositor that offers `needs`, each with at least its
    /// version, next to two outputs and a seat.
    ///
    /// # Errors
    ///
    /// Returns what is missing, which the caller reports as a skip or as a
    /// failure.
    pub(crate) fn start(name: &str, needs: &[(&str, u32)]) -> Result<Wayland, String> {
        Wayland::start_on(name, needs, None)
    }

    /// Starts the compositor as [`Wayland::start`] does, and lets it draw on the
    /// graphics card at `card`, so that it shows what apps draw on one.
    pub(crate) fn start_on(
        name: &str,
        needs: &[(&str, u32)],
        card: Option<&str>,
    ) -> Result<Wayland, String> {
        let program = std::env::var("SMUDGE_LABWC").unwrap_or_else(|_| String::from("labwc"));
        let dir = private_dir(name);
        let version = version(&program, &dir)?;
        if required() && !version.starts_with(COMPOSITOR) {
            return Err(format!("{COMPOSITOR}is needed, not {version}"));
        }
        let bus = start_bus(&dir)?;
        let config = dir.join("compositor");
        fs::create_dir_all(&config).map_err(|error| error.to_string())?;
        let mut compositor = Command::new(&program);
        compositor.arg("-C").arg(&config);
        let mut headless = vec![
            ("WLR_BACKENDS", "headless"),
            ("WLR_RENDERER", card.map_or("pixman", |_| "gles2")),
            ("WLR_HEADLESS_OUTPUTS", "2"),
        ];
        headless.extend(card.map(|card| ("WLR_RENDER_DRM_DEVICE", card)));
        let compositor = Server::start(&compositor, &headless, &dir, "compositor.log")?;
        let socket = wait_for(|| {
            let names = fs::read_dir(&dir).ok()?;
            names
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .find(|name| name.starts_with("wayland-") && !name.ends_with(".lock"))
        })
        .ok_or_else(|| format!("{program} opened no socket, see {}", dir.display()))?;
        let stream = connect(dir.join(&socket)).ok_or("the compositor takes no connection")?;
        let connection = Connection::from_socket(stream).map_err(|error| error.to_string())?;
        let (globals, _) = in_time(&connection, || registry_queue_init::<Watcher>(&connection))
            .map_err(|error| format!("the compositor names nothing it offers: {error}"))?;
        for (name, version) in needs {
            let offered = globals.contents().with_list(|list| {
                let named = list.iter().filter(|global| global.interface == *name);
                named.map(|global| global.version).max()
            });
            if offered.is_none_or(|offered| offered < *version) {
                return Err(format!("{name} {version} is needed, not {offered:?}"));
            }
        }
        let (keyboard, pointer) = devices(&connection, &globals, &dir)?;
        let session = Wayland {
            _compositor: compositor,
            _bus: bus,
            connection,
            globals,
            keyboard,
            pointer,
            dir,
            socket,
        };
        let outputs = session.outputs();
        if outputs != 2 {
            return Err(format!("two outputs are needed, not {outputs}"));
        }
        let seat = session.seat();
        if !seat.contains(Capability::Pointer | Capability::Keyboard) {
            return Err(format!("a pointer and a keyboard are needed, not {seat:?}"));
        }
        Ok(session)
    }

    /// Returns how many outputs the compositor has.
    fn outputs(&self) -> usize {
        self.globals.contents().with_list(|list| {
            list.iter()
                .filter(|global| global.interface == "wl_output")
                .count()
        })
    }

    /// Returns what the seat of the compositor can do.
    fn seat(&self) -> Capability {
        let mut queue = self.connection.new_event_queue();
        let mut watcher = Watcher::default();
        let _seat: WlSeat = self
            .globals
            .bind(&queue.handle(), 1..=1, ())
            .expect("the compositor has a seat");
        in_time(&self.connection, || queue.roundtrip(&mut watcher))
            .expect("the compositor tells of its seat");
        watcher.seat
    }

    /// Presses or releases the key that Linux numbers `code`.
    pub(crate) fn key(&self, code: u32, pressed: bool) {
        self.keyboard.key(0, code, u32::from(pressed));
        self.connection.flush().expect("the compositor listens");
    }

    /// Tells which modifiers are pressed, latched and locked, by their bits in the
    /// keymap, and which layout the keyboard has. The second one is Russian.
    pub(crate) fn modifiers(&self, held: [u32; 3], layout: u32) {
        let [pressed, latched, locked] = held;
        self.keyboard.modifiers(pressed, latched, locked, layout);
        self.connection.flush().expect("the compositor listens");
    }

    /// Writes `bytes` to the file `name` of the session, and returns its path.
    pub(crate) fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, bytes).expect("the directory is writable");
        path
    }

    /// Clicks at `x` and `y` of the output on the left.
    ///
    /// The outputs are beside each other, and each is 1280 by 720.
    pub(crate) fn click(&self, x: u32, y: u32) {
        const LEFT: u32 = 0x110;
        self.pointer.motion_absolute(0, x, y, 2560, 720);
        self.pointer.frame();
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.pointer.button(0, LEFT, state);
            self.pointer.frame();
        }
        self.connection.flush().expect("the compositor listens");
    }

    /// Moves the pointer to `x` and `y` of the output on the left.
    pub(crate) fn point(&self, x: u32, y: u32) {
        self.pointer.motion_absolute(0, x, y, 2560, 720);
        self.pointer.frame();
        self.connection.flush().expect("the compositor listens");
    }

    /// Presses or releases the primary button where the pointer is.
    pub(crate) fn press(&self, pressed: bool) {
        let state = if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        self.pointer.button(0, 0x110, state);
        self.pointer.frame();
        self.connection.flush().expect("the compositor listens");
    }

    /// Turns the wheel down by a notch at `x` and `y` of the output on the left.
    pub(crate) fn scroll(&self, x: u32, y: u32) {
        self.pointer.motion_absolute(0, x, y, 2560, 720);
        self.pointer.frame();
        self.pointer.axis_source(AxisSource::Wheel);
        self.pointer.axis_discrete(0, Axis::VerticalScroll, 15.0, 1);
        self.pointer.frame();
        self.connection.flush().expect("the compositor listens");
    }

    /// Returns the connection that the check has itself, and what it found there.
    pub(crate) fn own(&self) -> (&Connection, &GlobalList) {
        (&self.connection, &self.globals)
    }

    /// Returns the socket of the message bus.
    #[cfg(feature = "a11y")]
    pub(crate) fn bus(&self) -> PathBuf {
        self.dir.join("bus")
    }

    /// Prepares `program` as a client of this session, or of its X server while
    /// [`ON_X11`] is set.
    pub(crate) fn client(&self, program: &Command) -> Command {
        if ON_X11.load(Ordering::Relaxed) {
            let client = self.x11_client(program);
            return client.unwrap_or_else(|missing| panic!("{missing}"));
        }
        let mut command = private(program, &self.dir);
        command.env("WAYLAND_DISPLAY", &self.socket);
        command
    }

    /// Prepares `program` as a client of the X server beside the compositor,
    /// or returns that there is none.
    pub(crate) fn x11_client(&self, program: &Command) -> Result<Command, String> {
        let missing = |error| format!("the compositor has no X server: {error}");
        let mut sockets = fs::read_dir(self.temporary().join(".X11-unix")).map_err(missing)?;
        let socket = sockets
            .find_map(|entry| entry.ok()?.file_name().into_string().ok())
            .ok_or("the X server has no socket")?;
        let mut command = sandboxed(program, &self.dir);
        command.env("DISPLAY", socket.replacen('X', ":", 1));
        Ok(command)
    }

    /// Starts `program`, another server, in the sandbox of the compositor and as a
    /// client of it.
    #[cfg(feature = "x11")]
    pub(crate) fn serve(&self, program: &Command, errors: &str) -> Result<Server, String> {
        let variables = [("WAYLAND_DISPLAY", &*self.socket)];
        Server::start(program, &variables, &self.dir, errors)
    }

    /// Returns the directory that is `/tmp` for the compositor.
    pub(crate) fn temporary(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    /// Returns the titles of the windows that show something.
    pub(crate) fn titles(&self) -> Vec<String> {
        let mut queue = self.connection.new_event_queue();
        let mut watcher = Watcher::default();
        let manager: ZwlrForeignToplevelManagerV1 = self
            .globals
            .bind(&queue.handle(), 1..=1, ())
            .expect("the compositor lists its windows");
        for _ in 0..2 {
            in_time(&self.connection, || queue.roundtrip(&mut watcher))
                .expect("the compositor tells of its windows");
        }
        manager.stop();
        watcher.titles
    }
}

/// Gives the seat a keyboard and a pointer, which stay while they are held.
/// A compositor without a screen has neither.
fn devices(
    connection: &Connection,
    globals: &GlobalList,
    dir: &Path,
) -> Result<(ZwpVirtualKeyboardV1, ZwlrVirtualPointerV1), String> {
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let missing = |error: BindError| error.to_string();
    let seat: WlSeat = globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    let keyboards: ZwpVirtualKeyboardManagerV1 =
        globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    let pointers: ZwlrVirtualPointerManagerV1 =
        globals.bind(&handle, 1..=1, ()).map_err(missing)?;
    let keymap = dir.join("keymap");
    fs::write(&keymap, format!("{KEYMAP}\0")).map_err(|error| error.to_string())?;
    let file = fs::File::open(&keymap).map_err(|error| error.to_string())?;
    let keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
    keyboard.keymap(
        KeymapFormat::XkbV1.into(),
        file.as_fd(),
        KEYMAP.len() as u32 + 1,
    );
    let pointer = pointers.create_virtual_pointer(Some(&seat), &handle, ());
    in_time(connection, || queue.roundtrip(&mut Watcher::default()))
        .map_err(|error| format!("the compositor takes no keyboard and no pointer: {error}"))?;
    Ok((keyboard, pointer))
}

/// Collects what the compositor says about its windows and its seat.
struct Watcher {
    titles: Vec<String>,
    seat: Capability,
}

impl Default for Watcher {
    fn default() -> Watcher {
        Watcher {
            titles: Vec::new(),
            seat: Capability::empty(),
        }
    }
}

delegate_noop!(Watcher: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Watcher: ZwpVirtualKeyboardV1);
delegate_noop!(Watcher: ZwlrVirtualPointerManagerV1);
delegate_noop!(Watcher: ZwlrVirtualPointerV1);

impl Dispatch<WlSeat, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        _: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            watcher.seat = capabilities.into_result().unwrap_or(Capability::empty());
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Watcher {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Watcher {
    fn event(
        _: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        _: manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Watcher, ZwlrForeignToplevelManagerV1, [
        manager::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        window: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let handle::Event::Title { title } = event
            && window.is_alive()
        {
            watcher.titles.push(title);
        }
    }
}

/// Starts a bus in `dir` that has no service to start.
pub(crate) fn start_bus(dir: &Path) -> Result<Server, String> {
    version("dbus-daemon", dir)?;
    let socket = dir.join("bus");
    let config = dir.join("bus.conf");
    let text = BUS.replace("@SOCKET@", &socket.to_string_lossy());
    fs::write(&config, text).map_err(|error| error.to_string())?;
    let mut bus = Command::new("dbus-daemon");
    bus.arg("--nofork").arg("--config-file").arg(&config);
    let bus = Server::start(&bus, &[], dir, "bus.log")?;
    match wait_for(|| socket.exists().then_some(())) {
        Some(()) => Ok(bus),
        None => Err(format!("the bus opened no socket, see {}", dir.display())),
    }
}

/// The variable that lets an app with an ordinary first window run without the
/// windowing library.
pub(crate) const BACKEND: &str = "SMUDGE_BACKEND";

/// Whether [`private`] sets [`BACKEND`] for every program.
pub(crate) static NATIVE: AtomicBool = AtomicBool::new(false);

/// Whether [`Wayland::client`] prepares a client of the X server beside the compositor.
pub(crate) static ON_X11: AtomicBool = AtomicBool::new(false);

/// Returns `program` with its arguments as a command that gets
/// nothing of the caller's environment and descriptors, and its own place for
/// everything it would look for in a session.
pub(crate) fn private(program: &Command, dir: &Path) -> Command {
    let home = dir.join("home");
    let _ = fs::create_dir_all(&home);
    let mut command = Command::new("/bin/bash");
    command
        .args(["-c", CLOSED, "bash"])
        .arg(program.get_program())
        .args(program.get_args());
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_RUNTIME_DIR", dir)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", dir.join("bus").display()),
        )
        .stdin(Stdio::null());
    if NATIVE.load(Ordering::Relaxed) {
        command.env(BACKEND, "native");
    }
    command
}

/// Returns `program` as [`private`] does, but without a network and with an
/// empty directory for `/tmp`. What `program` needs of the shared one stays:
/// `dir` and the directories its paths are in, or the path alone where that
/// directory is `/tmp` itself.
fn sandboxed(program: &Command, dir: &Path) -> Command {
    let temporary = dir.join("tmp");
    let _ = fs::create_dir_all(&temporary);
    let mut sandbox = Command::new("bwrap");
    sandbox
        .args(["--unshare-net", "--dev-bind", "/", "/", "--bind"])
        .arg(&temporary)
        .arg("/tmp");
    let words = std::iter::once(program.get_program()).chain(program.get_args());
    let below = |dir: &&Path| dir.starts_with("/tmp") && *dir != "/tmp";
    let needed = words.map(Path::new).filter_map(|word| {
        let parent = word.parent()?;
        Some(if parent == Path::new("/tmp") {
            word
        } else {
            parent
        })
    });
    for shown in needed.chain([dir]).filter(below) {
        sandbox.arg("--bind-try").args([shown, shown]);
    }
    sandbox
        .arg("--")
        .arg(program.get_program())
        .args(program.get_args());
    private(&sandbox, dir)
}

/// Creates an empty directory below the target directory that only this user
/// can enter.
pub(crate) fn private_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .expect("the target directory is writable");
    dir
}

fn log(dir: &Path, name: &str) -> Result<fs::File, String> {
    fs::File::create(dir.join(name)).map_err(|error| error.to_string())
}

/// Runs `ask`, which waits for the compositor at the other end of `connection`.
/// The connection ends when that takes too long, and the wait with it.
pub(crate) fn in_time<T>(connection: &Connection, ask: impl FnOnce() -> T) -> T {
    let socket = connection.as_fd().try_clone_to_owned();
    let socket = UnixStream::from(socket.expect("a descriptor is free"));
    let (answered, waits) = channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            if waits.recv_timeout(PATIENCE) == Err(RecvTimeoutError::Timeout) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        });
        let answer = ask();
        drop(answered);
        answer
    })
}

/// Asks `ready` until it has an answer, or gives up.
pub(crate) fn wait_for<T>(mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = ready() {
            return Some(found);
        }
        if Instant::now() > end {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// A client whose lines the test reads and answers.
pub(crate) struct Client {
    process: Process,
    lines: Receiver<String>,
}

impl Client {
    /// Starts `command`, whose input stays open.
    pub(crate) fn start(mut command: Command) -> Client {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the test starts itself");
        let output = child.stdout.take().expect("the output is piped");
        let (send, lines) = channel();
        thread::spawn(move || {
            let printed = BufReader::new(output).lines();
            printed
                .map_while(Result::ok)
                .try_for_each(|line| send.send(line))
        });
        Client {
            process: Process(child),
            lines,
        }
    }

    /// Returns the client's process.
    pub(crate) fn id(&self) -> u32 {
        self.process.0.id()
    }

    /// Returns the next line the client prints, or `None` when it prints
    /// nothing for too long or has ended.
    pub(crate) fn line(&self) -> Option<String> {
        self.lines.recv_timeout(PATIENCE).ok()
    }

    /// Reads lines until one is `wanted`, however many come before it. Returns
    /// those, and the wanted one unless it does not come in time.
    pub(crate) fn until(
        &self,
        mut wanted: impl FnMut(&str) -> bool,
    ) -> (Vec<String>, Option<String>) {
        let end = Instant::now() + PATIENCE;
        let mut before = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if wanted(&line) => return (before, Some(line)),
                Ok(_) if left.is_zero() => return (before, None),
                Ok(line) => before.push(line),
                Err(_) => return (before, None),
            }
        }
    }

    /// Returns whether the client has ended.
    pub(crate) fn has_ended(&mut self) -> bool {
        self.process.0.try_wait().is_ok_and(|ended| ended.is_some())
    }

    /// Writes `line` to the client.
    pub(crate) fn say(&mut self, line: &str) {
        let input = self.process.0.stdin.as_mut().expect("the input is piped");
        writeln!(input, "{line}").expect("the client listens");
    }

    /// Tells the client to end, and returns whether it did without an error.
    pub(crate) fn finish(mut self) -> bool {
        if let Some(input) = &mut self.process.0.stdin {
            let _ = input.write_all(b"\n");
        }
        wait_for(|| self.process.0.try_wait().ok().flatten()).is_some_and(|status| status.success())
    }
}
