//! Tokens with which a program that the app starts, or a window of the app itself,
//! comes to the front.

use std::fmt;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::window::{SurfaceId, WindowHandle};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use web_time::Instant;

use super::pointer::Press;
use super::{Shell, Shown, State, events};
use crate::backend::winit::is_first_start;
use crate::driver::Driver;

/// How long the compositor may take to answer.
const PATIENCE: Duration = Duration::from_secs(1);

/// The variable from which a program takes its token.
const TOKEN: &str = "XDG_ACTIVATION_TOKEN";

/// The variable from which it takes the older form of one.
const STARTUP_ID: &str = "DESKTOP_STARTUP_ID";

/// The longest token that goes to the compositor. The ones that it gives are short, and a
/// request that does not fit the connection would end it.
const MAX_TOKEN: usize = 1024;

/// What the app does once it is known what became of its request.
type Done = Box<dyn FnOnce(Result<String, TokenError>)>;

/// Asks the compositor for a token with which another program may come to the
/// front, and calls `done` once with the answer.
///
/// Compositors keep a program from taking the focus that nobody asked for. The
/// token says that a person did, so call this in the handler of the click, the
/// tap or the key that starts the program. It carries that press and the window
/// it was in.
/// `app_id` names the program to start, if it is known, as its windows do.
///
/// Start the program in `done`, with [`pass_token`], and start it after an error
/// as well. It then opens without the focus on some compositors, which is better
/// than a click without an effect.
///
/// `done` always runs, within about a second:
///
/// - [`TokenError::Unsupported`] and [`TokenError::NoPress`] are known at once,
///   so it runs before this returns.
/// - Otherwise it runs later, in the scope of the app's first window. Unlike the
///   callbacks of other requests, it does so even when the scope that asked is
///   gone, because a launcher closes with the click that starts the program.
/// - When the run ends before the answer, it runs with
///   [`TokenError::Unanswered`]. To quit after the start, quit in `done`.
///
/// [`supports`](smudge_core::window::supports) tells with
/// [`Capability::Activate`](smudge_core::window::Capability::Activate) whether
/// the compositor has tokens. Only an app with a [`connection`](super::connection)
/// gets them.
///
/// ```no_run
/// use std::process::Command;
///
/// use smudge_core::widget::panel;
/// use smudge_platform::wayland;
///
/// let editor = panel().on_press(|| {
///     wayland::request_token(Some("org.example.Editor"), |token| {
///         let mut editor = Command::new("example-editor");
///         wayland::pass_token(&mut editor, token.ok().as_deref());
///         if let Err(error) = editor.spawn() {
///             eprintln!("the editor does not start: {error}");
///         }
///     });
/// });
/// ```
pub fn request_token(
    app_id: Option<&str>,
    done: impl FnOnce(Result<String, TokenError>) + 'static,
) {
    let asked = events::shell()
        .ok_or(TokenError::Unsupported)
        .and_then(|shell| Ok((shell.ask_token(app_id)?, shell)));
    match asked {
        Ok((object, shell)) => shell.wait_for(object, Use::Program(Box::new(done))),
        Err(error) => done(Err(error)),
    }
}

/// Asks for `window` to come to the front with a `token` that another program got and
/// handed over, such as the one of an [`Activation`](smudge_core::app::Activation).
///
/// The compositor decides. The token counts for a window that shows, and for one that
/// the same handler opens or shows again. It does nothing for a window that stays
/// hidden, for a layer surface, which gets the keyboard by its
/// [`KeyboardInteractivity`](smudge_core::window::KeyboardInteractivity), while the
/// session is locked, and where the compositor has no tokens. Without a
/// [`connection`](super::connection) it asks like
/// [`WindowHandle::focus`], without the token.
///
/// ```no_run
/// use smudge_core::app::on_activate;
/// use smudge_core::element::Element;
/// use smudge_core::widget::{Panel, panel};
/// use smudge_core::window;
/// use smudge_platform::wayland;
///
/// fn root() -> Element<Panel> {
///     let own = window::current_handle();
///     on_activate(move |start| {
///         if let (Some(own), Some(token)) = (&own, &start.token) {
///             wayland::focus_with(own, token);
///         }
///     });
///     panel()
/// }
/// ```
pub fn focus_with(window: &WindowHandle, token: &str) {
    match events::shell() {
        Some(shell) => {
            let request = (window.id(), token.replace('\0', ""));
            shell.fronts.borrow_mut().push(request);
        }
        None => window.focus(),
    }
}

