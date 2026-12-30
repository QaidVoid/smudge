# Windows and renderers

<p class="lead">`run` opens a window, builds the interface once, and draws frames only when something changed. Two renderers draw the same display list: a CPU renderer that repaints only the damage, which is the default, and a GPU renderer for real graphics adapters that an app asks for.</p>

## Opening a window

```rust
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Notes")
            .size(Size::new(640.0, 480.0))
            .clear_color(Color::rgb(16, 17, 21)),
        || label("Hello"),
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}
```

`run` takes over the calling thread until the run ends, which it does when the window closes, so call it from `main`. The build closure runs once, when the window first appears.

A frame runs after a signal write, a resize, a scale change or input that changed something. When nothing changes, the window sleeps until the next event or timer.

`run_with` does the same and takes a third closure that receives the `App` once before the first frame. Use it to set a color scheme override, install a per-frame tick for animation, or set the clipboard:

```rust
run_with(options, build, |app| {
    app.set_color_scheme(Some(ColorScheme::Dark));
})?;
```

## Opening a window

`WindowAttributes` describe a window. Each setting has a method of its name, and the ones you leave out keep their default. They live in `smudge::core::window` and in the prelude.

| Attribute | Meaning |
|---|---|
| `title` | The title bar text. |
| `size` | The initial unmaximized content size in logical pixels. |
| `position` | The initial top-left corner in logical desktop pixels. Defaults to `None`. Ignored on Wayland and the web, and when the saved point is off-screen or ambiguous on the current monitor layout. |
| `maximized` | Requests a maximized window at startup. Defaults to `false`. The window system can decline, and the web ignores it. |
| `fullscreen` | Requests a window that covers its screen at startup. Defaults to `false`. The web ignores it. |
| `decorations` | Whether the window system draws the title bar and borders. A window that draws its own header turns this off and starts a move itself. |
| `resizable` | Whether the user can resize the window. Defaults to `true`. |
| `min_size` | The smallest content area the user can resize the window to, in logical pixels. |
| `max_size` | The largest content area the user can resize the window to, in logical pixels. |
| `fit_content` | Makes the window [as large as its content](#a-window-as-large-as-its-content), at the start or always. Defaults to `None`. The web and Android ignore it. |
| `app_id` | The identifier desktop environments use to group and pin the window. It applies on Linux and the BSDs, as the Wayland app id and the X11 class, and has no effect elsewhere. |
| `icon` | The icon the window opens with, an `Image`. See [below](#window-commands-and-cursors) for where it shows. |
| `clear_color` | The color behind everything. It defaults to `ColorToken::WINDOW`, which follows the root's `--window` property. A translucent literal fails before an ordinary window opens, so use `transparent` there. The [surfaces of a desktop shell](/guide/shells#where-a-surface-sits) and popups take one and show what is behind them. If a token resolves to a translucent color, the app draws it opaque and reports a diagnostic once per distinct value. |
| `transparent` | Whether what is behind an ordinary window shows where its content leaves room or is translucent. Defaults to `false`. See [below](#transparent-windows). |
| `output` | The monitor the window opens on, an `OutputId` from `commands::outputs()`. |
| `visible` | Whether the window shows from the start. Defaults to `true`. A window that starts [hidden](#hiding-a-window) needs `Capability::Hide`. |
| `role` | What the window is for, an ordinary window by default. |

`WindowOptions` hold the settings of the run, with the attributes of its first window in the field `window`:

| Field | Meaning |
|---|---|
| `window` | The `WindowAttributes` of the first window. |
| `repaint` | `RepaintMode::Damage`, the default, repaints only what changed. `RepaintMode::Full` repaints the whole surface every frame, for comparison. |
| `show_damage` | Tints the pixels each frame repainted. A debugging aid on the CPU renderer. |
| `renderer` | Which renderer draws. See below. |
| `stats` | A `PresentStatsHandle` to read what the latest present did. |
| `on_frame` | A hook called after every presented frame with its statistics. |
| `on_event` | A hook that can inject input before every frame but the first. |
| `frame_limit` | Ends the run after the first window presented this many frames. |
| `run_until` | When closing a window ends the run. See [below](#when-the-run-ends). |
| `web_canvas` | The id of the `<canvas>` to draw into on the web. See [the web guide](/guide/web). |
| `client_frame` | The frame for windows that the window system leaves without one. It is a [`window_frame`](./styling#window-frames) unless you set another. Only the [ordinary windows of a desktop shell](./shells#a-frame-that-the-app-draws) use it. |

`on_frame`, `on_event` and `frame_limit` exist for measurement and automated runs. An application leaves them at `None`. `stats` and `on_frame` cover the windows opened later too, `on_event` and `frame_limit` only the first one. To save and restore geometry, see [Remembering state between runs](#remembering-state-between-runs).

The functions that open a window take either type, so a run that changes no other setting passes the attributes alone. A run that does sets both:

```rust
let options = WindowOptions {
    window: WindowAttributes::new().title("Notes"),
    frame_limit: Some(60),
    ..WindowOptions::default()
};
```

In Smudge 0.6 every setting was a field of `WindowOptions`. To move to 0.7, put `title`, `size`, `min_size`, `position`, `maximized`, `decorations`, `app_id`, `icon` and `clear_color` into the attributes. `WindowOptions::new(title, size)` still sets the two. A literal that names every field of the options also needs `run_until`, whose default is `RunUntil::FirstWindowCloses`. An app that matches on `PlatformError` handles `Backend` where it handled `EventLoop`, `Window` and `Surface`, and `Disconnected` when the connection to the window system breaks. It also needs a wildcard arm.

### A window as large as its content

A dialog does not know how large its text is in the language and the font of the user. With `fit_content` it does not have to:

```rust
use smudge::commands::FitContent;

let question = WindowAttributes::new()
    .title("Delete the backups?")
    .size(Size::new(480.0, 600.0))
    .min_size(Size::new(240.0, 100.0))
    .resizable(false)
    .fit_content(FitContent::AtStart);
```

`size` is then the most that the content gets. A line that is longer wraps, and what is still too high needs a `scroll`. `min_size` is the least, and the window is never larger than its monitor. The first frame has the right size already, on every desktop and at every scale. With `FitContent::Always` the window takes a new size each time that its content wants another one, for a dialog that shows more details on a press. `commands::set_size` ends it. A frame that the app draws itself counts as content.

### Transparent windows

With `transparent(true)` what is behind an ordinary window shows where its content leaves room or is translucent. This one has round corners:

```rust
use smudge::commands::{self, WindowHandle};

fn open_player() -> WindowHandle {
    let dark = Color::rgb(24, 26, 32);
    let attributes = WindowAttributes::new()
        .title("Player")
        .size(Size::new(320.0, 96.0))
        .decorations(false)
        .transparent(true)
        .clear_color(dark);
    commands::open(attributes, move || {
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .corner_radius(16.0)
            .background(dark)
            .child(label("Nothing plays"))
    })
}
```

- **`commands::supports(Capability::Transparency)` tells whether it works.** Today it does on Wayland, and on X11 while a program there mixes the windows, as most desktops have one. Elsewhere the window opens with its `clear_color`, so choose one that suits the content. Here the corners are square then.
- **The `clear_color` stays opaque.** It is only for where nothing shows through.
- **Layer surfaces and popups ignore `transparent`.** They show what is behind them with a translucent literal as their `clear_color`, such as `Color::TRANSPARENT`.

## Opening more windows

`commands::open` opens another window from a handler, an effect or a timer. It takes the window's attributes and a build closure, as `run` does:

```rust
use smudge::commands;

let note = RwSignal::new("Buy milk".to_owned());
let shown = note.clone();

let tools = button("Tools").on_press(move || {
    let note = note.clone();
    let attributes = WindowAttributes::new()
        .title("Tools")
        .size(Size::new(240.0, 120.0));
    commands::open(attributes, move || {
        button("Clear the note").on_press(move || note.set(String::new()))
    });
});
let page = column().child(label(move || shown.get())).child(tools);
```

Every window belongs to the same app, on the same thread. Signals, timers, stylesheets, fonts and the clipboard are shared, so a write in one window draws every window that shows the signal, and no window that does not. Each window has a widget tree, a focus, a size and a scale of its own. The functions of `smudge::commands` act on the window whose code calls them, and so does `with_window_handles`.

`open` returns at once. The build closure runs after the handler has returned, and the window appears when the window system has made it. The `WindowHandle` that `open` returns tells how that went:

| Method | Effect |
|---|---|
| `id()` | The `SurfaceId` that names the window. |
| `state()` | `Opening`, `Open`, `Closed`, or `Failed` with the reason. A binding or an effect that reads it reruns when it changes. |
| `close()` | Closes the window. |
| `set_visible(visible)` | Takes the window off the screen, or [shows it again](#hiding-a-window). |
| `focus()` | Asks the window system to bring the window to the front. It can decline, so call it in the handler of the click or the key that asks for the window. On Wayland, only ordinary windows can ask, and the compositor needs `xdg_activation_v1`. |

A window belongs to the code that opened it. It closes when the owner of that code is cleaned up, for example because the widget whose handler opened it went away, and a window that itself opened others closes them with it. Dropping the handle closes nothing.

A window system with one window fails the request, with `SurfaceError::Unsupported`, and the build closure never runs. The web and [Android](/guide/android) are two such systems. `commands::supports(Capability::SeveralWindows)` tells beforehand, so an app can show the same content in a [`modal`](/guide/widgets) there.

A window can also fail with `SurfaceError::Refused`, when the window system does not give it or its `clear_color` is a translucent literal, and with `SurfaceError::Lost`, when an open window can no longer be drawn to. Stderr says why, and the rest of the app goes on. Only an error of the first window ends the run. When the run ends, every handle reads `Closed`, or `Failed` with `SurfaceError::Disconnected` when the window system went away.

A handler may open a window and close another one, or the same one, in any order. A splash screen can open the main window and close itself. A window closed by the handler that opened it is never built.

### Dialogs

The role `Dialog` marks a window as one that belongs to the window that opened it. A modal dialog also keeps pointer, keyboard, file and screen reader input from that window until it closes:

```rust
use smudge::commands;
use smudge::core::window::{SurfaceRole, ToplevelKind};

let sure = RwSignal::new(false);
let ask = button("Delete").on_press(move || {
    let sure = sure.clone();
    let attributes = WindowAttributes::new()
        .title("Delete the note?")
        .size(Size::new(280.0, 120.0))
        .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }));
    commands::open(attributes, move || {
        row()
            .child(button("Delete").on_press(move || {
                sure.set(true);
                commands::close();
            }))
            .child(button("Keep it").on_press(commands::close))
    });
});
```

The other windows of the app keep their input. Screen readers hear the window as a dialog. Windows keeps a dialog above the window that opened it, and so does Wayland in an app that starts with a [layer surface](/guide/shells#ordinary-windows). `supports(Capability::DialogParent)` is true for both. X11 is told that the window is a dialog. macOS is told nothing, and neither is Wayland in an app that starts with an ordinary window. See [Limits](/reference/limits).

### When the run ends

`WindowOptions::run_until` says when closing a window ends the run:

| Value | The run ends |
|---|---|
| `RunUntil::FirstWindowCloses` | With the window it started with, and every other window closes with it. The default. |
| `RunUntil::LastWindowCloses` | When no window that has shown is left, but not before one has shown. One that the app hid again still counts. |
| `RunUntil::Quit` | Only when the app calls `commands::quit()`. |

```rust
let options = WindowOptions {
    window: WindowAttributes::new().title("Notes"),
    run_until: RunUntil::LastWindowCloses,
    ..WindowOptions::default()
};
```

`commands::quit()` ends the run with any of them. What the first build closure created lives until the run ends, also after its window closed. Its timers, effects and channels go on without a window, so with `RunUntil::Quit` an app can stay in the background and open a window when it has something to show. The example `windows` opens a tool window and a modal dialog.

### One instance per app

A person who opens a second file with an editor mostly wants a tab in the window that is there, and the key for a launcher should close the launcher that is open. `single_instance` makes the first process of an app the only one. Each later one hands its arguments over and ends. This launcher stays in the background, and each start of the program opens or closes its window:

```rust
use smudge::commands::{self, LayerAttributes, WindowHandle};
use smudge::core::app::on_activate;
use smudge::prelude::*;
use smudge::window::{Instance, RunUntil, WindowOptions, run_with, single_instance};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os().skip(1);
    let Instance::Primary(_guard) = single_instance("org.example.Launcher", args)? else {
        return Ok(());
    };
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
    run_with(options, launcher, |_| {})?;
    Ok(())
}

fn launcher() -> Element<Panel> {
    let last = RwSignal::new(None::<WindowHandle>);
    on_activate(move |start| {
        if start.args.iter().any(|arg| arg == "--background") {
            return;
        }
        match last.get().filter(|window| !window.state().is_over()) {
            Some(window) => window.close(),
            None => last.set(Some(commands::open(search_attributes(), search))),
        }
    });
    panel()
}
```

`search_attributes` and `search` stand for the window of the launcher, such as [this one](/guide/shells#taking-the-keyboard). Start the program with `--background` at the login, and bind a key to the program without it.

`on_activate` runs its handler for every start, and also for the one of the process itself, so opening a file needs only one path in the code. A start brings the arguments, the directory it was made in and the token of whoever made it. An app with a window brings that window to the front:

```rust
fn notes() -> impl IntoElement {
    let own = commands::current_handle();
    on_activate(move |start| {
        for file in &start.args {
            open_file(start.cwd.as_deref(), file);
        }
        if let Some(own) = &own {
            own.focus();
        }
    });
    label("Notes")
}
```

- **Call `single_instance` first in `main`,** on the thread that runs the app, and keep the guard until the run ends. Without a call of it an app has no lock, no socket and no thread for this.
- **The app id is a name like `org.example.Notes`,** with letters, digits, `-` and `_` between the dots. On Linux and macOS the path of a socket has to hold it, so keep it below 60 characters.
- **Later starts wait** until there is a handler, and arrive in their order, each of them once. When 64 wait, the next one gets an error.
- **A later process waits four seconds at the most.** `InstanceError::NoPrimary` says that another process has the lock but does not listen. `InstanceError::Unacknowledged` says that the app did not answer within a second, for example because it is busy. It may still take the arguments later, so do not send them again.
- **The arguments come from another process** of the same person. Check them as you check those of `main`. All of them together have room for one mebibyte.
- **Relative paths belong to `start.cwd`,** not to the directory of the app that runs.
- **Coming to the front is up to the system.** On Wayland an app has [`wayland::focus_with`](/guide/shells#ordinary-windows) for the token of the start.

This is tested on Linux. The processes meet in `$XDG_RUNTIME_DIR` there, which has to belong to the person alone, in the temporary directory of the person on macOS and in the local application data on Windows. The web, Android and iOS have no such function, because the system runs an app once by itself.

## Window commands and cursors

A window without decorations needs a way to be moved, resized and closed. [`window_frame`](./styling#window-frames) is a ready frame for it, and this section is for a header of your own. The functions in `smudge::commands` queue one command, which the window system applies against the press that is being handled. The module is the core's `window` module, also reachable as `smudge::core::window`, under a name that does not clash with `smudge::window`, the windowing layer:

| Function | Effect |
|---|---|
| `start_move()` | Start an interactive move, as if the user grabbed the title bar. |
| `start_resize(edge)` | Start an interactive resize from an edge or corner. |
| `toggle_maximize()` | Maximize the window, or restore it. |
| `minimize()` | Minimize the window. |
| `set_visible(visible)` | Take the window off the screen, or [show it again](#hiding-a-window). |
| `set_input_region(parts)` | Take clicks only in parts of the window and let the others through. Only an app of [layer surfaces](/guide/shells#letting-clicks-through) can do so. |
| `set_background_blur(region)` | Blur what is behind the window or behind parts of it. Only an app of [layer surfaces](/guide/shells#blurring-what-is-behind) can do so, on a compositor that blurs. |
| `set_size(size)` | Ask for another size of the content, in logical pixels. |
| `set_min_size(size)`, `set_max_size(size)` | Change how far the user can resize the window, or lift the limit with `None`. |
| `set_fullscreen(fullscreen)` | Let the window cover its screen, or give it back its place. |
| `set_position(point)` | Move the window to a place on the desktop, on X11, Windows and macOS. |
| `set_level(level)` | Keep the window above or below the others with `WindowLevel::AlwaysOnTop` or `WindowLevel::AlwaysOnBottom`, on X11, Windows and macOS. |
| `set_taskbar(listed)` | Leave the window out of the taskbar and the pager, or list it again. Only Windows does so far. |
| `set_resizable(resizable)` | Let the user resize the window, or not. |
| `request_attention()` | Point the user to the window while they use another one. The desktop chooses how. |
| `show_menu()` | Show the window menu of the desktop at the pointer. |
| `close()` | Close the window. Closing the first window ends the run, unless `run_until` says otherwise. |
| `quit()` | Close every window and end the run. |
| `set_title(text)` | Show `text` in the title bar, as an editor names the open file. |
| `set_icon(image)` | Show an icon, an `Image`, or none with `None`. |
| `open_url(url, done)` | Open an `https`, `http` or `mailto` link in another app. Every system refuses all other schemes, and links with white space or control characters. Only [Android](/guide/android#platform-services) opens links so far. |
| `inhibit_idle()` | Keep the screen on while the returned value lives and the window shows. Only [Android](/guide/android#platform-services) does so far. |
| `haptic(effect)` | Let the finger feel that something happened, with an effect of the system. Only [Android](/guide/android#platform-services) has effects so far. |
| `limit_frame_rate(rate)` | Draw at most `rate` frames a second for animations while the returned value lives. |

`limit_frame_rate` is for a page with one long animation that looks as good with fewer frames than the display can show. The animation keeps its speed, because it follows the time and not the frames, and a frame after input comes as soon as before. Everything else that moves on that page is limited as well, also a list that rolls on after the finger has left it. A display shows only whole refreshes, so a limit of 60 gives 60 frames on a display with 120 refreshes a second, and 45 on one with 90. The rate is what the page draws at most, and its frames come evenly, so a limit of 55 gives 30 frames on a display with 60. A limit within one percent of the display's rate or above it changes nothing. Where that rate is not known, as on the web, the frames can come unevenly. The lowest live limit counts, and a rate that is not a number, infinite, zero or negative limits nothing. On Android the window also stops asking for the fastest mode of the display.

`maximized()` reads whether the window is maximized, and a binding that reads it reruns when that changes, so a header can swap its maximize icon or hide its resize handles. `fullscreen()`, `resizable()`, `title()` and `tiled()` work the same way. `tiled()` names the edges that touch another window or the edge of the screen. It stays empty except in the [windows of a desktop shell](./shells#ordinary-windows), because Smudge does not hear of that elsewhere. On the web every command does nothing and `maximized()` stays `false`, as [the web guide](/guide/web) explains.

Every desktop maximizes and minimizes windows, and the menu exists on Wayland, on Windows and with some window managers on X11. `commands::supports` tells with `Capability::Maximize`, `Capability::Minimize`, `Capability::Fullscreen` and `Capability::WindowMenu`. Where one is missing, `minimize`, `set_fullscreen` and `show_menu` do nothing, and a warning says so once. The same holds for `set_position`, `set_level` and `set_taskbar` with `Capability::Position`, `Capability::Level` and `Capability::TaskbarExclusion`, which an ordinary Wayland window never has.

A command asks, and the window system decides. Read the answer with `size()`, `fullscreen()` or `maximized()`, and do not keep a state of your own beside it:

```rust
use smudge::commands;

let full = button("Full screen").on_press(|| commands::set_fullscreen(!commands::fullscreen()));
```

Call `start_resize` and `show_menu` from the handler of the press, and `start_move` there or once the pointer moved, because the window system honors them only while the press that started it is being handled:

```rust
use smudge::commands::start_move;

let header = panel()
    .height(px(40.0))
    .on_pointer_down(|_| start_move());
```

`set_title` and `set_icon` take effect from any handler, effect or timer, and the latest one wins. `WindowAttributes::icon` sets the icon the window opens with. On Wayland the desktop takes the icon from the desktop file that `WindowAttributes::app_id` names. An icon of its own shows there only where the compositor takes one. On macOS and the web a window has no icon of its own, so the icon changes nothing there.

`focused()` reads whether the window holds the input focus, and a binding or an effect that reads it reruns when the window comes to the front or goes to the background. The keyboard focus inside the window stays where it is either way. An app with no window to report it, such as a headless test, counts as focused.

`active()` reads whether the window looks like the one that a person uses. That is so while it holds the input focus, and also where the system takes the focus away for a moment, as some do while a person moves the window or has one of its menus open. A frame that your app draws fades by it, so that it does not flicker then.

To open a native dialog, such as a file picker, over the window, `smudge::window::handle::with_window_handles(|handles| ...)` lends the window's native handles to a closure, where a dialog library takes them as the dialog's parent. They implement the `raw-window-handle` traits in the version `smudge::window::handle::raw_window_handle` re-exports, so match the dialog library to it. Borrow them in the configure step of `run_with` or `run_view_with`, in an event handler or in a timer, all of which run on the window's thread once the window is open. The handles are lent, never kept, so they cannot hold the window open past the run. A dialog that took them may live only as long as the closure, so wait for its answer there and return the answer, as [Opening a file picker](/guide/drag-and-drop#opening-a-file-picker) shows. With no window open, while the window hides on Wayland, and on the web, `with_window_handles` returns an error. A Wayland window has handles only in a build with the feature `gpu`, and `portal_parent` names the window for the desktop portal of Linux in every build. A synchronous dialog opened this way pauses the app's windows until it closes. [Limits](/reference/limits) states the cost and the trade of a dialog on a thread of its own.

Any element can set the pointer cursor over itself with `cursor`. `Cursor` is in the prelude:

```rust
let link = label("Open the docs")
    .cursor(Cursor::Pointer)
    .on_press(open_docs);
```

The cursor of the deepest enabled node under the pointer that sets one wins, and the platform default applies when none does. Setting a cursor does not change where a press lands: a press on a node that only sets a cursor reaches the nearest ancestor with a handler. `Cursor::Resize(edge)` names the direction a handle would resize in, with an edge from `smudge::commands::ResizeEdge`, so an edge handle shows the same look the window system uses for that edge. `Cursor::Hidden` shows no cursor over the node.

### Hiding a window

`set_visible(false)` takes the window off the screen and out of the list of windows, and `set_visible(true)` brings it back. This reminder goes away for ten minutes:

```rust
use std::time::Duration;

use smudge::commands;
use smudge::core::timer;
use smudge::core::window::Capability;

fn remind_later() {
    if !commands::supports(Capability::Hide) {
        return commands::minimize();
    }
    commands::set_visible(false);
    timer::after(Duration::from_secs(600), || commands::set_visible(true));
}
```

- **`commands::supports(Capability::Hide)` tells whether a window can hide.** It can on Wayland, X11, Windows and macOS. The web and Android have no other place for the window. There the command does nothing, and a warning says so once.
- **A hidden window goes on.** It keeps its content, and its effects and timers run, but it draws nothing and hears of no input.
- **It comes back with what the app changed in the meantime,** with its size and its title, and maximized or over the whole screen where it was. It lets go of the keys and the buttons that were down.
- **The window system places it.** Windows and macOS keep the place. On Wayland and X11 that is up to the compositor or the window manager, which can put the window somewhere else.
- **Its dialogs stay.** Hide them too where they make no sense alone.
- **It counts as open.** With `RunUntil::LastWindowCloses` an app whose windows are all hidden runs on, with nothing on the screen to click. Let a timer, another window or a message from outside show it again, or close it in place of hiding it.
- **A window can start hidden,** with `WindowAttributes::visible(false)`, also the first one. Without the capability a first window ends the run with `PlatformError::Unsupported`, and a later one fails with `SurfaceError::Unsupported`.

This is tested on Linux. On Windows and macOS nobody has tried it yet.

### An icon from SVG

An SVG embedded with `include_bytes!` sets the window's icon once it has rendered. Call this from the build closure, where an owner keeps the effect:

```rust
use smudge::commands::set_icon;
use smudge::core::reactive::RenderEffect;
use smudge::image::load_svg_bytes;

fn icon_from_svg(bytes: &'static [u8]) {
    let source = load_svg_bytes(bytes, 64.0);
    RenderEffect::new(move || {
        if let Some(image) = source.image() {
            set_icon(Some(image));
        }
    });
}
```

The icon arrives a frame or more after the window opens, because the SVG renders on a worker. To have it at the first frame, decode the pixels ahead of time and give them to `WindowAttributes::icon`.

## Monitors

`commands::outputs()` lists the monitors, each an `Output` with its `name`, its `position` and `size` in logical pixels, its `scale` and its `refresh_rate`. A binding that reads it reruns when a monitor comes, goes or changes. `commands::output()` is the monitor the window is on. A binding that reads it reruns when the window moves to another one or when that one changes, and not for the others.

An `OutputId` names a monitor. `WindowAttributes::output` opens a window on it, and `commands::set_output` moves a window there. Both put the window in the middle, and one that covers its screen covers that monitor instead. A `position` given with a monitor counts if it is on that monitor:

```rust
use smudge::commands;

fn present() {
    let here = commands::output().map(|output| output.id);
    let other = commands::outputs()
        .into_iter()
        .find(|output| Some(output.id) != here);
    if let Some(other) = other {
        let attributes = WindowAttributes::new()
            .title("Slides")
            .output(other.id)
            .fullscreen(true);
        commands::open(attributes, || label("The first slide"));
    }
}
```

To show a window on every monitor, also on one that is plugged in later, keep the windows in a map. The effect reruns with each change, opens what is missing and closes the window of a monitor that is gone:

```rust
use std::collections::HashMap;

use smudge::commands;
use smudge::core::reactive::RenderEffect;

fn a_window_on_each_monitor() {
    let mut windows = HashMap::new();
    RenderEffect::new(move || {
        let mut before = std::mem::take(&mut windows);
        for output in commands::outputs() {
            let window = before.remove(&output.id).unwrap_or_else(|| {
                let attributes = WindowAttributes::new().output(output.id);
                commands::open(attributes, || label("Hello"))
            });
            windows.insert(output.id, window);
        }
        for (_, gone) in before {
            gone.close();
        }
    });
}
```

An id is good as long as the monitor is connected. To find the monitor again in the next run, save its `name`. On macOS the name is a model number, which two monitors of one kind share.

On Wayland an ordinary window can choose its monitor only when it covers the screen, and `commands::supports(Capability::OutputPlacement)` is `false` in an app that starts with one. A [layer surface](/guide/shells#where-a-surface-sits) chooses its monitor in any case. Some desktops take the wish only when the window opens. The web and Android list no monitors. [Known limits](/reference/limits) has what the window system does not tell.

## The two renderers

| | CPU renderer | GPU renderer |
|---|---|---|
| Available | Always, on the desktop and the web | With the `gpu` feature, on the desktop |
| Draws | Only the damaged rectangles, onto the previous frame | The whole frame, every frame |
| Strong at | Small updates: typing, hovering, a ticking counter, scrolling | Frames where most of the window changes, large windows at high scale factors |
| Presents | Only the damaged region, when the platform supports it | The whole surface |

Both draw the same display list, and a parity test compares their pixels on the shapes, borders and text the library uses, at scale 1 and 2, so they stay visually the same.

On native targets, the CPU renderer can divide a repaint of at least 500,000 damaged physical pixels among up to four threads, including the calling thread. Smaller repaints and all web repaints stay on one thread. App-drawn views stay on the calling thread. When another operation draws over a view within the damaged area, or the view is inside an opacity group, the CPU renderer keeps the frame on one thread to preserve its drawing order.

The CPU renderer rasterizes a path into a buffer as large as the part of the path's bounds on the surface, and each thread that draws the path has its own. A buffer is kept for the next path, so a chart that redraws every frame reuses it. Every 32 paints it shrinks to the largest path drawn since the last time, so an app that stops drawing large paths gets their memory back within 64 paints. A window that paints nothing keeps what it holds until it paints again.

A path is always rasterized as a whole, however small the part of it that a frame repaints. So when a small part of a large path is drawn a second time, as under a crosshair that moves over the line of a chart, the renderer keeps the pixels of the path, and the frames after that take them from there. It keeps up to eight paths while they stay the same and at the same place, and all of them take no more memory than the window's own pixels. A path that 64 paints did not draw is gone. On the web the renderer keeps none, and rasterizes the path each time.

The mask of a blurred stroke is an image of its own. Masks that no longer show are kept until all of them take more than 8 MiB.

A rectangle with a zero, negative or NaN width or height is empty. Fills and inward borders paint nothing when their outer rectangle is empty, including when its corners are rounded. On a rectangle with positive dimensions, a border thick enough to leave no inner area fills the entire outer shape. An empty rectangular or rounded clip hides all drawing until its matching pop restores the enclosing clip. A rectangle with positive dimensions can cover part of a pixel even when it is less than one physical pixel wide or tall. In the CPU renderer, a straight edge that falls inside a pixel covers it by the area it reaches, and a square corner covers its pixel by the product of its two edges, so an opaque corner that reaches an eighth of a pixel each way has an alpha of 4 out of 255. This holds for fills and clips, and for a square corner beside rounded ones.

An opacity group draws its contents together, then applies opacity to the result. Overlapping opaque fills in a half-opacity group therefore have the same alpha in the overlap as in the rest of the group. Each enclosing clip contributes its own edge coverage in physical pixels after scaling and translation. For an opaque fill over a transparent backdrop, a half-covered pixel in a half-opacity group has an alpha of one quarter. Nesting a second clip with the same half-covered edge halves that alpha again. The clip and opacity scopes end at their respective pops.

Both renderers try a color glyph's COLRv1 paint, COLRv0 layers, then color and monochrome bitmap strikes before using its outline. They choose strikes at the physical text size and try the next strike when a decode fails. Both reuse cached results: the CPU blits a rasterized glyph from its mask cache, while the GPU replays a cached vector scene or image at the glyph's position. These caches have bounded generations, so unused glyphs and decoded strikes age out. The CPU caps both the glyph pixel bytes and the number of entries in each generation, including spaces. A single larger image may use a generation without other pixel data. A glyph in the older generation is reused in place if it cannot fit into the current one. Text opacity is applied when the whole glyph is drawn, so animating it reuses the cached picture. The GPU renderer also shares each font file it draws from, and lets go of a file once 64 frames in a row drew no text in it. The memory is freed when your app and the text system no longer hold the file either.

On Android neither of them draws to the screen. Smudge hands each frame to the system's own canvas, whose render thread draws it on the phone's GPU. Glyphs and shadows still come from the CPU renderer's code, so text has the same pixels there. The other shapes match the CPU renderer up to small differences at their edges, which [Known limits](/reference/limits#drawing) lists. The fields `renderer` and `show_damage` have no effect there.

### Choosing one

`RendererChoice` picks the renderer:

- `RendererChoice::Cpu` always uses the CPU renderer. It is the default, with or without the `gpu` feature.
- `RendererChoice::Auto` uses the GPU renderer when the window's adapter is a real GPU. It stays on the CPU renderer when the only adapter is a software rasterizer, when there is no Vulkan, Metal or DX12 adapter, when the window cannot present GPU frames, while `show_damage` is on, or in a build without the `gpu` feature.
- `RendererChoice::Gpu` always uses the GPU renderer, and fails the run instead of falling back. The one exception is a window that shows what is behind it, on the Wayland backend that [desktop shells](/guide/shells) use. It draws on the CPU where the adapter cannot blend it.

The GPU renderer ignores the damage of a frame. It hands the whole display list to the GPU, copies the finished picture to the window and presents all of it, because the graphics interface it uses has no way to present a part. A trial that drew only the damaged tiles and copied them into the last picture was not worth its cost. Against a full redraw, in headless runs at 1280 by 800 on a GTX 1060 and on the integrated GPU of a Ryzen 7 7700, with the copy to the window's texture included:

| What changes | Time of a frame |
|---|---|
| A caret that blinks | 19 to 29 percent less |
| A letter in a text area of ten lines | 10 to 18 percent less |
| A spinner beside 600 boxes | 58 to 68 percent less |

A caret and a letter are the usual small changes, and most of their frame is work that does not shrink with the area: the fixed passes on the GPU and the copy. The processor even worked longer on them. [Performance](/internals/performance#where-a-gpu-frame-spends-its-time) lists where the time goes.

Ask for the GPU when most of a large window changes every frame with many shapes, such as an animated chart or canvas. There the CPU renderer's frame grows with the pixels: 600 changing boxes took 3.8 ms at 1280 by 800 and 13.4 ms at 2560 by 1600, against 1.5 and 2.4 ms on the GPU. Most interfaces change a small part of the window per frame, and the CPU renderer draws those faster: a scroll at 2560 by 1600 took 0.5 ms on the CPU renderer and 3.1 ms on the GPU.

```rust
let options = WindowOptions {
    renderer: RendererChoice::Auto,
    ..WindowOptions::default()
};
```

A GPU surface can run out of textures for a moment, for example while the compositor holds them or right after a resize. The window then keeps the frame it owes and tries again on its own, first after a sixtieth of a second and then less often, up to about once a second, so a still window needs no input to show its latest content. While the window is covered or has no pixels, your app keeps running, but the window stops trying. It shows the latest content in full once it is visible again, gains the focus or is resized. A frame counts toward `frame_limit` and reaches `on_frame` only once it is presented. A lost surface or device ends the run with an error when it is that of the first window, and closes any other window as failed.

The GPU costs startup time and memory. On a desktop with a GTX 1060, a log viewer reached its first frame after 10 to 20 ms of CPU and peaked at 28 MB on the CPU renderer. On the GPU renderer it took 720 to 1,010 ms and 192 to 195 MB. Most of that memory is the graphics driver, which loads as soon as a device exists. The device takes about 200 MiB more, which the memory of the process does not count. The 165 MiB of work buffers of vello, whose size does not depend on the window, are most of it, and all windows of an app share them. An app whose windows are all hidden gives them back.

The `SMUDGE_RENDERER` environment variable, set to `cpu`, `gpu` or `auto`, overrides the choice when the window opens, so a user can switch renderer without a rebuild:

```sh
SMUDGE_RENDERER=auto ./my-app
```

### Backends

The GPU renderer is built with the Vulkan, Metal and DX12 backends only. It needs compute shaders, which OpenGL serves poorly, and leaving OpenGL out saves 670 KB of a stripped binary. On a machine whose only GPU driver is OpenGL, `Auto` uses the CPU renderer and `Gpu` fails the run.

### Drawing into your own device

The window creates its GPU device itself. A program that renders through `smudge::gpu` on a device of its own, with `GpuRenderer::new` or `GpuSurface::new`, should create it the same way:

- `smudge::gpu::instance()` returns the wgpu instance to request the adapter from. It enables the primary backends only (Vulkan, Metal and DX12), and the `WGPU_BACKEND` environment variable still picks the backends when it is set.
- `smudge::gpu::device_limits(&adapter)` returns the limits to request the device with. They raise the storage binding and buffer size limits to what the adapter offers. A device created with the default limits fails validation on a large scene, which wgpu reports as a panic.
- `smudge::gpu::device_features(&adapter)` returns the features to request the device with. On a Vulkan adapter they enable the application pipeline cache, and the renderer then loads vello's compiled pipelines from one file per adapter in your cache directory instead of compiling them on every start. An adapter without cache support gets no features, and the renderer compiles its pipelines as before.
- `memory_hints: wgpu::MemoryHints::MemoryUsage` in the `DeviceDescriptor` lets wgpu reserve little more memory than it uses. With the default it reserves blocks of 64 to 256 MiB.

`GpuRenderer::new` and `GpuSurface::new` return `GpuError::ZeroExtent` if either target dimension is zero, or `GpuError::SurfaceTooLarge` if a dimension exceeds the device limit. `GpuRenderer::read_pixels` also returns a `GpuError` if the readback fails.

`GpuRenderer::headless` sets up the device and creates an offscreen renderer. It returns `None` if it cannot set up the device or create the renderer for the requested size. On Windows the pipeline cache uses `%LOCALAPPDATA%` and ignores `XDG_CACHE_HOME`.

### Presenting through your own buffers

An app that takes the frames of an `App` itself and draws them into buffers of its own often wants to draw only what changed. That is right only for a buffer that holds the frame before. `FrameOutput::key` returns a `FrameKey` for that, which names the frame among all that the process draws:

```rust
use smudge::core::app::{App, AppConfig, FrameOutput, RepaintMode};

fn keys_follow_each_other() {
    let width = RwSignal::new(10.0);
    let grown = width.clone();
    let config = AppConfig {
        viewport: Size::new(200.0, 100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || {
        let bar = panel().background(Color::BLACK).height(px(10.0));
        panel().child(bar.width(move || px(grown.get())))
    });

    let first = app.frame().key().expect("the app made this frame");
    width.set(20.0);
    let frame = app.frame();
    let second = frame.key().expect("the app made this frame");
    assert!(second.follows(first));

    let recolored = FrameOutput {
        clear_color: Color::BLACK,
        ..frame
    };
    assert_eq!(recolored.key(), None);
}
```

Keep the key of the frame that each buffer holds, next to the damage of the last few frames. When the keys of the frames since then follow each other without a gap, up to the new one, their damage together is all that the buffer misses. Otherwise draw the whole frame. A key counts only once the frame is on the screen, so leave out a frame that you did not draw or whose present failed. A new size or scale starts another epoch, and no key follows one of an earlier epoch.

An output loses its key when you change one of its fields, such as the clear color, because it no longer draws the frame of the app. Only the damage may cover more than that of the frame. A frame that changed no pixel has no key and needs no drawing.

### Scrolling by moving pixels

When a view scrolls, most of its pixels are already on the screen, a little higher or lower. The CPU renderer then copies them to their new place and draws only the strip that came into view, and what the copy got wrong, such as a header or a scroll bar that stays where it is. The picture is the same as that of a full repaint. Windows do this on their own.

A view moves this way when its content shifts by whole physical pixels and nothing around it changes the pixels of the view as a whole. A view in a container with `opacity` below 1, or in one that clips it to rounded corners, draws all of its damage instead, because a copy of a blended pixel is not the pixel that belongs there. Translucent content over the view does not stop the move, but the area under it is drawn again unless one even color covers the whole view. When more than half of the view would have to be drawn anyway, all of its damage is drawn. Frames on the web never move pixels, and neither does the GPU renderer.

The copy also needs a buffer whose frame is known. Where a window has two buffers that take turns, the next one holds the frame before the last. It then makes the copies of both frames in turn, and draws what either of them drew. With more buffers than that, or when the system does not tell what a buffer holds, the window draws the damage of all the frames that the buffer missed.

If you draw frames yourself, `CpuRenderer::render_moved` does the same for the surface that it keeps. It checks the key of each frame, and draws everything when it missed one, while `CpuRenderer::render` draws only the damage it is given and trusts you to pass every frame. For buffers of your own, pass the key of the frame that the buffer holds to `XrgbRenderer::render_into_moved`, or `None` when you are not certain. A renderer of your own reads the copies, and what to draw after them, from `DisplayList::moves`.

### Drawing with wgpu inside the interface

A 3D view, or anything else an app renders with wgpu itself, goes in a `smudge::gpu::gpu_view`. Its closure draws with the GPU renderer's own device and queue into a texture as large as the view in physical pixels, and the renderer then composites that texture where the view is, under its clips, opacity and rounded corners, between the widgets around it:

```rust
use smudge::gpu::{GpuViewExt, gpu_view};

let camera = RwSignal::new(0.0_f32);
let shown = camera.clone();
let view = gpu_view(move |frame| {
    let mut encoder = frame.device.create_command_encoder(&Default::default());
    // Record the scene's passes into `frame.target` here.
    frame.queue.submit([encoder.finish()]);
})
.redraw_when(move || shown.get())
.width(px(640.0))
.height(px(480.0));
```

The closure runs when the view first shows, when its size changes, and when the value `redraw_when` reads changes, so the app draws at the rate it chooses, from a timer or an animation tick, and the texture keeps the last drawing in between. The texture is `smudge::gpu::VIEW_FORMAT`, eight-bit RGBA with straight alpha. The CPU renderer has no GPU, so there the view shows the image `fallback` gives, which the app draws on the CPU, or nothing without one. That path is slow, and Smudge makes no GPU device of its own for it.

::: tip Why software GPUs are avoided
A software rasterizer pretending to be a GPU redraws the whole window on the CPU every frame. On a virtual machine without GPU passthrough, the GPU renderer on such an adapter was between 2.5 and over 200 times slower than the CPU renderer on every measured scene. `Auto` therefore never picks one.
:::

## Seeing the damage

`show_damage: true` blends a translucent red over the pixels each frame repainted. The overlay lives only in the window's buffer, never in the renderer's pixels, so the next frame starts clean. Turn it on when a change repaints more than you expected.

With the `devtools` feature, the devtools panel has a run-time form of the same tint: its **Damage tint** switch draws the same red over the pixels the last frame repainted, matching `show_damage` pixel for pixel on the CPU renderer, and it works on the GPU renderer too, because the devtools draw it over the frame. Its **Paint flashing** switch flashes green over what each frame repainted and fades each flash out over half a second, so a burst of changes stays visible after it ends. Its **Layout bounds** switch outlines the rectangle of every node, in a color that follows how deep the node sits in the tree, and the outlines follow the nodes as layout and scrolling move them. A node that a scroll view or a clip hides is outlined too, where layout put it, so outlines past the edge of a scroll view are its hidden rows rather than a layout bug. Its **Full repaint** switch makes the application repaint the whole window on every frame, as `RepaintMode::Full` does, so you can compare the two while the application runs.

## Reading present statistics

```rust
let stats = PresentStatsHandle::new();
let reader = stats.clone();
// Pass `stats: Some(stats)` in WindowOptions, then from anywhere on the main thread:
let latest = reader.get();
println!("copied {} bytes, damage only: {}", latest.bytes_copied, latest.with_damage);
```

`PresentStats` reports the buffer age, whether the present carried only the damage, how many bytes it copied, the surface size, and how long the raster and the buffer wait took.

## Remembering state between runs

Keep settings and layout in values the app owns. Save logical sizes, not the display's scale factor. `commands::size()` keeps the unmaximized content size even while the window is maximized. `commands::position()` reports the top-left corner when the window system exposes it. Wayland does not report or restore a position, and a tiling compositor can override the saved size. On the web, the window is a canvas. The web version below saves settings and layout without saving desktop geometry.

Add `serde` with the `derive` feature and `serde_json` to your app. You do not need Smudge's `serde` feature for this recipe because the saved struct holds only plain values. Start `main.rs` with this shared code, then append one of the two `main` functions below:

```rust
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use smudge::commands;
use smudge::prelude::*;

const STATE_VERSION: u32 = 1;
const MIN_WIDTHS: [f32; 2] = [80.0, 60.0];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AppState {
    version: u32,
    window: Option<WindowGeometry>,
    workspace_name: String,
    split_ratio: f32,
    column_widths: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct WindowGeometry {
    size: [f32; 2],
    position: Option<[f32; 2]>,
    maximized: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            window: None,
            workspace_name: "My workspace".into(),
            split_ratio: 0.3,
            column_widths: [220.0, 90.0],
        }
    }
}

fn load_state(saved: Option<&[u8]>) -> AppState {
    saved
        .and_then(|bytes| serde_json::from_slice::<AppState>(bytes).ok())
        .filter(|state| state.version == STATE_VERSION)
        .filter(|state| (0.0..=1.0).contains(&state.split_ratio))
        .filter(|state| state.column_widths.into_iter().zip(MIN_WIDTHS)
            .all(|(width, min)| width.is_finite() && width >= min))
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
fn window_attributes(state: &AppState) -> WindowAttributes {
    let mut options = WindowAttributes::new().title("Workspace");
    if let Some(window) = &state.window {
        let [width, height] = window.size;
        if window.size.iter().all(|&side| side.is_finite() && side > 0.0) {
            options.size = Size::new(width, height);
        }
        options.position = window.position.map(|[x, y]| Point { x, y });
        options.maximized = window.maximized;
    }
    options
}

fn workspace(state: AppState, mut remember: impl FnMut(AppState) + 'static) -> impl IntoElement {
    let name = RwSignal::new(state.workspace_name);
    let ratio = RwSignal::new(state.split_ratio);
    let rows: Rc<[&str]> = Rc::from(["notes.txt", "todo.txt"]);
    let view = table(
        [
            Column::new("Name", state.column_widths[0], MIN_WIDTHS[0], Align::Start, false),
            Column::new("Status", state.column_widths[1], MIN_WIDTHS[1], Align::Start, false),
        ],
        move || Rc::clone(&rows),
        |name| *name,
        |name, index| label(if index == 0 { *name } else { "Ready" }),
    );

    let field = text_input(name.clone()).accessible_label("Workspace name");
    let widths = view.widths();
    let split_ratio = ratio.clone();
    RenderEffect::new(move || {
        let window = if cfg!(target_arch = "wasm32") {
            None
        } else {
            let Size { width, height } = commands::size();
            (width > 0.0 && height > 0.0).then(|| WindowGeometry {
                size: [width, height],
                position: commands::position().map(|Point { x, y }| [x, y]),
                maximized: commands::maximized(),
            })
        };
        if let [first, second] = widths.get().as_slice() {
            remember(AppState {
                version: STATE_VERSION,
                window,
                workspace_name: name.get(),
                split_ratio: split_ratio.get(),
                column_widths: [*first, *second],
            });
        }
    });

    split(Direction::Row, column().child(label("Workspace name")).child(field), view)
        .ratio(ratio)
        .min_first(120.0)
        .min_second(160.0)
}
```

The split writes to the ratio signal as the divider moves. The table starts with the saved widths, and `view.widths()` tracks changes made by dragging the column edges. The effect belongs to the view's owner and reads those signals without writing to them. It passes plain values out so the desktop app can still use them after the view is gone. The schema uses a fixed pair of column widths. If you change the columns or the shape of the file, migrate older versions or bump `STATE_VERSION` to use defaults for them.

### Desktop: save on close

Use an app-specific configuration directory, such as `$XDG_CONFIG_HOME/my-workspace` (or `$HOME/.config/my-workspace` when that variable is unset) on Linux, `$HOME/Library/Application Support/My Workspace` on macOS, or `%APPDATA%\My Workspace` on Windows. This example takes that directory as its first argument. A packaged app can resolve it itself and pass the path to the same code.

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::cell::RefCell;
    use std::fs;
    use std::io::{Error, ErrorKind};
    use std::path::PathBuf;

    let config_dir = std::env::args_os().nth(1).map(PathBuf::from)
        .ok_or_else(|| Error::other("pass the app's configuration directory"))?;
    let path = config_dir.join("workspace.json");
    let saved = match fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let state = load_state(saved.as_deref());
    let window = window_attributes(&state);

    let latest = Rc::new(RefCell::new(None));
    let observed = Rc::clone(&latest);
    run_with(window, move || workspace(state, move |snapshot| {
        *observed.borrow_mut() = Some(snapshot);
    }), |_| {})?;

    if let Some(state) = latest.take() {
        fs::create_dir_all(config_dir)?;
        fs::write(path, serde_json::to_vec_pretty(&state)?)?;
    }
    Ok(())
}
```

For example, on Linux run `cargo run -- "${XDG_CONFIG_HOME:-$HOME/.config}/my-workspace"`. Edit the workspace name or drag a divider, close normally, then run the same command again. The file is written only after the desktop loop returns, not if the app is killed. Missing, malformed or incompatible saves start from defaults. Other file read errors are reported rather than risking an overwrite. If losing the last good save on an interrupted write matters, write a temporary file in the same directory and use your platform's file replacement operation.

### Web: save as settings change

Add `web-sys` with the `Window` and `Storage` features to the app's wasm dependencies. `run_with` returns when the browser loop starts, not when the user closes the tab, so write snapshots from the same effect instead of waiting for a close. Skip the initial snapshot if the settings did not change, so just opening the page does not overwrite a save the app could not read. This example treats browser storage as optional. A blocked store or a quota error does not stop the app. Use an app-specific key because storage is shared by pages on the same origin, and do not put secrets in this file or browser storage.

```rust
fn main() -> Result<(), PlatformError> {
    const KEY: &str = "my-workspace.state";
    let storage = web_sys::window().and_then(|window| window.local_storage().ok().flatten());
    let saved = storage.as_ref().and_then(|store| store.get_item(KEY).ok().flatten());
    let mut state = load_state(saved.as_deref().map(str::as_bytes));
    state.window = None;
    let mut previous = state.clone();

    run_with(WindowOptions::default(), move || workspace(state, move |snapshot| {
        if snapshot == previous {
            return;
        }
        previous = snapshot;
        if let Some(store) = &storage
            && let Ok(json) = serde_json::to_string(&previous)
        {
            let _ = store.set_item(KEY, &json);
        }
    }), |_| {})
}
```

These values are small. For larger settings or repeated writes during a drag, delay saves until changes settle so synchronous storage calls do not compete with frames. Follow the [web build instructions](/guide/web#build) to run the browser version.

## Saving a dock layout

The app owns its layout and chooses where and when to save it. Enable the `serde` feature on `smudge` (or on `smudge-widgets` if you use it directly). Add `serde` with `derive` and `serde_json` to your app's dependencies for this JSON recipe.

Save a copy of the layout signal's value while the view is still mounted. On desktop, for example, write the returned JSON to a file in the app's configuration directory. Before opening the next window, read the file and pass its contents to `restore_layout`. Then use the returned value to initialize your `RwSignal<DockLayout>` in the view.

The app's version number lets it reject an incompatible save or migrate it before restoring. A missing or unreadable save falls back to the app's default. Pass the panel keys you want open now: reconciliation removes obsolete keys and appends any missing keys to the fallback group. Omit keys you want to leave closed. The fallback path addresses the loaded tree before reconciliation. An empty path selects the root if it is a group. Otherwise missing tabs go into the first surviving group, or form a new root group if none survives. The dock adjusts where floating panels draw to keep their grips reachable in the actual window.

```rust
use serde::{Deserialize, Serialize};
use smudge::widgets::dock::{Branch, DockLayout};

const STATE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct AppState {
    version: u32,
    dock: DockLayout,
}

fn save_layout(dock: DockLayout) -> serde_json::Result<String> {
    serde_json::to_string(&AppState { version: STATE_VERSION, dock })
}

fn restore_layout(
    saved: Option<&str>,
    default: DockLayout,
    open_keys: &[&str],
    fallback: &[Branch],
) -> DockLayout {
    let mut dock = saved
        .and_then(|text| serde_json::from_str::<AppState>(text).ok())
        .filter(|state| state.version == STATE_VERSION)
        .map_or(default, |state| state.dock);
    dock.reconcile(open_keys, fallback);
    dock
}
```
