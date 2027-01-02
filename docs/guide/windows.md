# Windows

<p class="lead">An app opens its first window with <code>run</code> and more of them from code. Each one can be moved, hidden, sized and framed. <a href="/reference/limits#what-works-where">What works where</a> lists what each system can do.</p>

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

## The settings of a window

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
| `clear_color` | The color behind everything. It defaults to `ColorToken::WINDOW`, which follows the root's `--window` property. An ordinary window with a translucent literal does not open, so use `transparent` there. The [surfaces of a desktop shell](/guide/shells#where-a-surface-sits) and popups take one and show what is behind them. If a token resolves to a translucent color, the app draws it opaque and reports a diagnostic once per distinct value. |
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
| `renderer` | Which renderer draws. See [Renderers](./rendering#choosing-one). |
| `stats` | A `PresentStatsHandle` to read what the latest present did. |
| `on_frame` | A hook called after every presented frame with its statistics. |
| `on_event` | A hook that can inject input before every frame but the first. |
| `frame_limit` | Ends the run after the first window presented this many frames. |
| `run_until` | When closing a window ends the run. See [below](#when-the-run-ends). |
| `web_canvas` | The id of the `<canvas>` to draw into on the web. See [the web guide](/guide/web). |
| `client_frame` | The frame for windows that the window system leaves without one. It is a [`window_frame`](./styling#window-frames) unless you set another. Only some compositors on Wayland leave the frame to the app. See [below](#a-frame-that-the-app-draws). |

`on_frame`, `on_event` and `frame_limit` exist for measurement and automated runs. An application leaves them at `None`. `stats` and `on_frame` cover the windows opened later too, `on_event` and `frame_limit` only the first one. To save and restore geometry, see [Remembering state between runs](#remembering-state-between-runs).

The functions that open a window take either type, so a run that changes no other setting passes the attributes alone. A run that does sets both:

```rust
let options = WindowOptions {
    window: WindowAttributes::new().title("Notes"),
    frame_limit: Some(60),
    ..WindowOptions::default()
};
```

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

- **`commands::supports(Capability::Transparency)` tells whether it works.** It does on Wayland, on X11 while a program there mixes the windows, as most desktops have one, and on Windows and macOS. On those two such a window takes the CPU renderer, also with `RendererChoice::Auto`, and with `RendererChoice::Gpu` the answer is no. Elsewhere the window opens with its `clear_color`, so choose one that suits the content. Here the corners are square then.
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
| `focus()` | Asks the window system to bring the window to the front. It can decline, so call it in the handler of the click or the key that asks for the window. On Wayland only ordinary windows can ask, and the compositor needs `xdg_activation_v1`. |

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

The other windows of the app keep their input. Screen readers hear the window as a dialog. Windows, Wayland and the window managers of X11 keep a dialog above the window that opened it, and `supports(Capability::DialogParent)` is true there. macOS does not hear whose dialog it is, so the dialog can end up below.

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

`commands::quit()` ends the run with any of them. What the first build closure created lives until the run ends, also after its window closed. Its timers, effects and channels go on without a window, so with `RunUntil::Quit` an app can stay in the background and open a window when it has something to show. The example `windows` opens a tool window and a modal dialog:

```sh
cargo run -p smudge --example windows
```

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

On macOS nobody has tried this yet, and on Windows only the hand-over between the processes is tested. The processes meet in `$XDG_RUNTIME_DIR` on Linux, which has to belong to the person alone, in the temporary directory of the person on macOS and in the local application data on Windows. The web, Android and iOS have no such function, because the system runs an app once by itself.

## Window commands and cursors

A window without decorations needs a way to be moved, resized and closed. [`window_frame`](./styling#window-frames) is a ready frame for it, and this section is for a header of your own. The functions in `smudge::commands` queue one command, which the window system applies against the press that is being handled. The module is the core's `window` module, also reachable as `smudge::core::window`, under a name that does not clash with `smudge::window`, the windowing layer:

| Function | Effect |
|---|---|
| `start_move()` | Start an interactive move, as if the user grabbed the title bar. |
| `start_resize(edge)` | Start an interactive resize from an edge or corner. |
| `toggle_maximize()` | Maximize the window, or restore it. |
| `minimize()` | Minimize the window. |
| `set_visible(visible)` | Take the window off the screen, or [show it again](#hiding-a-window). |
| `set_input_region(parts)` | Take clicks only in parts of the window and [let the others through](/guide/shells#letting-clicks-through), on Wayland and X11. |
| `set_background_blur(region)` | [Blur what is behind](/guide/shells#blurring-what-is-behind) the window or parts of it, on a Wayland compositor that offers it. |
| `set_size(size)` | Ask for another size of the content, in logical pixels. |
| `set_min_size(size)`, `set_max_size(size)` | Change how far the user can resize the window, or lift the limit with `None`. |
| `set_fullscreen(fullscreen)` | Let the window cover its screen, or give it back its place. |
| `set_position(point)` | Move the window to a place on the desktop, on X11, Windows and macOS. |
| `set_level(level)` | Keep the window above or below the others with `WindowLevel::AlwaysOnTop` or `WindowLevel::AlwaysOnBottom`, on X11, Windows and macOS. |
| `set_taskbar(listed)` | Leave the window out of the taskbar and the pager, or list it again, on X11 and Windows. |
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

`maximized()` reads whether the window is maximized, and a binding that reads it reruns when that changes, so a header can swap its maximize icon or hide its resize handles. On macOS it can stay `false` for [a window with a maximum size](/reference/limits#platforms). `fullscreen()`, `resizable()`, `title()` and `tiled()` work the same way. `tiled()` names the edges that touch another window or the edge of the screen. Only Wayland tells them, so it stays empty elsewhere. On the web every command does nothing and `maximized()` stays `false`, as [the web guide](/guide/web) explains.

Most desktops maximize and minimize windows, although a tiling compositor may not. The window menu exists on Wayland, on Windows and with some window managers on X11. `commands::supports` tells with `Capability::Maximize`, `Capability::Minimize`, `Capability::Fullscreen` and `Capability::WindowMenu`. Where one is missing, `minimize`, `set_fullscreen` and `show_menu` do nothing, and a warning says so once. The same holds for `set_position`, `set_level` and `set_taskbar` with `Capability::Position`, `Capability::Level` and `Capability::TaskbarExclusion`, which Wayland never has.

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

On Linux and the BSDs, [`FileDialog`](/guide/drag-and-drop#opening-a-file-picker) opens a file picker over the window by itself. To open the dialog of another library over the window, `smudge::window::handle::with_window_handles(|handles| ...)` lends the window's native handles to a closure, where a dialog library takes them as the dialog's parent. They implement the `raw-window-handle` traits in the version `smudge::window::handle::raw_window_handle` re-exports, so match the dialog library to it. Borrow them in the configure step of `run_with` or `run_view_with`, in an event handler or in a timer, all of which run on the window's thread once the window is open. The handles are lent, never kept, so they cannot hold the window open past the run. A dialog that took them may live only as long as the closure, so wait for its answer there and return the answer, as in [Opening a file picker on Windows and macOS](/guide/drag-and-drop#on-windows-and-macos). With no window open, while the window hides on Wayland, and on the web, `with_window_handles` returns an error. A Wayland window has handles only in a build with the feature `gpu`, and `portal_parent` names the window for the desktop portal of Linux in every build. A synchronous dialog opened this way pauses the app's windows until it closes. [Limits](/reference/limits) states the cost and the trade of a dialog on a thread of its own.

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

Smudge checks this for every change on Linux, Windows and macOS. On Windows and macOS the check hides an ordinary window and shows it again, and nobody has tried a maximized window, one over the whole screen or one that starts hidden there.

### A frame that the app draws

Some compositors on Wayland draw no frames, or leave the frame of a window to the app. There, an ordinary window gets a [`window_frame`](./styling#window-frames) without code of your own. `WindowOptions::client_frame` puts another one in its place, such as one with a title bar without buttons:

```rust
use std::rc::Rc;

use smudge::commands;
use smudge::widgets::{title_area, window_frame};

let options = WindowOptions {
    window: WindowAttributes::new().title("Notes"),
    client_frame: Some(Rc::new(|content| {
        let bar = title_area().child(label(commands::title));
        window_frame(content).title_bar(bar).floating().into_any()
    })),
    ..WindowOptions::default()
};
```

- **`floating()` gives the window round corners and a shadow,** which [Round corners and the shadow](./styling#round-corners-and-the-shadow) describes. Without it the window is square.
- **The frame takes its room from the `size`,** also when it comes later. A window of 800 by 600 stays that large, and its content gets what the frame leaves.
- **The content looks as it does without a frame.** It fills what the frame leaves, over the `clear_color` of the window or, in a [transparent window](#transparent-windows), over what is behind it.
- **The window is measured with its frame.** `commands::size` counts the frame in, and the parts for [clicks](/guide/shells#letting-clicks-through) and [blur](/guide/shells#blurring-what-is-behind) start at its corner.
- **The compositor can change its mind** while the window is open. The frame comes or goes then, and the content keeps its state, its focus and what is pressed in it.
- **Windows with `decorations(false)`, layer surfaces and popups have none.** For an app whose windows never have one, return the content as it is, with `Rc::new(|content| content)`.
- **A dialog with `modal: true` also blocks the frame of its parent,** so nobody moves or closes the parent meanwhile.
- **An app that runs through `smudge-platform` alone** gets no frame unless it sets one, because that crate has no widgets.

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

On Wayland an ordinary window can choose its monitor only when it covers the screen, and `commands::supports(Capability::OutputPlacement)` is `false` in an app that starts with an ordinary one. A [layer surface](/guide/shells#where-a-surface-sits) chooses its monitor in any case. Some desktops take the wish only when the window opens. The web and Android list no monitors. [Known limits](/reference/limits) has what the window system does not tell.

## Notifications

`smudge::notify` posts a notification through the notification server of a Linux or BSD desktop. This app tells of a new message, and opens it when the person clicks:

```rust
use smudge::commands::current_handle;
use smudge::notify::{self, Notification, NotifyError};
use smudge::prelude::*;

fn inbox(open: WriteSignal<bool>) -> impl IntoElement {
    let own = current_handle();
    notify::on_click(move |click| {
        notify::cancel(&click.notification);
        if click.action.as_deref() == Some("later") {
            return;
        }
        open.set(true);
        if let Some(own) = &own {
            own.focus();
        }
    });
    let problem = RwSignal::new(String::new());
    let told = problem.clone();
    column()
        .child(button("Check for mail").on_press(move || tell(told.clone())))
        .child(label(move || problem.get()))
}

fn tell(problem: RwSignal<String>) {
    let note = Notification::new("mail", "New message", "Ada wrote to you.")
        .action("read", "Read")
        .action("later", "Later");
    notify::send(note, move |answer| {
        let text = answer.err().as_ref().map(NotifyError::to_string);
        problem.set(text.unwrap_or_default());
    });
}
```

- **The id tells notifications apart.** `send` with an id that shows takes its place, and `cancel` takes it away. An app that posts often with one id leaves one notification and not a pile.
- **A click** comes with the id of the notification and the one of the button, which is missing for a click on the notification itself. Clicks wait until the app calls `on_click`, up to 64. `on_tap` is the short form for an app without buttons.
- **Coming to the front is up to the system.** On Wayland, give `click.token` to [`wayland::focus_with`](/guide/shells#ordinary-windows) in place of `focus`. Not every server hands a token over.
- **What the server can do** differs. `notify::capabilities` tells whether it shows buttons and the text below the title, and whether it keeps a notification that nobody saw. Without buttons there are no clicks either.
- **An error** is `NotifyError::Unavailable` on a desktop without a server, or with one that does not answer within 25 seconds. Say it in the window then.
- **The app has to run** to hear a click. A notification stays when the app ends, and its buttons do nothing any more.
- **Nothing private.** Other people can read the screen. The text is shown as it is, also where the server knows markup.

Windows, macOS and the web answer `NotifyError::Unsupported`, and `notify::supported()` is false there. [Android](/guide/android#notifications) has schedules and channels besides, which the desktop does without, and shows no buttons.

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