/// Lets the program that `command` starts have `token` and no other one.
///
/// A program finds its token in its environment, and so does every program that
/// it starts, which could then take the focus with a token that was not meant for
/// it. An app cannot remove the variable from its own environment while it runs
/// without unsafe code. So call this for every program that the app starts, also
/// with `None`, which removes the token that the app itself was started with.
///
/// ```
/// use std::process::Command;
///
/// use smudge_platform::wayland;
///
/// let mut clock = Command::new("example-clock");
/// wayland::pass_token(&mut clock, None);
/// ```
pub fn pass_token(command: &mut Command, token: Option<&str>) {
    command.env_remove(STARTUP_ID);
    match token {
        Some(token) => command.env(TOKEN, token),
        None => command.env_remove(TOKEN),
    };
}

/// Why [`request_token`] got no token. The program can start without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenError {
    /// No click, no tap and no key was being handled, as in a timer, or its
    /// device is gone.
    NoPress,
    /// The compositor has no tokens, or the app runs on no
    /// [`connection`](super::connection).
    Unsupported,
    /// The compositor did not answer within a second or before the run ended.
    Unanswered,
}

impl fmt::Display for TokenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            TokenError::NoPress => "only a click, a tap or a key gives a token",
            TokenError::Unsupported => "the window system has no tokens",
            TokenError::Unanswered => "the window system did not answer in time",
        })
    }
}

impl std::error::Error for TokenError {}

/// A token that the compositor was asked for.
pub(super) struct Asked {
    object: XdgActivationTokenV1,
    /// Until when to wait, which is known once the request is on its way.
    until: Option<Instant>,
    /// The answer, once it is there.
    token: Option<String>,
    used: Use,
}

/// What a token is for.
enum Use {
    /// A program that the app starts.
    Program(Done),
    /// The window of the app that has this surface. The connection sends no request
    /// that names a surface that is gone, so a closed window asks for nothing.
    Window(WlSurface),
}

impl Asked {
    /// Uses the token, or tells the app that there is none. An answer that is still
    /// to come finds nobody anymore.
    fn finish(self, shell: &Shell, driver: &mut Driver) {
        self.object.destroy();
        match self.used {
            Use::Program(done) => {
                let answer = self.token.ok_or(TokenError::Unanswered);
                driver.app.configure(|_| done(answer));
            }
            Use::Window(surface) => {
                if let (Some(token), Some(activation)) = (self.token, &shell.activation) {
                    activation.activate(token, &surface);
                }
            }
        }
    }
}

impl Shell {
    /// Asks for the window that has `surface` to come to the front, with the press
    /// that the app handles right now. Without one the compositor may refuse.
    /// Returns whether the compositor is asked, which it is not for a window behind
    /// the lock of the session.
    pub(super) fn bring_to_front(&self, surface: WlSurface) -> bool {
        self.activate(surface, self.handled_press())
    }

    /// Points the person to the window that has `surface`. A compositor marks the
    /// window that asks for the front without a press, and leaves it where it is.
    /// Returns whether the compositor can be asked.
    pub(super) fn point_to(&self, surface: WlSurface) -> bool {
        self.activate(surface, None)
    }

    fn activate(&self, surface: WlSurface, press: Option<(u64, Press)>) -> bool {
        let activation = self.activation.as_ref().filter(|_| !self.is_locked());
        let Some(activation) = activation else {
            return false;
        };
        let object = activation.get_activation_token(&self.queue, ());
        if let Some((window, press)) = press {
            self.name_press(&object, window, &press);
        }
        object.commit();
        self.wait_for(object, Use::Window(surface));
        true
    }

    /// Lets the window that has `surface` come to the front with the token that the
    /// app was started with, unless another window had it.
    pub(super) fn use_start_token(&self, surface: &WlSurface) {
        if let Some(activation) = &self.activation
            && let Ok(token) = std::env::var(TOKEN)
            && is_first_start()
        {
            activation.activate(token, surface);
        }
    }

