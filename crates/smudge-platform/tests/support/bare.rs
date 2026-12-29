//! An X server without a window manager, whose mouse and keyboard a check moves
//! itself.

use std::os::unix::net::UnixStream;
use std::process::Command;

use x11rb::connection::Connection as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, AutoRepeatMode, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeKeyboardControlAux,
    ConnectionExt as _, ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use crate::server::screen::Picture;
use crate::server::{Server, Wayland, wait_for};

/// The number of the X server without a window manager.
const DISPLAY: &str = ":7";

/// The variable with another program to use as that server, and its arguments. Its screen
/// has 800 by 600 pixels.
const SERVER: &str = "SMUDGE_X_SERVER";

/// An X server without a window manager.
pub(crate) struct Bare {
    pub(crate) session: Wayland,
    _server: Server,
    pub(crate) connection: RustConnection,
    pub(crate) root: Window,
}

impl Bare {
    /// Starts the server beside a compositor of its own.
    ///
    /// # Errors
    ///
    /// Returns what is missing.
    pub(crate) fn start(name: &str) -> Result<Bare, String> {
        Bare::start_with(name, &[])
    }

    /// Starts the server as [`Bare::start`] does, with more `arguments`.
    pub(crate) fn start_with(name: &str, arguments: &[&str]) -> Result<Bare, String> {
        let session = Wayland::start(name, &[("zwlr_layer_shell_v1", 4)])?;
        let words = std::env::var(SERVER);
        let words = words.unwrap_or_else(|_| String::from("Xwayland -geometry 800x600"));
        let mut words = words.split_whitespace();
        let mut server = Command::new(words.next().ok_or("the server has no name")?);
        server
            .args([DISPLAY, "-noreset", "-ac"])
            .args(words)
            .args(arguments);
        let server = session.serve(&server, "bare.log")?;
        let socket = session.temporary().join(".X11-unix/X7");
        let stream = wait_for(|| UnixStream::connect(&socket).ok());
        let stream = stream.ok_or("Xwayland takes no connection")?;
        let (stream, _) =
            DefaultStream::from_unix_stream(stream).map_err(|error| error.to_string())?;
        let connection = RustConnection::connect_to_stream(stream, 0);
        let connection = connection.map_err(|error| error.to_string())?;
        let root = connection.setup().roots[0].root;
        connection
            .xfixes_query_version(5, 0)
            .map_err(|error| error.to_string())?;
        // A busy machine can hold a key down for long enough that the server repeats it.
        let once = ChangeKeyboardControlAux::new().auto_repeat_mode(AutoRepeatMode::OFF);
        connection
            .change_keyboard_control(&once)
            .map_err(|error| error.to_string())?
            .check()
            .map_err(|error| error.to_string())?;
        Ok(Bare {
            session,
            _server: server,
            connection,
            root,
        })
    }

    /// Prepares `program` as a client of this server.
    pub(crate) fn client(&self, program: &Command) -> Command {
        let client = self.session.x11_client(program);
        let mut command = client.expect("the compositor has an X server");
        command.env("DISPLAY", DISPLAY);
        command
    }

    /// Does what a mouse or a keyboard does.
    pub(crate) fn fake(&self, kind: u8, detail: u8, (x, y): (i16, i16)) {
        let fake = self
            .connection
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0);
        fake.expect("the server listens")
            .check()
            .expect("the server has XTEST");
    }

    pub(crate) fn point(&self, x: i16, y: i16) {
        self.fake(MOTION_NOTIFY_EVENT, 0, (x, y));
    }

    pub(crate) fn click(&self, button: u8) {
        self.fake(BUTTON_PRESS_EVENT, button, (0, 0));
        self.fake(BUTTON_RELEASE_EVENT, button, (0, 0));
    }

    /// Presses and releases the key that Linux numbers `code`.
    pub(crate) fn key(&self, code: u32) {
        let code = code as u8 + 8;
        self.fake(KEY_PRESS_EVENT, code, (0, 0));
        self.fake(KEY_RELEASE_EVENT, code, (0, 0));
    }

    /// Returns the windows of apps, the lowest one first.
    pub(crate) fn windows(&self) -> Vec<Window> {
        let tree = self.connection.query_tree(self.root);
        let tree = tree.expect("the server listens").reply();
        let children = tree.expect("the root window is there").children;
        let named = |window: &Window| {
            let kind = AtomEnum::STRING;
            let class = AtomEnum::WM_CLASS;
            let class = self
                .connection
                .get_property(false, *window, class, kind, 0, 1);
            let attributes = self.connection.get_window_attributes(*window);
            let shows = attributes.ok().and_then(|sent| sent.reply().ok());
            let shows = shows.is_some_and(|own| u8::from(own.map_state) == 2);
            shows && class.ok().is_some_and(|sent| sent.reply().is_ok())
        };
        children.into_iter().filter(named).collect()
    }

    /// Returns what the server shows of `window`, which has this `size`, or none
    /// while it shows no such part.
    pub(crate) fn picture(&self, window: Window, size: (u16, u16)) -> Option<Picture> {
        let kind = ImageFormat::Z_PIXMAP;
        let image = self
            .connection
            .get_image(kind, window, 0, 0, size.0, size.1, !0);
        let image = image.ok()?.reply().ok()?;
        let pixels = image.data.as_chunks::<4>().0.iter();
        Some(Picture {
            size: (size.0.into(), size.1.into()),
            pixels: pixels
                .map(|[blue, green, red, _]| [*blue, *green, *red])
                .collect(),
        })
    }

    /// Gives the keyboard to `window`, as a window manager does.
    pub(crate) fn focus(&self, window: Window) {
        let focus =
            self.connection
                .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME);
        let focus = focus.expect("the server listens").check();
        focus.expect("the window shows");
    }
}
