# Desktop shells

<p class="lead">A bar, a wallpaper or a notification sits at a fixed place on a monitor instead of in a window that people move. A Smudge app can show such surfaces on a Wayland compositor that offers the layer shell protocol, and on X11.</p>

The protocol is `zwlr_layer_shell_v1` in version 4 or newer. X11 has no such protocol, and the window manager there goes by what a window says of itself, so [a few things differ](#on-x11). The BSDs, macOS, Windows, the web and Android have no such surfaces here. The app needs the feature `window`, `wayland` or `x11` of `smudge`. With [`x11`](/guide/small-binary#x11) alone, the module `smudge::window::wayland` does not exist.

A surface that covers the whole monitor does not lock the session. When the program ends, everything behind it is open again. A lock screen [asks for the lock](#locking-the-session) instead.

## Starting without a window

```rust
let options = WindowOptions {
    window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
    run_until: RunUntil::Quit,
    ..WindowOptions::default()
};
```

The first window of a shell stays hidden, because it lives as long as the app while monitors and the strips on them come and go. A hidden window has no surface, reserves no space and appears in no list of the compositor. Its build closure still runs, and what that creates lives until the run ends.

From there the app opens layer surfaces, [popups](#menus-and-other-popups) and [ordinary windows](#ordinary-windows). An app that starts with an ordinary window opens layer surfaces too.

On a Wayland compositor without the protocol the run ends at once with `PlatformError::Unsupported(Capability::LayerShell)`, also when the first window is hidden. Where `WAYLAND_DISPLAY` names a compositor that cannot be reached and `DISPLAY` names an X server, the app says so on the standard error output and runs [on X11](#on-x11).

## A strip on every monitor

This app keeps one strip along the top edge of each monitor:

```rust
use std::collections::HashMap;
use std::time::Duration;

use smudge::commands::{self, ExclusiveZone, LayerAttributes, OutputId, WindowHandle};
use smudge::core::style::Edges;
use smudge::core::timer;
use smudge::prelude::*;
use smudge::window::{RunUntil, WindowOptions, run_with};

fn main() -> Result<(), PlatformError> {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
    run_with(options, strips, |_| {})
}

fn strips() -> Element<Panel> {
    let mut strips: HashMap<OutputId, WindowHandle> = HashMap::new();
    let (retries, mut tried) = (RwSignal::new(0), 0);
    RenderEffect::new(move || {
        let retry = retries.get() != tried;
        tried = retries.get();
        let outputs: Vec<OutputId> = commands::outputs().iter().map(|one| one.id).collect();
        strips.retain(|output, strip| {
            let stays = outputs.contains(output) && !(retry && strip.state().is_over());
            if !stays {
                strip.close();
            }
            stays
        });
        for output in outputs {
            strips.entry(output).or_insert_with(|| open_strip(output));
        }
        if strips.values().any(|strip| strip.state().is_over()) {
            let retries = retries.clone();
            timer::after(Duration::from_secs(1), move || retries.set(tried + 1));
        }
    });
    panel()
}

fn open_strip(output: OutputId) -> WindowHandle {
    let layer = LayerAttributes::new()
        .anchor(Edges { bottom: false, ..Edges::all(true) })
        .exclusive_zone(ExclusiveZone::Auto)
        .namespace("my-strip");
    let attributes = WindowAttributes::new()
        .size(Size::new(0.0, 40.0))
        .output(output)
        .layer(layer);
    commands::open(attributes, || {
        row()
            .width(pct(100.0))
            .child(label("Hello"))
            .child(spacer())
            .child(button("Quit").on_press(commands::quit))
    })
}
```

The effect reads `commands::outputs()`, so it runs again when a monitor comes or goes. When a monitor disconnects, the compositor closes the surfaces on it and their handles read `Closed`. A monitor that comes back has a new `OutputId`, so it gets a new strip. With no monitor left, the app sleeps until one appears.

A compositor may also close a surface whose monitor stays, for example when its settings change. The app decides whether to open it again. This one does so a second later, because a compositor that closes the strip every time would otherwise keep both of them busy.

The example `strip` adds a panel that a button opens:

```sh
cargo run -p smudge --example strip
```

## Where a surface sits

`LayerAttributes` describe the place, and `WindowAttributes` the size and the monitor.

| Setting | Meaning |
|---|---|
| `layer` | How high the surface sits: `Background`, `Bottom`, `Top`, the default, or `Overlay`. Ordinary windows are between `Bottom` and `Top`. |
| `anchor` | The edges of the monitor that the surface touches. With none, it is in the middle. |
| `exclusive_zone` | The space it keeps free of windows, see below. |
| `margin` | The distance to the edges it touches, in logical pixels, rounded to whole ones. |
| `keyboard` | Whether it wants the keyboard, see [below](#taking-the-keyboard). By default it does not. |
| `namespace` | A name by which a compositor's settings can find the surface. |
| `WindowAttributes::clear_color` | The color behind the widgets. A translucent one shows what is behind the surface, see below. |
| `WindowAttributes::size` | The size in logical pixels. Between two opposite edges that it touches, the compositor stretches the surface and that length has no effect. |
| `WindowAttributes::output` | The monitor. Without one, the compositor chooses. |

| `ExclusiveZone` | Effect |
|---|---|
| `None` | Reserves nothing, and moves out of the way of surfaces that do. The default. |
| `Auto` | Reserves the thickness that the compositor gave the surface, along the one edge it is docked to, and nothing without such an edge. |
| `Pixels(length)` | Reserves this much along that edge. |
| `Ignore` | Reserves nothing and does not move for others, as a wallpaper needs it. |

A bar with round corners over the wallpaper has a transparent `clear_color`, and a root with a background and a radius:

```rust
fn open_round_bar(attributes: WindowAttributes) -> WindowHandle {
    let attributes = attributes.clear_color(Color::TRANSPARENT);
    commands::open(attributes, || {
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(Color::rgba(20, 22, 28, 220))
            .corner_radius(12.0)
            .child(label("Hello"))
    })
}
```

The color has to be a literal, because a translucent color of the theme is drawn opaque. The compositor can also [blur](#blurring-what-is-behind) what shows through. The mouse stays with the surface over its transparent parts too.

`commands::update_layer` changes these settings of the surface whose code calls it, and gets the present ones to start from. This strip slides behind the edge and gives its space back while `hidden` is true:

```rust
fn slides(hidden: RwSignal<bool>) -> Element<Panel> {
    RenderEffect::new(move || {
        let (top, zone) = if hidden.get() {
            (-40.0, ExclusiveZone::None)
        } else {
            (0.0, ExclusiveZone::Auto)
        };
        commands::update_layer(|layer| {
            let margin = Edges { top, ..layer.margin };
            layer.margin(margin).exclusive_zone(zone)
        });
    });
    row().width(pct(100.0)).child(label("Hello"))
}
```

To rearrange a strip from the hidden first window, write a signal that an effect in the strip follows, as `hidden` is here.

A new namespace takes the surface off the screen and opens it again, because the protocol fixes the name while it is open, and so does `commands::set_output` with another monitor. The widgets and their state stay.

### On X11

The same code runs in a session on X11. The app places its surfaces itself there and moves them when a monitor or its scale changes:

- **The window manager keeps the layers in order.** It gets a dock for `Bottom` and `Top` and a desktop for `Background`, and one that knows neither treats them like windows. No window manager handles a surface on the layer `Overlay`.
- **A dock reserves its space with a strut,** which window managers read as `_NET_WM_STRUT_PARTIAL`. X11 counts it from the edge of the whole desktop. At an edge where another monitor lies beyond, such as the top of the lower one of two monitors, the surface shows and reserves nothing. Neither does one on the layer `Overlay`. A line on the standard error output says so once.
- **`ExclusiveZone::None` keeps to the space that the window manager leaves to windows.** Two docks at the same edge do not make room for each other, so give the inner one a margin.
- **`KeyboardInteractivity::Exclusive` takes the keyboard on the layers `Top` and `Overlay`,** so the shortcuts of the window manager wait as well. If another program keeps the keyboard for longer than a second, the surface only gets the focus. On the two lower layers it is like `OnDemand`.
- **The monitor is the one with the pointer** unless `output` names one.
- **A translucent `clear_color` needs a program that mixes the windows,** which `commands::supports(Capability::Transparency)` tells. Without one the surface is opaque, so choose a color that suits that.
- **Settings of a window manager find a surface by its class,** which has the `namespace` as its first part and the `app_id`, or else the `namespace`, as its second.
- Another `layer` opens the surface again, and another `namespace` does not. The widgets and their state stay.

Locking the session, blurring, the tokens for the front and the protocols of your own below are for Wayland alone.

## Taking the keyboard

A launcher is typed into, so it asks for the keyboard. This one is in the middle of the monitor, above every window, and Escape closes it:

```rust
use smudge::commands::{KeyboardInteractivity, ShellLayer};
use smudge::core::input::{Handled, Key};

fn open_launcher() -> WindowHandle {
    let layer = LayerAttributes::new()
        .layer(ShellLayer::Overlay)
        .keyboard(KeyboardInteractivity::Exclusive)
        .namespace("my-launcher");
    let attributes = WindowAttributes::new()
        .size(Size::new(480.0, 56.0))
        .layer(layer);
    commands::open(attributes, || {
        let search = RwSignal::new(String::new());
        panel()
            .width(pct(100.0))
            .on_key(|event| {
                if event.pressed && event.key == Key::Escape {
                    commands::close();
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(text_input(search).autofocus())
    })
}
```

- `KeyboardInteractivity::Exclusive` takes the keyboard from every window as long as the surface shows. Use it for something that closes again soon. With several of them, the highest layer has it, and within one layer the compositor chooses. On the layers `Bottom` and `Background` a compositor may treat such a surface like an ordinary window.
- `KeyboardInteractivity::OnDemand` gets it when the person chooses the surface, for example with a click, and is right for a panel with a search field.
- `commands::focused()` reads whether the surface has the keyboard. The focus inside of it stays where it was while the keyboard is elsewhere.

Keys mean what they mean in an ordinary window: they follow the layout, repeat at the rate of the compositor, and dead keys and the compose key work. The sequences come from the first of these files that is there: the one that the variable `XCOMPOSEFILE` names, `XCompose` in `$XDG_CONFIG_HOME` or else in `~/.config`, `~/.XCompose`, and the one of the person's language in `/usr/share/X11/locale`.

A key that was down before the surface got the keyboard types nothing there, such as one of the shortcut that opened the launcher. Only its release arrives. What is typed while the launcher still opens is not lost, and goes to the field that has the focus in its first frame. That holds for the first 256 presses, repeats and releases, and those after them are dropped until the frame shows.

Input methods compose text in the fields of a surface where the compositor has `text-input-v3`, and `commands::supports(Capability::InputMethod)` says whether it does. The input method gets up to 4,000 bytes around the cursor, except from a [password or another secret](./text-and-input#passwords). When it answers for a text that the app has changed since, what it finished is still written and nothing is deleted, not even the selected text. A widget of your own that takes text needs an [`EditorState`](./text-and-input#your-own-editor) for this.

## Menus and other popups

A menu is larger than the strip it belongs to. `menu`, `dropdown`, `combobox`, `date_field`, `tooltip` and every other [overlay](/guide/widgets#popups-and-overlays) that does not fit show beside the strip by themselves, so a bar needs no code for it:

```rust
use smudge::widgets::{menu, menu_item, submenu};

fn session_menu() -> impl IntoElement {
    menu("Session", || {
        vec![
            menu_item("Lock", || {}),
            submenu("Power", || {
                vec![menu_item("Restart", || {}), menu_item("Shut down", || {})]
            }),
        ]
    })
}
```

They look the same, and they open and close the same way. The rules for a [popup of your own](#popups-of-your-own) hold for them too, but their buttons need no handle, because a second press closes the menu.

### Popups of your own

An app can open such a window itself, for content that is no overlay. The code that runs in the strip opens it with the role `Popup` and names what it hangs off, in the logical pixels of the strip:

```rust
use smudge::core::window::{PopupPlace, SurfaceRole};

fn menu_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    button("Menu").on_press(move || {
        if let Some(menu) = last.get().filter(|menu| !menu.state().is_over()) {
            return menu.close();
        }
        let below = PopupPlace::new(Rect::new(8.0, 0.0, 72.0, 40.0)).grab(true);
        let attributes = WindowAttributes::new().role(SurfaceRole::Popup(below));
        last.set(Some(commands::open(attributes, || {
            column()
                .child(button("Lock").on_press(commands::close))
                .child(button("Quit").on_press(commands::quit))
        })));
    })
}
```

- **It is as large as its content,** and follows it when that changes. On a compositor whose `xdg_wm_base` is older than version 3, it keeps the size that it opened with. The size in `WindowAttributes` has no effect, and neither does `output`.
- **It stays on the monitor.** `PopupSide` and `PopupAlign` choose the side and the edge. Where there is no room, it goes to the other side, then it moves along, and in the end it shrinks.
- **`grab(true)` makes it a menu.** It takes the keyboard, also in a strip that never asks for it, and closes with Escape, with a press outside of it, and when another menu opens. Afterwards the window that had the keyboard before has it again. A press on what it hangs off does not close it, so the button does that itself with the handle that `commands::open` returned.
- **A menu needs a press.** The compositor gives the keyboard only for the press or the key that opens it. Open it in the handler of that event. One that opens later, for example from a timer, shows without the keyboard, and so does a second one on the same press. Smudge says so once in the log for each of them.
- **A menu in a menu** opens in the same way from the code of the first one. Each closes before the one it hangs off. A menu that closes takes every popup along that opened after it, also one that hangs off something else.
- **Without `grab`** it is a tooltip, which takes nothing and stays until the app closes it.
- The handle that `commands::open` returns reads `Closed` after each of these ends. A popup beside a hidden window fails with `SurfaceError::Refused`, and one on a compositor without `xdg-shell` with `SurfaceError::Unsupported(Capability::Popup)`.

## Starting programs

A compositor may keep a new window in the background, so that no program takes the focus while somebody types. A launcher therefore passes a token on, which says that a person started the program. Ask for it in the handler of the click, the tap or the key, and start the program with the answer:

```rust
use std::process::Command;

use smudge::window::wayland;

fn editor_button() -> impl IntoElement {
    button("Editor").on_press(|| {
        wayland::request_token(Some("org.example.Editor"), |token| {
            let mut editor = Command::new("example-editor");
            wayland::pass_token(&mut editor, token.ok().as_deref());
            if let Err(error) = editor.spawn() {
                eprintln!("the editor does not start: {error}");
            }
        });
        commands::close();
    })
}
```

- **The answer comes later,** and always once. It also comes when the launcher closed meanwhile, as here, so do not use a signal of the launcher in it. To quit after the start, call `commands::quit` in the answer and not beside the request.
- **Start the program after an error too,** without a token, as `token.ok()` does here. On some compositors its window then opens behind the others or only asks for attention.

| Error | When | What to do |
|---|---|---|
| `TokenError::NoPress` | Nobody clicked, tapped or typed, as in a timer. | Start the program without a token. |
| `TokenError::Unsupported` | The compositor has no `xdg_activation_v1`, or the app runs on X11. | Start the program without a token. |
| `TokenError::Unanswered` | The compositor did not answer within a second, or the run ended before. | Start the program without a token. |

- **Call `pass_token` for every program that the app starts,** also with `None`. The shell itself may have been started with a token, which stays in its environment, and a program that inherits it could take the focus with it. `pass_token` removes it from the command.
- A program with ordinary windows that is written with Smudge gives the token to its first window by itself.
- `Some("org.example.Editor")` is the app id of the windows that the program opens. Pass `None` where you do not know it.
- `commands::supports(Capability::Activate)` tells whether the compositor has tokens. The code above needs no such check.
- An ordinary window of the shell itself [asks for the front](#ordinary-windows) with its handle.

## Ordinary windows

A shell opens its settings like any other window, with `commands::open` and without the `layer` role. What this section says of Wayland holds for the windows of every app there, and [Windows](./windows) has the rest:

```rust
fn settings_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    button("Settings").on_press(move || {
        if let Some(window) = last.get().filter(|window| !window.state().is_over()) {
            return window.focus();
        }
        let attributes = WindowAttributes::new()
            .title("Settings")
            .app_id("org.example.shell")
            .size(Size::new(640.0, 480.0));
        last.set(Some(commands::open(attributes, || {
            column()
                .child(label("Settings"))
                .child(button("Close").on_press(commands::close))
        })));
    })
}
```

- **It closes with the code that opened it.** A window that a button of a strip opens goes with that strip. Open it from the first window of the app when it has to outlive the strip, and choose `RunUntil::LastWindowCloses` when the app ends with its windows.
- **The compositor chooses the place,** and may choose the size. Without a wish of its own it takes the `size`, `min_size` and `max_size` of the app. `output` counts only for a window that starts with `fullscreen(true)`.
- **A dialog names its parent.** `ToplevelKind::Dialog` stays above the window whose code opened it, and closes with it. One that a layer surface opens stands alone, because a layer surface cannot be the parent of a window.
- **The compositor draws the frame** where it offers `zxdg_decoration_manager_v1`. With `decorations(false)` it draws none. Where the compositor lacks the protocol or leaves the frame to the app, the app [draws the frame](/guide/windows#a-frame-that-the-app-draws).
- **The window commands work as in any window.** `start_move`, `start_resize` and `show_menu` need something that is pressed, so call them in the handler of the press. Without one nothing happens, and a line on the standard error output says so. `commands::supports` tells whether the compositor maximizes, minimizes, lets a window cover the screen and has a menu, which a tiling window manager may not do.
- **`set_size` counts at once** while the window stands on its own. One that is maximized, covers the screen or touches an edge takes the size when it stands on its own again.
- **The compositor decides who has the keyboard after a window closed.** A strip with `KeyboardInteractivity::OnDemand` may get it only with the next click on it.
- **`WindowHandle::focus` asks for the front,** as the button does here for settings that are open behind another window. Call it in the handler of the click or the key. The compositor hears of that press and decides. In a timer or a task there is no press, and many compositors then leave the window where it is. Without `xdg_activation_v1` nothing happens.
- **`request_attention` marks a window** without bringing it to the front, where the compositor has `xdg_activation_v1` and shows such marks.
- **The first ordinary window uses the token that the app was started with,** once.
- **`wayland::focus_with` uses the token of another program.** An app with [one instance](/guide/windows#one-instance-per-app) gets the token of each later start in `Activation::token`, and hands it over together with the window that comes to the front. It counts for a window that shows, and for one that the same handler opens or shows. A layer surface has no use for a token, and gets the keyboard by its `KeyboardInteractivity`.
- **`commands::tiled()` names the edges that touch something,** such as another window or the edge of the screen. A header can leave out its round corners there.
- **A window that nobody sees draws nothing** where the compositor says so, and shows the newest state once it is seen again.
- Without `xdg-shell` in the compositor, the window fails with `SurfaceError::Unsupported(Capability::Toplevel)`.

### Hiding a window

A shell can take its windows and layer surfaces off the screen and show them again, as [any app can](/guide/windows#hiding-a-window). This button shows and hides a window with notes:

```rust
fn notes_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    let shows = RwSignal::new(true);
    button("Notes").on_press(move || {
        if let Some(window) = last.get().filter(|window| !window.state().is_over()) {
            shows.update(|shows| *shows = !*shows);
            return window.set_visible(shows.get());
        }
        shows.set(true);
        let attributes = WindowAttributes::new().title("Notes");
        last.set(Some(commands::open(attributes, || label("Milk, bread"))));
    })
}
```

- **A hidden window goes on.** It keeps its content, and its effects and timers run, but it draws nothing. It has no surface, so it takes no input and appears in no list of the compositor.
- **It comes back as it was,** with its size and its title, and maximized or over the whole screen where it was. What the app changed in the meantime counts. The compositor may put an ordinary window somewhere else, and draws nothing of it before it agreed to a size again.
- **A layer surface without a monitor of its own comes back where the compositor puts it.** That is often the monitor where the person works, which suits a launcher. Name the monitor with `output` for a panel that has to stay where it is.
- **Its popups close, and its dialogs stay.** A popup itself cannot hide, so close it.
- **Show it from another window.** Nobody can press a button in a hidden one. `commands::set_visible` is the same command for the code of the window itself, for example in a timer.
- **It counts as open.** With `RunUntil::LastWindowCloses` an app whose windows are all hidden runs on, with nothing on the screen to click. Close the window in place of hiding it, or end the run with `commands::quit`, unless something else shows it again.
- `commands::supports(Capability::Hide)` tells whether a window can hide. Where it cannot, the command does nothing, and a warning says so once.

### Letting clicks through

A surface can be larger than what it shows, such as a bar with a gap in its middle or notes that lie over the whole screen. `commands::set_input_region` names the parts that take clicks, and everywhere else the pointer, a finger or a pen reaches what is behind. This bar takes clicks at both ends:

```rust
fn bar_with_a_gap() -> impl IntoElement {
    RenderEffect::new(|| {
        let Size { width, height } = commands::size();
        let ends = vec![
            Rect::new(0.0, 0.0, 300.0, height),
            Rect::new(width - 300.0, 0.0, width, height),
        ];
        commands::set_input_region(Some(ends));
    });
    row()
        .width(pct(100.0))
        .child(label("Workspaces").width(px(300.0)))
        .child(panel().grow(1.0))
        .child(label("12:30").width(px(300.0)))
}
```

- The parts are in the logical pixels of the window. They stay until the next call, so follow the size and the content in an effect, as here.
- An empty list lets every click through, and `None` takes clicks in the whole window again.
- What the surface draws stays the same. The shadow of a popup takes no clicks in any case.
- It works for layer surfaces, popups and ordinary windows, on Wayland and on X11. Everywhere else `commands::supports(Capability::InputRegion)` is `false`, and the command does nothing but warn once.

### Blurring what is behind

A translucent surface is hard to read over a busy wallpaper. `commands::set_background_blur` asks the compositor to blur what is behind it. This bar has round corners, and it is more solid where nothing blurs:

```rust
use smudge::commands::{BlurRegion, Capability};
use smudge::core::geometry::Corners;

fn open_blurred_bar(attributes: WindowAttributes) -> WindowHandle {
    let attributes = attributes.clear_color(Color::TRANSPARENT);
    commands::open(attributes, || {
        commands::set_background_blur(Some(BlurRegion::Window(Corners::all(12.0))));
        let background = || {
            let blurs = commands::supports(Capability::BackgroundBlur);
            Color::rgba(20, 22, 28, if blurs { 140 } else { 235 }).into()
        };
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(background)
            .corner_radius(12.0)
            .child(label("Hello"))
    })
}
```

- **Choose the colors with `supports`,** as here. The compositor needs `ext_background_effect_manager_v1`, and it can stop to blur while the app runs, for example to save power. The colors then follow by themselves, and they are right in the first frame.
- **The call needs no such check.** The window keeps the region, and it counts as soon as the compositor blurs.
- **Only what is translucent shows a blur.** An opaque background covers it.
- **`BlurRegion::Window` is the whole surface** at every size, without the shadow of a popup. Give it the `corner_radius` of the background, because the blur would show beyond the round corners otherwise.
- **`BlurRegion::Parts` names single parts** in the logical pixels of the window, each with its corners, for a bar of several islands. Set it again when they move, in an effect as for the [clicks](#letting-clicks-through). `None` ends the blur.
- A region and a color that change in the same event show in the same frame.
- How strong the blur is, the compositor decides.

## Clipboard and dropped files

Copy and paste work in the text fields of a surface without code of your own, and through `smudge::core::clipboard::with` in your handlers.

- **Where the compositor has a data control protocol,** the app reaches the clipboard at any time.
- **Elsewhere the surface needs the keyboard,** because the compositor takes a copy only from the program that has it. A button on a strip that never gets the keyboard cannot copy there, and `try_set` returns `false`.

Files and text drop onto strips, popups and ordinary windows. See [File drops](./drag-and-drop#file-drops) and [Text and links from other programs](./drag-and-drop#text-and-links-from-other-programs).

## Locking the session

On a lock screen nothing but the app shows, and nobody else gets a key, until the app lets somebody in. `smudge::window::wayland::lock` asks the compositor for that through `ext_session_lock_v1`. Smudge shows a surface on every monitor, and the app draws it and decides who comes in:

```rust
use std::io::Write;
use std::process::{Command, Stdio};

use smudge::core::channel::channel;
use smudge::core::input::{Handled, Key};
use smudge::window::wayland::lock::{self, LockError, LockState};

fn lock_session() -> Result<(), LockError> {
    let password = RwSignal::new(String::new());
    let checks = RwSignal::new(false);
    let (typed, checking) = (password.clone(), checks.clone());
    let checked = channel(move |right: bool| {
        typed.set(String::new());
        checking.set(false);
        if right && lock::unlock().is_ok() {
            commands::quit();
        }
    });
    let check = move |password: String| {
        if lock::state() == LockState::Locked && !checks.get() {
            checks.set(true);
            let checked = checked.clone();
            std::thread::spawn(move || checked.send(is_right(&password)));
        }
    };
    lock::lock(move |_monitor| {
        commands::set_title("Lock screen");
        let (entered, check) = (password.clone(), check.clone());
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .child(
                text_input(password.clone())
                    .password(|| true)
                    .accessible_label("Password")
                    .width(px(280.0))
                    .autofocus()
                    .on_key_first(move |event| {
                        if event.pressed && !event.repeat && event.key == Key::Enter {
                            check(entered.get());
                            return Handled::Yes;
                        }
                        Handled::No
                    }),
            )
    })
}

/// Asks a program of the system, which reads the password from its input.
fn is_right(password: &str) -> bool {
    let helper = Command::new("example-password-check").stdin(Stdio::piped()).spawn();
    let Ok(mut helper) = helper else {
        return false;
    };
    let input = helper.stdin.take();
    let sent = input.is_some_and(|mut input| input.write_all(password.as_bytes()).is_ok());
    helper.wait().is_ok_and(|status| status.success()) && sent
}
```

Call `lock_session` in the build closure of a [hidden first window](#starting-without-a-window), and end the app when it returns an error.

- **Ask `lock::state()` before the app takes a password,** as here. The desktop can still show until it is `LockState::Locked`. `lock::unlock` fails before that, and a lock that was asked for cannot be taken back.
- **The app unlocks the session only with `lock::unlock`.** The compositor can also end the lock on its own, and the state is `LockState::Ended` then. `commands::close` and the other window commands do nothing on a surface of the lock. After `commands::quit`, or when the window closes with which the run would end, the app goes on until the lock is over.
- **After a crash the session stays locked,** and nobody can type a password anymore. Make the lock screen a program of its own, and let a service manager start it again when it fails. Most compositors let the new one take the lock over. Try that with yours before you depend on it, and know how to get in from another console.
- **Let the machine sleep only once the state is `LockState::Locked`.** Otherwise the desktop shows for a moment when it wakes up.
- **Check the password in another program,** which gets it through its standard input and never as an argument, because every program can read those. Treat everything but a clear yes as a wrong password. Stop a helper that does not answer after a few seconds, or nobody can try again.
- The closure runs once for each monitor, and again for one that comes later. The surfaces share the signals of the app, so here every monitor shows what somebody types on one.
- A surface of the lock is always opaque, and no popup opens beside it. Show a message or a menu inside of it. No other menu of the app opens until the session is unlocked.
- No input method hears of a password field on the lock, so nobody can compose text in one. Other fields work as in any window.
- **A screen reader reads the lock screen from its first frame,** so somebody who cannot see it can unlock the session. Of a password it only gets how many characters there are. Once the state is `LockState::Locked`, it can read and press nothing in the other windows of the app until the session is unlocked.
- Open menus of the app close with the lock, and a key or a button that was held down does nothing on the other side. The other windows of the app take no dropped files and do not come to the front while the session is locked.

| State | Meaning |
|---|---|
| `LockState::Unlocked` | The app holds no lock. |
| `LockState::Locking` | The compositor has not answered yet. |
| `LockState::Locked` | Only the app shows. |
| `LockState::Unlocking` | The app unlocked the session, and the compositor has not confirmed it. |
| `LockState::Refused` | The app did not get the lock. Most likely another program has it. |
| `LockState::Ended` | The compositor ended the lock on its own. |

`commands::supports(Capability::SessionLock)` tells whether the compositor has the protocol. Without it, `lock::lock` returns `LockError::Unsupported`. Smudge has no lock on other systems. While you work on a lock screen, start it in a nested compositor and not in your own session.

## Choosing the renderer

`WindowOptions::renderer` [picks the renderer](/guide/rendering#choosing-one) for every surface of a shell, as it does for an ordinary window. The CPU renderer is the default and suits a panel, which changes little at a time. Ask for `RendererChoice::Auto` when a surface repaints a whole monitor in every frame, such as an animated background.

A surface that lets what is behind it show through draws on the CPU where the graphics driver cannot do that, also with `RendererChoice::Gpu`.

## Screen readers

A screen reader reads strips, popups and ordinary windows as [in any window](./accessibility), while they show. It announces a surface by its title, although nobody sees one on a strip. Give each surface one with `title` in its attributes, or with `commands::set_title` in the closure that builds it, which is the only way for a surface of the lock.

## Kiosks

A kiosk is one app full screen on a monitor, without a compositor or an X server behind it. On Linux the `kms` feature of `smudge` shows an app that way:

```toml
[dependencies]
smudge = { version = "0.7", default-features = false, features = ["kms", "bundled-fonts"] }
```

```rust
use smudge::commands;
use smudge::core::window::WindowAttributes;
use smudge::kms::{self, KmsOptions, PlatformError};
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let options = KmsOptions {
        window: WindowAttributes::new()
            .clear_color(Color::rgb(16, 17, 21))
            .into(),
        ..KmsOptions::default()
    };
    kms::run(options, || {
        column()
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .child(label("Welcome"))
            .child(button("End").on_press(commands::close))
    })
}
```

Start it from a text terminal, or as a service that has a session there. Inside of a desktop, `run` returns an error that says so and touches nothing. The example `kiosk` of the repository shows a form this way.

- **Give people a way out.** Ctrl+C does not reach the terminal while the app runs. End it with `commands::close`, or from another terminal.
- The app shows on the first connected monitor, in the mode that this one prefers. `connector`, `mode` and `scale` of `KmsOptions` choose others. It shows on one monitor at a time.
- `XKB_DEFAULT_LAYOUT` and its companions name the keyboard layout, such as `XKB_DEFAULT_LAYOUT=de`. The files of the layouts have to be installed. Dead keys and compose sequences work as the locale has them.
- There is no input method, so Chinese, Japanese and other languages that need one cannot be typed. `commands::supports(Capability::InputMethod)` is `false`.
- The CPU renderer draws. `supports(Capability::AtomicDamage)` says whether the graphics card hears which parts of a frame changed.
- The program loads no C library for this, so it can be [static](/guide/small-binary).

### Sharing the machine

The app asks the login manager for the graphics card and the input devices, which is `logind` of systemd or `elogind`. No permission for the devices is needed then, and only the session that shows has them:

- Ctrl+Alt and a function key switch to another terminal. The app goes on without a display and hears no input. Its timers wait until it shows again. Once it is back, it draws everything anew.
- Whatever way the app ends, the login manager gives the terminal back.
- Monitors and input devices may come and go. The app moves to another monitor when its own is gone, and `commands::outputs()` follows. With `connector` it waits for that one.
- When the login manager restarts, the app shows nothing until it is back.

Without a login manager that knows the program, the app opens the devices itself. That takes the permission for the files in `/dev/dri` and `/dev/input`, which a service of `root` has. Nothing can switch the terminal then, because the app keeps the keyboard for itself. Do not run it that way without another way in, such as a login over the network.

## Protocols of your own

Smudge knows only the protocols it needs itself. A shell needs more, such as the list of open windows for a taskbar. `smudge::window::wayland` lets the app use them on a connection of its own:

- `wayland::connection()` returns the connection. The first call opens it. Make an event queue on it, and bind what you need.
- `wayland::on_events(run)` calls `run` when events may have come. There you dispatch your queue and write what changed into signals.

The windows of Smudge are on another connection, which decides what you can do here:

- **What needs none of these windows works,** such as the windows of other apps, the outputs, workspaces, or a clipboard manager on a data control protocol.
- **Smudge's surfaces are unknown there.** No event names one, so you cannot use a protocol that changes a surface of Smudge, such as one that names the kind of its content. For such a protocol an app needs `unsafe` code of its own, with the raw pointers that `smudge::window::handle::with_window_handles` lends. They are good only until its closure returns.
- **Serials of input on Smudge's windows are not valid there.** A request that needs the serial of a press fails or does nothing.
- **What only the program with the focus gets does not come,** such as the plain clipboard. The compositor gives the focus to the connection that has the window.

This follows the windows of all apps with `wlr-foreign-toplevel-management-unstable-v1`. The app needs `wayland-protocols-wlr` in version 0.3 with its feature `client` as a dependency:

```rust
use std::cell::RefCell;
use std::rc::Rc;

use smudge::prelude::*;
use smudge::window::wayland::{self, wayland_client};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
};

/// The windows of all apps with their titles, and the seat that activates them.
struct Taskbar {
    windows: RwSignal<Vec<(Handle, String)>>,
    seat: WlSeat,
}

/// Follows the windows until the scope of the calling code ends. Returns `None`
/// where the compositor does not tell them.
fn follow_windows() -> Option<Taskbar> {
    let connection = wayland::connection()?;
    let (globals, queue) = registry_queue_init::<Windows>(&connection).ok()?;
    let manager: Manager = globals.bind(&queue.handle(), 1..=3, ()).ok()?;
    let seat: WlSeat = globals.bind(&queue.handle(), 5..=9, ()).ok()?;
    let windows = RwSignal::new(Vec::new());
    let taskbar = Taskbar {
        windows: windows.clone(),
        seat: seat.clone(),
    };
    let state = Rc::new(RefCell::new((queue, Windows::default())));
    let events = Rc::clone(&state);
    wayland::on_events(move || {
        let (queue, open) = &mut *events.borrow_mut();
        if queue.dispatch_pending(open).is_ok_and(|events| events > 0) {
            windows.set(open.told());
        }
    });
    Owner::on_cleanup(move || {
        let (queue, open) = &mut *state.borrow_mut();
        manager.stop();
        // Windows may still come until the compositor has heard of it.
        let _ = queue.roundtrip(open);
        for window in &open.0 {
            window.handle.destroy();
        }
        seat.release();
        let _ = queue.flush();
    });
    Some(taskbar)
}

/// A window, whose title counts once the compositor said that this was all.
struct Window {
    handle: Handle,
    title: String,
    told: Option<String>,
}

#[derive(Default)]
struct Windows(Vec<Window>);

impl Windows {
    fn told(&self) -> Vec<(Handle, String)> {
        let each = self.0.iter();
        each.filter_map(|window| Some((window.handle.clone(), window.told.clone()?)))
            .collect()
    }
}

impl Dispatch<Manager, ()> for Windows {
    fn event(
        windows: &mut Self,
        _: &Manager,
        event: manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            windows.0.push(Window {
                handle: toplevel,
                title: String::new(),
                told: None,
            });
        }
    }

    event_created_child!(Windows, Manager, [
        manager::EVT_TOPLEVEL_OPCODE => (Handle, ()),
    ]);
}

impl Dispatch<Handle, ()> for Windows {
    fn event(
        windows: &mut Self,
        handle: &Handle,
        event: handle::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut each = windows.0.iter_mut();
        let Some(window) = each.find(|window| window.handle == *handle) else {
            return;
        };
        match event {
            handle::Event::Title { title } => window.title = title,
            handle::Event::Done => window.told = Some(window.title.clone()),
            handle::Event::Closed => {
                windows.0.retain(|window| window.handle != *handle);
                handle.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Windows {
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

delegate_noop!(Windows: ignore WlSeat);
```

A taskbar shows the list as any other signal, and a press on a title activates its window:

```rust
fn taskbar() -> Element<Panel> {
    let Some(Taskbar { windows, seat }) = follow_windows() else {
        return row().child(label("This desktop does not list its windows"));
    };
    let list = for_each(
        move || windows.get(),
        |window| window.clone(),
        move |(handle, title)| {
            let seat = seat.clone();
            button(title).on_press(move || handle.activate(&seat))
        },
    );
    row().child(list.direction(Direction::Row))
}
```

- A window tells its properties one by one, and `done` says that they belong together. Show them only then.
- When its scope ends, the taskbar stops the list and destroys the handles. Otherwise the compositor goes on to send events for them.
- Not every compositor has this protocol, and there `follow_windows` returns `None`.
- Some know only `ext-foreign-toplevel-list-v1`, from `wayland-protocols` in version 0.32 with the features `client` and `staging`. It tells which windows there are, and cannot activate them.
- `connection()` is `None` in a session on X11, and outside of the run. The module exists on Linux only.
- The types come from `wayland-client` 0.31, which the module exports. Take crates with protocols in a version that uses the same one. A move of Smudge to an incompatible version of `wayland-client` is a breaking change.
- `run` ends with the owner of the code that calls `on_events`.
- `registry_queue_init` and `roundtrip` wait for the compositor. Use them to start and to end with, and not in `run`.
- Dispatch every queue on the thread of the app. A read on another thread takes in the events of all queues, and `run` hears of those only once something else wakes the app.
- A request that breaks a protocol makes the compositor end this connection, and the windows go on. `run` is called once more, where `flush` on the queue returns the error. The next call of `connection()` opens another one.
- A program that was started with `WAYLAND_SOCKET` and without `WAYLAND_DISPLAY` has a socket for one connection only, so `connection()` is `None` there.

## What does not work yet

[What works where](/reference/limits#what-works-where) compares Wayland and X11 with the other systems. In a shell, these matter too:

- **The cursor needs `cursor-shape-v1` or a cursor theme.** Without the protocol, Smudge reads the theme that `XCURSOR_THEME` and `XCURSOR_SIZE` name, or the one called `default`, and shows the first picture of an animated cursor. Without either, the compositor decides what the cursor looks like, and `Cursor::Hidden` does not hide it.
- **A layer surface keeps the size it was opened with.** Only the compositor changes it. Open another one for another size.