    /// Uses the tokens that the app was handed for its windows, which `find` returns.
    /// The one of a window that is about to show waits for its surface.
    pub(super) fn use_handed_tokens(&self, find: impl Fn(SurfaceId) -> Option<Rc<Shown>>) {
        self.fronts.borrow_mut().retain(|(id, token)| {
            let activation = self.activation.as_ref().filter(|_| !self.is_locked());
            let window = find(*id).filter(|window| window.toplevel.is_some());
            let (Some(activation), Some(window)) = (activation, window) else {
                return false;
            };
            let Some(surface) = window.surface() else {
                return window.is_to_show();
            };
            if (1..=MAX_TOKEN).contains(&token.len()) {
                activation.activate(token.clone(), &surface);
            }
            false
        });
    }

    fn wait_for(&self, object: XdgActivationTokenV1, used: Use) {
        self.tokens.borrow_mut().push(Asked {
            object,
            until: None,
            token: None,
            used,
        });
    }

    /// Returns the press that the app handles right now and the window it was in,
    /// while its seat is there. A finger that rests counts as well.
    fn handled_press(&self) -> Option<(u64, Press)> {
        let press = self.press.borrow().clone();
        press
            .map(|press| (self.pressed.get(), press))
            .or_else(|| self.resting())
            .filter(|(_, press)| self.seats.borrow().has(&press.seat))
    }

    /// Lets `object` name `press` and the `window` that it was in.
    fn name_press(&self, object: &XdgActivationTokenV1, window: u64, press: &Press) {
        object.set_serial(press.serial, &press.seat);
        if let Some(surface) = self.window(window).and_then(|window| window.surface()) {
            object.set_surface(&surface);
        }
    }

    /// Asks for a token for the program `app_id` with the press that the app handles
    /// right now.
    fn ask_token(&self, app_id: Option<&str>) -> Result<XdgActivationTokenV1, TokenError> {
        let activation = self.activation.as_ref().ok_or(TokenError::Unsupported)?;
        let (window, press) = self.handled_press().ok_or(TokenError::NoPress)?;
        let object = activation.get_activation_token(&self.queue, ());
        self.name_press(&object, window, &press);
        if let Some(app_id) = app_id {
            // The protocol ends a text at its first zero byte.
            object.set_app_id(app_id.replace('\0', ""));
        }
        object.commit();
        Ok(object)
    }

    /// Returns when the wait for the first token ends. That of a new request
    /// starts now, because it leaves only when the app sleeps.
    pub(super) fn next_token(&self) -> Option<Instant> {
        let mut tokens = self.tokens.borrow_mut();
        let each = tokens.iter_mut();
        each.map(|asked| *asked.until.get_or_insert_with(|| Instant::now() + PATIENCE))
            .min()
    }

    fn take_token(&self, wanted: impl Fn(&Asked) -> bool) -> Option<Asked> {
        let mut tokens = self.tokens.borrow_mut();
        let at = tokens.iter().position(wanted)?;
        Some(tokens.remove(at))
    }
}

/// Uses the tokens that came, and ends each wait that was over at `heard`,
/// up to when the loop knows what the compositor said.
pub(super) fn tell(shell: &Shell, driver: &mut Driver, heard: Instant) {
    let over =
        |asked: &Asked| asked.token.is_some() || asked.until.is_some_and(|until| until <= heard);
    while !driver.closing()
        && let Some(asked) = shell.take_token(over)
    {
        asked.finish(shell, driver);
    }
}

/// Ends every wait, because the run is over.
pub(super) fn end(shell: &Shell, driver: &mut Driver) {
    while let Some(asked) = shell.take_token(|_| true) {
        asked.finish(shell, driver);
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for State {
    fn event(
        state: &mut Self,
        object: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut tokens = state.0.tokens.borrow_mut();
        if let xdg_activation_token_v1::Event::Done { token } = event
            && let Some(asked) = tokens.iter_mut().find(|asked| asked.object == *object)
        {
            asked.token = Some(token);
        }
    }
}
