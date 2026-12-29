# Inside another program

<p class="lead">A compositor, a game or a plugin can run a Smudge app without giving it a window. The host brings the clock, the input and the pixels, and draws the app's surfaces wherever it wants them.</p>

Turn on the `embed` feature. An app that opens no window of its own does not need `window`, and without it the program links no window system. `gpu`, `devtools` and `hot-reload` change nothing about that, and neither does `a11y` on Linux and the BSDs. On Windows and macOS `a11y` also compiles the windowing library, because the accessibility adapter there depends on it:

```toml
[dependencies]
smudge = { version = "0.7", default-features = false, features = ["embed", "bundled-fonts"] }
```

The `Embedded` type holds the app. It opens no window and no connection to a display, and it never reads the environment. Only a `GpuDevice` that you create for it reads some, to find the pipeline cache of the user. It keeps no thread of its own. Only a frame that repaints 500,000 physical pixels or more is drawn by up to four threads, which end before `render_cpu` returns. It works on every desktop system, and not on the web or on Android.

The example `crates/smudge/examples/host.rs` is a whole host in one file to copy from. It draws two surfaces of one app into its own memory, clicks a button and writes every frame as a picture, all without a window.

## Drawing into a pixel buffer

This host shows a counter in a surface of 280 by 140 logical pixels and presses its button once. It draws a frame before the press, because the frame lays the button out:

```rust
use std::time::Instant;

use smudge::core::input::{InputEvent, Pointer, PointerButton};
use smudge::core::window::SurfaceId;
use smudge::embed::{EmbedError, Embedded, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;

fn counter(count: RwSignal<i32>) -> impl IntoElement {
    let press = count.clone();
    column()
        .padding(px(24.0))
        .child(button("Count up").on_press(move || press.update(|count| *count += 1)))
        .child(label(move || format!("Clicked {} times", count.get())))
}

fn draw(app: &mut Embedded, surface: SurfaceId, pixels: &mut [u8]) -> Result<(), EmbedError> {
    let mut target = PixelTarget {
        pixels,
        width: 280,
        height: 140,
        stride: 280 * 4,
        format: PixelFormat::Xrgb8888,
        age: 0,
    };
    let token = app.render_cpu(surface, &mut target)?.token;
    app.presented(token, Presentation::Shown);
    Ok(())
}

fn press_once(count: RwSignal<i32>) -> Result<Vec<u8>, EmbedError> {
    let mut app = Embedded::new(Instant::now, [], WindowAttributes::new(), || counter(count));
    let surface = app.surfaces().next().expect("an app starts with one surface");
    app.configure(surface, Size::new(280.0, 140.0), 1.0);
    let mut pixels = vec![0; 280 * 140 * 4];
    draw(&mut app, surface, &mut pixels)?;

    let position = Point { x: 40.0, y: 36.0 };
    let (button, pointer) = (PointerButton::Primary, Pointer::MOUSE);
    app.handle_event(surface, InputEvent::PointerMoved { position, pointer });
    app.handle_event(surface, InputEvent::PointerDown { position, button, pointer });
    app.handle_event(surface, InputEvent::PointerUp { position, button, pointer });

    draw(&mut app, surface, &mut pixels)?;
    Ok(pixels)
}
```

## The host's loop

A host that goes on running does the same five things over and over. `wait` stands for how it sleeps: until the instant, until input arrives, or until the next refresh of its display when something is to be drawn. `show` stands for how a buffer gets to its screen:

```rust
use smudge::core::window::SurfaceId;
use smudge::embed::{EmbedError, Embedded, HostRequest, PixelFormat, PixelTarget, Presentation};
use smudge::prelude::*;

fn run(app: &mut Embedded, host: &mut Host) -> Result<(), EmbedError> {
    loop {
        for (surface, event) in host.input() {
            app.handle_event(surface, event);
        }
        app.advance();
        for request in app.take_requests() {
            match request {
                HostRequest::OpenSurface { surface, attributes, .. } => {
                    host.add(surface);
                    app.configure(surface, attributes.size, host.scale());
                }
                HostRequest::CloseSurface(surface) => host.remove(surface),
                HostRequest::Cursor(surface, cursor) => host.set_cursor(surface, cursor),
                _ => {}
            }
        }
        for surface in app.surfaces().collect::<Vec<_>>() {
            if !app.needs_render(surface) {
                continue;
            }
            let Some((width, height)) = app.pixel_size(surface) else {
                continue;
            };
            let buffer = host.buffer(surface, width, height);
            let mut target = PixelTarget {
                stride: width * 4,
                format: PixelFormat::Argb8888,
                age: buffer.age,
                pixels: &mut buffer.pixels,
                width,
                height,
            };
            let frame = match app.render_cpu(surface, &mut target) {
                Ok(frame) => frame,
                Err(EmbedError::NotConfigured) => continue,
                Err(error) => return Err(error),
            };
            let token = frame.token;
            let outcome = if host.show(surface, frame.damage) {
                Presentation::Shown
            } else {
                Presentation::Discarded
            };
            app.presented(token, outcome);
        }
        let draws = app.surfaces().any(|surface| app.needs_render(surface));
        host.wait(app.wants_advance(), draws);
    }
}
```

A frame can close its own surface. Then `render_cpu` returns `NotConfigured`, and the request to close it waits for the next round.

The first argument of `Embedded::new` is the host's clock, and it is the only one the app has. The app reads it whenever the host hands it something, so a timer that a press starts counts from that press, however long the host slept before. A host that pauses its app or replays a recording gives a clock of its own there. The second one names what the host can do, such as `[Capability::SeveralWindows]` for one that shows more than one surface. `commands::supports` reads it, already while the app is built.

Two answers tell the host how long to sleep, and it needs both:

- `wants_advance` returns when the host goes round again. That is the deadline of the next timer, which fires in the first `advance` or frame after it and in no other call. An instant that has come means now, because the app made a request or has work to catch up on. `None` means that nothing is due.
- `needs_render` says whether a surface waits for a frame. The host draws it when the display it is on takes the next one, so surfaces on displays of different speeds each keep their own pace. An animation wants its next frame as soon as one is drawn, and a hidden surface wants none.

A host can write the app's signals itself, and close a window through its `WindowHandle`. What that sets off runs in the next `advance`, and `wants_advance` answers with now until then. So a host asks after everything it did, and not only after input.

Work can also arrive from another thread, through a channel of the app. `set_waker` takes the function that ends the host's sleep then. It runs on the other thread, once for all that arrives until the next `advance`. In an event loop with file descriptors, let it write to one.

## The life of a surface

| Step | What happens |
|---|---|
| The app opens a surface | The host gets `HostRequest::OpenSurface` with the attributes the app asks for. The app's first surface comes the same way. |
| `configure` | The surface gets its size in logical pixels and its scale. Until then it lays out and draws nothing. A later call resizes it, and the next frame repaints everything. With an empty size the surface has no pixels, hears no input and loses a held press. |
| `refuse_surface` | The host turns the surface down. The app reads the reason from its `WindowHandle` and can open another one instead. A surface that has a size already stays. |
| `set_visible` | The host says whether anything of the surface can be seen. A hidden one asks for no frames. |
| `close_surface` | The host closes the surface, as the close button of a window does. Its cleanup runs. The app goes on, also without its first surface. |
| The app closes the surface | The host gets `HostRequest::CloseSurface`. A surface that the host opened with `open_surface` stays, and the host gets `WindowCommand::Close` as a request. |

`HostRequest::Window` carries what the app asks of its window, such as a move that starts with the press the app handles now. `set_window_state` reports what became of it, for example that the surface is maximized. The title, the icon and the cursor have requests of their own. A cursor belongs to its surface: `Embedded::cursor` returns it, and the host shows that of the surface the pointer is over. The host decides what each one means, and it can ignore them.

A wish for another size arrives as `WindowCommand::SetSize`, and the host answers with `configure`. A command can also arrive before the host configured the surface. Then it says how the surface should open and counts more than the attributes. `SetVisible`, `SetInputRegion`, `SetFullscreen`, `Minimize` and `ShowMenu` come only to a host that named the capability for them. `SetBackgroundBlur` comes to every host. One that blurs what is behind its surfaces names `BackgroundBlur`, because the app chooses more solid colors without it.

### The look and other settings

`with_app` lends the app as the setup of a window run does. The host sets the stylesheet, the color scheme and the reduced motion there, because an embedded app asks no desktop for them:

```rust
use smudge::core::stylesheet::Stylesheet;
use smudge::core::theme::ColorScheme;

app.with_app(|app| {
    app.add_stylesheet(Stylesheet::parse("host.css", "button { border-radius: 0; }"));
    app.set_color_scheme(Some(ColorScheme::Dark));
    app.set_reduced_motion(true);
});
```

### Title bars for other programs

`title_bar` is a widget for the windows of other programs too. The host opens a surface for each bar and tells it about the window, and the bar looks and behaves like that of a [window frame](./styling#window-frames):

```rust
use smudge::commands::WindowState;
use smudge::prelude::*;
use smudge::widgets::title_bar;

let (bar, ()) = app.open_surface(WindowAttributes::new(), || ((), title_bar()))?;
app.configure(bar.id(), Size::new(640.0, 30.0), 1.0);
app.set_title(bar.id(), "Terminal");
app.set_window_state(bar.id(), WindowState::default().with_maximized(true));
app.set_focus(Some(bar.id()));
```

`set_title` and `set_window_state` report what the host knows, so they set off no request. What the user does with the bar arrives as `HostRequest::Window` with the command: `Move`, `ToggleMaximize`, `Minimize`, `ShowMenu` or `Close`. The state stays as it is until the host carried the command out and reports the new one. `Move` comes once the pointer dragged a few pixels, so the host starts it only while the button is still down. A second press right after a click asks for `ToggleMaximize`. Report the place of the window in `WindowState::with_position` too, so that a window that moved between the two presses is not maximized. `set_focus` makes a bar the active one, whether or not the host sends it any keys. `Close` is a wish too. The bar stays until the host calls `close_surface`, for example because the program asks about unsaved changes first. The other two buttons and the menu are there when the capabilities given to `Embedded::new` hold `Capability::Minimize`, `Capability::Maximize` and `Capability::WindowMenu`.

The resize edges are not part of the bar, because they lie around the whole window. The host finds them itself.

### Menus and other popups

A menu that extends past its window is a surface of its own. The app opens it with the role `Popup` and says what it belongs to, in the logical pixels of the surface that opens it. This works in a host that names `Capability::Popup` next to `Capability::SeveralWindows`, and in an app of its own on [Wayland](./shells#popups-of-your-own) and X11. In every other host, and on Windows and macOS, the open fails with `SurfaceError::Unsupported`:

```rust
use smudge::commands;
use smudge::core::window::{PopupPlace, SurfaceRole};

let button = Rect::new(8.0, 4.0, 48.0, 28.0);
let place = PopupPlace::new(button).grab(true);
commands::open(WindowAttributes::new().role(SurfaceRole::Popup(place)), || {
    column().child(label("Restore")).child(label("Close"))
});
```

`PopupSide` and `PopupAlign` put the popup above or beside that rectangle, or line it up with the other edge. They follow the writing direction, as the menus inside a window do. `grab` says that the popup wants the pointer and the keyboard until it closes.

The host gets `HostRequest::OpenSurface` with the role in the attributes and with the parent. `wanted_popup` returns where the popup goes and the size that its content would like to have, and `PopupPlace::place` finds the area. The room is what the output covers, in the coordinates of the parent:

```rust
use smudge::core::window::SurfaceId;
use smudge::embed::Embedded;
use smudge::prelude::*;

fn place_popup(app: &mut Embedded, popup: SurfaceId, room: Rect) -> Option<Rect> {
    let output = Size::new(room.width(), room.height());
    let (place, size) = app.wanted_popup(popup, output)?;
    let area = place.place(size, room);
    app.configure(popup, Size::new(area.width(), area.height()), 1.0);
    app.set_popup_position(popup, area.origin());
    Some(area)
}
```

A popup that does not fit on its side goes to the other one, then it moves along, and one that is larger than the room gets the size of the room. A host with rules of its own reads the fields of `PopupPlace` instead. `shadow` is the part of the size at each edge that is only shadow. It may lie outside of the room, and a click there belongs to what is below.

`wanted_popup` answers before the first `configure`, and `wanted_size` does the same for every surface. The question draws nothing, but it lays the surface out, a second time when the content wraps, and a third time when the root element has a padding or a margin in percent. What the surface shows stays as it is. Until the first `configure` a popup measures its text at the scale of the surface that opens it. The same question is cheap until something changes the size. `HostRequest::WantedSize` says once when that may be so, and the host asks again and places the popup anew.

When the user presses outside of a popup with a grab, the host closes it with `close_surface`. Smudge handles Escape itself when nothing in the popup takes the key. A popup that the app opened closes, and the host gets `HostRequest::CloseSurface`. One that the host opened with `open_surface` belongs to the host, which gets `HostRequest::Window` with `WindowCommand::Close` instead and answers with `close_surface`.

The menus, dropdowns and tooltips of the widgets become such popups by themselves when they do not fit into their window, so a title bar of 28 pixels can have a whole menu. One that fits stays inside. The host treats them like any other popup, and a few things are good to know:

- **Its place.** The user can press a menu button, keep it down and let go on an entry. The host sends all of that to the surface that was pressed, and the app finds the entry by the place that `set_popup_position` told. In a host that never calls it, every menu still opens, takes clicks and keys, and closes. Only such a drag misses, and only when the menu is not where it goes with room on every side.
- **The keyboard.** A menu asks for a grab. The host gives it the focus with `set_focus` and sends the keys there. When the menu closes, the host gives the focus back to the window, and the app puts it on the node that had it. Between the two calls the app waits for a tenth of a second before it takes the keyboard for lost and closes the menu.
- **Tooltips.** They ask for no grab, and the pointer goes through them. `App::takes_pointer` returns `false` for the surface of one, and the host leaves its pixels out when it looks for what is below the pointer.
- **Refusing one.** After `refuse_surface` the menu shows inside of its window, cut at the edge.
- **Accessibility.** The menu is part of the tree of its window, and `accessibility` returns nothing for its own surface.

### One app or several

One `Embedded` with many surfaces is the way to draw many small things, such as the title bars of a compositor. They share the signals, the timers and the renderer with its glyphs. The host opens such surfaces itself with `open_surface`, sizes them, and gets no request for them:

```rust
let (bar, title) = app.open_surface(WindowAttributes::new(), || {
    let title = RwSignal::new("Terminal".to_owned());
    let shown = title.clone();
    (title, label(move || shown.get()))
})?;
app.configure(bar.id(), Size::new(640.0, 28.0), 1.0);

title.set("Editor".to_owned());
```

The build closure returns what the host keeps beside the view, here the signal behind the title. What the closure creates goes when the surface closes. A signal the host creates outside the app has no owner and stays until the thread ends, so the state of a surface that comes and goes belongs in its closure.

The first surface of such an app needs no size, and then it costs nothing.

The repository has a small Wayland compositor that does this, in `tests/consumers/compositor`. Its title bars are the `title_bar` widget, it opens the window menu as a surface that fits its items, and it resizes windows at the edges it finds around them. It also shows how a waker, a timer, a keyboard and an [input method](#input-methods) of the host's own reach the app. `cargo run` there opens it in a window on your desktop, and prints how to start a program inside of it.

Each part of the example is a file to start from:

| File in `src` | What it shows |
|---|---|
| `title_bars.rs` | The one `Embedded` behind everything the compositor draws, and the title bars. |
| `windows.rs` | The order, the size and the menu of the windows, and the field that renames one. |
| `panel.rs` | A panel along the bottom that lists the windows and shows the time. Maximized windows leave its space free. A file that somebody drops on it opens. |
| `launcher.rs` | A field that finds a program by its name and starts it. Dragging a program out of it gives another one its command. |
| `layers.rs` | Bars, launchers, notifications and wallpapers of other programs, through `zwlr_layer_shell_v1`. |
| `pointer.rs`, `keyboard.rs` | Who gets the pointer and each key. |
| `cursor.rs` | What the pointer looks like: the shape or the picture of a program, or what the app asks for. |
| `drag.rs` | Drags between programs, and between those and the app. |
| `popups.rs` | The menus that the programs open from their windows and bars. |
| `text_input.rs`, `input_method.rs`, `virtual_keyboard.rs` | The input method of the desktop. |
| `protocols.rs` | What else the programs ask for. |
| `drawing.rs` | When a frame is due, and what it contains. |
| `nested.rs` | The window on your desktop. A window manager has a display and input devices in its place. |

The panel and the launcher belong to the compositor itself. They need no protocol, and they see its windows as they are. A desktop can also have them as programs of their own, and `layers.rs` is what these need:

- A bar gets the length of its edge and reserves its space there. Maximized windows and the panel of the compositor keep out of it, and a new window opens beside it. A bar that opens over the title of another window moves that window until its title is in reach. Afterwards the user can put it below the bar again. What a hidden or closed bar had is free at once.
- A surface that wants the keyboard alone has it as long as it shows above the windows. Only the window menu and the launcher of the compositor come before it, and it has the keyboard again when they close. One that wants it on demand gets it with a press, until the next press on something else.
- A surface above the windows hides them, and one below them is the wallpaper or a widget on it.

- A menu of a bar opens above all windows and stays on the output. It gets the pointer and the keyboard as the menu of a window does, also when the bar itself wants no keys. It closes when its bar hides.

The example has one output and puts every surface there. The toolkit behind the example ends a debug build when a program asks for a side of more than 2,147,483,647 pixels, and a release build takes that for no wish.

A window manager has three parts, and it helps to know which one a question belongs to:

| Part | What it does |
|---|---|
| Smudge | Lays out and draws the title bars, menus, panels and fields, and gives you their pixels or textures with what changed. Takes the input you send to them, and says which cursor, size, popup, clipboard text or text field they ask for. |
| The protocol library | Speaks Wayland with the programs, keeps the state of their surfaces, and knows displays, input devices and keymaps. |
| You | Decide where windows are, what is on top, who gets the pointer and the keyboard, which shortcuts exist and when a frame is drawn. Put the pixels of the programs and of Smudge together on the screen. |

The menus that the programs open themselves are popups of the window system, and a compositor has rules to keep for them. The example has each of these in one place, and a window manager needs them too:

- A press, the moves after it and its release go to one surface, wherever the pointer is meanwhile. Nothing hears of the rest once that surface is gone. The one exception is a press that opens a menu, because it may end on a choice in there. The program names the serial of that press for it. A menu that a key opened leaves a held press where it began. `Hold` in `pointer.rs` is that rule.
- When the screen loses the mouse or the keyboard, for example because the user switches to another console, whatever is down comes up. Otherwise a program waits for a release that never arrives. A press on a surface of the compositor's own app ends with `PointerCancelled` instead, because a release there clicks what is below it.
- A popup gets the pointer and the keyboard only when its program names the last press that the program heard of. The toolkit behind the example does not check that by itself.
- While a menu is open, all windows of its program still hear of the pointer. The example leaves their order as it is, and a window manager may raise the one that is pressed as long as the menu keeps the keyboard.
- The newest popup is on top, and each is above the one it belongs to. A program that closes them in another order gets an error.

The toolkit carries a drag from program to program and knows nothing of the surfaces that Smudge draws. `drag.rs` closes that gap, and these rules are worth to know before you change it:

- Nobody but the drag hears of the pointer until the last button comes up. Escape ends it without a drop, and so does the loss of the mouse. The pointer leaves the programs first then, because the toolkit takes the end of its grab for a drop.
- A program names its files only when somebody asks, and it may take its time. The example asks when the drag first reaches the app and never waits for the answer. A drop that comes before it is delivered with it.
- The toolkit tells a program that nobody took its drag when it falls on a surface of the app, because no program was below it. The files arrive all the same. The program must only not count on hearing so.

Several `Embedded` fit apps that have nothing to do with each other. All of them stay on the thread that created them.

### From the example to a display of its own

The example shows its output in a window of your desktop. On a bare console, `nested.rs` goes and the display, the input devices and the session take its place. The toolkit has all of these behind features, and the rest of the example stays. The steps below follow from its documentation, and nobody has run them with this example yet. Take them in this order, because each one can be tried before the next:

1. **The session** (`backend_session_libseat`). `LibSeatSession` opens the devices without root rights. Give the compositor a key that ends it before anything else, and let Control, Alt and a function key call `change_vt`. Without them there is no way back from a black screen.
2. **The input devices** (`backend_libinput`, `backend_udev`). A `LibinputInputBackend` on the session delivers keys, buttons and the wheel, which go to the same calls that `nested.rs` makes. A mouse reports how far it moved, so add that to the last place and keep the sum on the output.
3. **The display** (`backend_drm`). `primary_gpu` finds the card, and the session opens it for a `DrmDevice`. Pick a connector that has a display, its preferred mode and a free CRTC, and create the output with that mode and with the size and the name of the display.
4. **The frames.** A `DrmCompositor` takes the elements that `drawing.rs` collects now, in place of the picture in memory. With a `DumbAllocator` the renderer of the example keeps working and no GPU library is needed. Queue a frame, and plan the next one when `DrmEvent::VBlank` says that it is on the display. That replaces the fixed refresh time.
5. **The pointer.** No desktop draws it any more. Load the shape that `Compositor::cursor` names from the cursor theme, and put it first in the list with `Kind::Cursor`.
6. **Leaving and coming back.** When the session pauses, suspend libinput, pause the `DrmDevice`, and release every key and button as `nested.rs` does when it loses the focus. When it is active again, resume both and draw the whole output.
7. **More than one display.** `UdevBackend` tells when a card or a display changes. The example has one output, so windows, bars and the panel need to know which one they are on.

Programs that draw with the GPU want `linux-dmabuf` too, and then `GlesRenderer` with `backend_gbm` and `backend_egl` replaces the renderer in memory. The pixels of Smudge go through both the same way.

Install libseat, libinput and udev with their development files for the first steps. Try each step on a second console while your own session keeps running on the first one.

## Targets

A target is a slice of pixels with a description. One that does not fit returns `EmbedError::BadTarget` with the reason. Then nothing is drawn, and the frame is still to come.

| Field | What it has to be |
|---|---|
| `width`, `height` | What `pixel_size` returns, which is the configured size times the scale, rounded. |
| `stride` | The bytes from one row to the next, at least four for each pixel of the width and a multiple of four. |
| `pixels` | At least `stride * (height - 1) + width * 4` bytes. The bytes between the rows stay as they are. |
| `format` | `Xrgb8888` or `Argb8888` with blue first in memory, `Xbgr8888` or `Abgr8888` with red first. The colors of the formats with alpha are multiplied by it. |
| `age` | How many shown frames ago the buffer was drawn: 1 for the frame on the screen, 2 for the one before it, 0 when that is unknown. An age above 3 draws everything, as 0 does. |

A surface with a translucent `clear_color`, given as a literal color, lets what is behind it through. It needs a format with alpha. An ordinary window with `transparent` does so when the host names the capability `Transparency`, and has its `clear_color` otherwise.

`render_cpu` draws only what the buffer lacks. `Rendered::damage` is what changed on the screen, for a host that tells its display what to update. `Rendered::written` is what was drawn into the buffer, for a host that copies it into a texture.

The host answers every frame with `presented`, before it draws the next one of the same surface:

- `Shown` when the frame reached the screen. Ages count only these. A host that keeps one buffer for each surface and draws from it whenever it wants says `Shown` right away and gives the age 1 from then on.
- `Discarded` when it did not, for example because a page flip failed. What the frame changed becomes part of the next one. The contents of that buffer count as unknown.

A frame can turn out to change nothing, and then its `damage` is empty. Either answer is right for it: it does not count for the ages, and no other frame is due.

Without an answer the next frame repaints everything, so a host that never reports is slow and not wrong. After it created new buffers or drew into one, the host calls `target_changed`.

The age is a promise. When something scrolls, `render_cpu` moves the pixels that are in the buffer already and draws only the rest. It does so only after it knows from the answers that every frame since then was shown. A buffer with other pixels than its age says keeps them.

### Textures of the GPU

With the `gpu` feature, `render_gpu` draws into a texture of the host instead, with the host's own device and queue. Both have to use the same version of wgpu, which is `smudge::gpu::wgpu`:

```rust
use smudge::core::window::SurfaceId;
use smudge::embed::{EmbedError, Embedded, Presentation};
use smudge::gpu::{GpuDevice, GpuError, wgpu};

fn lend_the_device(
    app: &mut Embedded,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> Result<(), GpuError> {
    let shared = GpuDevice::new(adapter, device.clone(), queue.clone())?;
    app.set_gpu(Some(shared));
    Ok(())
}

fn draw_into(
    app: &mut Embedded,
    surface: SurfaceId,
    texture: &wgpu::Texture,
) -> Result<(), EmbedError> {
    let token = app.render_gpu(surface, texture)?.token;
    app.presented(token, Presentation::Shown);
    Ok(())
}
```

`GpuDevice::new` compiles the shaders, which can take a second, so a host creates one at its start and clones it for every app on the thread. The limits that the device needs come from `smudge::gpu::device_limits`. The device stays as the host made it, so the host also chooses how much memory wgpu reserves. With `memory_hints: wgpu::MemoryHints::MemoryUsage` in the `DeviceDescriptor` it reserves little more than it uses. With the default it reserves blocks of 64 to 256 MiB, which suits a host that has much of its own to draw.

| The texture | What it has to be |
|---|---|
| Size | What `pixel_size` returns, with two dimensions, one layer and one sample for each pixel. |
| Format | `Rgba8Unorm` or `Bgra8Unorm`. The colors are multiplied by their alpha. |
| Usage | `RENDER_ATTACHMENT`, and what the host needs to read it. |
| Origin | The device that the host gave to `set_gpu`. |

Every frame is drawn whole, so a texture has no age and may hold anything before. The commands are submitted when the call returns, and nothing waits for the GPU. What the host submits to its queue afterwards sees the finished frame.

A texture that the device refuses gives `EmbedError::Refused`, and a lost device gives `EmbedError::DeviceLost`. The surface then needs another frame, and the host's own handler for errors of wgpu hears of neither. After a loss the host creates another device and calls `set_gpu` again, or goes on with `render_cpu`. The two can take turns at any time.

## What each side may assume

| The host may assume | The app may assume |
|---|---|
| No call waits for the display, the GPU or another program. A frame takes as long as the app's own code and the drawing. | All calls come from the thread that created the app. |
| Bad sizes, strides and textures are errors, and nothing is drawn. Input for a surface that is gone or has no size does nothing. | The clock never goes back. An earlier time counts as no time passed. |
| `render_cpu` writes only into the slice and never between its rows. | A buffer holds what its age says. The host calls `target_changed` or gives the age 0 when it does not. |
| A frame that was refused, discarded or never answered costs a larger repaint later, and never a wrong pixel. | Each frame gets its answer before the next one of the same surface. |
| A surface can close at any time, also in the middle of a press. | A press ends with its release or with `PointerCancelled`. |

### When the app panics

A panic in the code of the app goes through the call of the host that ran it, as any panic does. The host catches it with `std::panic::catch_unwind` if it wants to go on. The app is over then: `has_panicked` returns `true`, drawing returns `EmbedError::Panicked`, and every other call does nothing. A frame during which it happened may have left anything in its target.

```rust
use std::panic::{AssertUnwindSafe, catch_unwind};

use smudge::embed::Embedded;

fn advance_or_end(slot: &mut Option<Embedded>) {
    let Some(app) = slot else { return };
    if catch_unwind(AssertUnwindSafe(|| app.advance())).is_err() {
        *slot = None;
    }
}
```

Dropping the app closes its surfaces and runs their cleanup. Other apps on the thread go on, and a new one can take its place. A program built with `panic = "abort"` ends at the panic instead.

## Input and focus

`handle_event` takes the events of `smudge::core::input`, with positions in the logical pixels of the surface. The host picks the surface of every event:

- The pointer belongs to the surface below it. While a button is down it belongs to the surface the button was pressed on, wherever it goes, and the release goes there too.
- When the mouse goes from one surface of the app to another, the app tells the first one that it left. When it goes to anything else, the host sends `PointerLeft` to the surface it was on. Without it, what was under the pointer stays lit.
- When the host takes a press over, as it does to carry out `WindowCommand::Move` or `WindowCommand::Resize`, the surface gets `PointerCancelled`. The release then stays with the host. Until that event the press goes on, so a host that ignores the request hands over the release as always, and the click completes.
- Keys go to the surface that `set_focus` named. A surface shows its caret only while it has the focus. The release of a key goes where its press went.
- A held key repeats only if the host repeats it, with `KeyEvent::repeat` set.

`key_from_keysym` turns an XKB keysym into a `Key`, as a native window does it. Give it the character of the key in every case. `KeyEvent::text` is only what the key types, so it stays empty for a release and while Control is held:

```rust
use smudge::core::input::{InputEvent, KeyEvent, Modifiers};
use smudge::embed::key_from_keysym;

if let Some(key) = key_from_keysym(keysym, character) {
    app.handle_event(
        surface,
        InputEvent::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Modifiers { control, ..Modifiers::default() },
            text: character.filter(|_| !control).map(str::to_owned),
        }),
    );
}
```

What the app copies stays inside it until the host gives it a clipboard with `set_clipboard`.

### Drags to and from other programs

An app offers other programs a drag with [`drag_out`](/guide/drag-and-drop#dragging-out-of-the-app). A host that can carry it names `Capability::DragOut`. Without that the drag stays in its surface.

```rust
use smudge::core::geometry::Point;
use smudge::core::window::SurfaceId;
use smudge::embed::{Embedded, HostRequest};

/// What is below the pointer during a drag.
enum Below {
    App(SurfaceId, Point),
    Program,
    Nothing,
}

fn drag_moved(app: &mut Embedded, below: &Below) {
    app.drag_over(match *below {
        Below::App(surface, position) => Some((surface, position)),
        Below::Program | Below::Nothing => None,
    });
}

fn drag_dropped(app: &mut Embedded, below: &Below) {
    match *below {
        Below::App(surface, position) => app.drop_drag(surface, position),
        Below::Program => {}
        Below::Nothing => app.end_drag(None),
    }
}

fn answer(host: &mut impl Drags, request: HostRequest) {
    match request {
        HostRequest::Drag(_, Some(drag)) => host.start(drag.types(), drag.actions),
        HostRequest::Drag(_, None) => host.cancel(),
        HostRequest::DragIcon(_, icon) => host.show_icon(icon),
        _ => {}
    }
}
```

`HostRequest::Drag` says that the host runs the drag from now on. The app wants no pointer events for it, and its picture comes with the next frame of the surface. `HostDrag::types` holds the bytes for each MIME type that another program may ask for. After a drop on another program, the host waits until that has everything, and then calls `end_drag` with what the program did. The source may delete its own after `DragAction::Move`, so an earlier call loses data.

Files that another program drags reach the app as `InputEvent::FileHovered` with each motion, and then as `FileDropped` or `FileHoverCancelled`. `dropped_files` reads them from the `text/uri-list` of that program. Other types from other programs have no way into an app yet, also in a window of its own.

### Input methods

An input method composes text that no single key types, such as Chinese, or it is the keyboard on a screen. A host that has one names `Capability::InputMethod`. Then `HostRequest::TextInput` tells it which field of the focused surface takes text:

| Field of `HostTextInput` | What it says |
|---|---|
| `key` | Names the field and the state of its text. The host sends it back with each answer. |
| `purpose`, `multiline` | What the text is for, and whether it may have several lines. |
| `sensitive` | The text is a secret, as every password is. The input method should not learn from it and suggest nothing. |
| `area` | Where the suggestions go, in the logical pixels of the surface. The host adds the place of the surface, on every output and for a popup too. |
| `text` | The text around the cursor, with the cursor and the other end of the selection in bytes. It has at most 4,000 bytes, which is the limit of one message of the Wayland protocols, and never cuts a character. For a secret it is `None`, and the input method cannot delete there. |
| `by_input_method` | Whether the input method alone changed the field since the last request. After another change it starts over. |

The request comes again whenever one of these changed, also after a frame that moved the caret, and only the newest one waits. `None` says that the surface has no field any more. The app has dropped the composed text then, and the host resets its input method. When the focus goes from one field to another, `None` comes first.

`compose` takes the answer. An `InputMethodEdit` has the parts that `zwp_input_method_v2` sends before its `commit`: how much to delete around the selection, the finished text and the text that is still composed. They apply in the order of the protocol and together, so the app sees one change and the user takes back one step, which joins no other:

```rust
use smudge::core::window::SurfaceId;
use smudge::embed::{Embedded, HostTextInput, InputMethodEdit};

/// The field that the host's input method types into.
#[derive(Default)]
struct Typing {
    field: Option<HostTextInput>,
}

impl Typing {
    /// Answers `HostRequest::TextInput`.
    fn follow(&mut self, _surface: SurfaceId, field: Option<HostTextInput>) {
        self.field = field;
    }

    /// Takes what the input method sent in one go.
    fn write(&mut self, app: &mut Embedded, commit: String, preedit: String) {
        let Some(field) = &self.field else { return };
        let mut edit = InputMethodEdit::default();
        edit.preedit_cursor = Some((preedit.len(), preedit.len()));
        (edit.commit, edit.preedit) = (commit, preedit);
        app.compose(field.key, edit);
    }
}
```

A real host also fills in `delete_before` and `delete_after`. The composed text shows in the field, and the value of the app gets it once it is finished.

`compose` returns the key for the next answer, so a host can send several in a row before it reads its requests. An input method runs beside the app, so its answer can be late:

- The field changed in between, because the user typed or the app wrote. The deletion was counted in the old text and is left out. The rest applies, and no word is lost.
- The field lost the focus. `compose` changes nothing and returns `None`, also when the field has the focus again, because it has a new key then.
- The field takes no text at the moment, as while a number is dragged. `compose` changes nothing and returns `None` here too.

Nothing waits for an answer. Without one, the app goes on and the fields take what the keys type. Keys that the input method gets first are the host's to hand on, once it knows that the input method has no use for them.

A host with an input method of another shape can send the events of a window to `handle_event` instead: `ImePreedit`, `ImeCommit`, and `ImeEdit` with the latest key. A widget of your own that takes text needs an [`EditorState`](./text-and-input#your-own-editor) for all of this.

The example compositor plays both parts that a window manager has. `text_input.rs` answers its clients through `zwp_text_input_v3`, `input_method.rs` answers the input method through `zwp_input_method_v2`, `virtual_keyboard.rs` takes its keys through `zwp_virtual_keyboard_v1`, and `keyboard.rs` decides who gets each key. Start it with the command of an input method as its argument:

- **One place knows what was told.** The compositor counts each `done` and remembers which field and which state of its text it was for. An answer goes to that field alone, or nowhere. A client that ends leaves the field of another one alone.
- **A client cannot send anything that ends the session.** An unknown purpose or a cursor outside of the text counts as left out.
- **The keys** go to an input method that asked for them, and come back through a virtual keyboard. The compositor remembers for each held key who heard it go down, so that the same one hears it come up and no key repeats for good.
- **Only the program that the compositor started** can be the input method, because it reads every key and types everywhere.

Five things are left for a window manager. The suggestions get no pointer. Of several windows with suggestions only the newest shows. A keyboard of the input method with a keymap of its own types nothing, because the clients get one keymap. A program that asks for a second `wl_keyboard` while one of its menus is open may hear on it of a key that the input method holds back. And the example loads the bundled font alone, which has no Chinese letters, so a window manager needs the fonts of the system.

## Screen readers

With the `a11y` feature, `accessibility` returns the AccessKit update of a surface, the whole tree at first and only the changes later. The tree follows the frames, so the host asks after every frame it drew and hands the update to whatever serves its assistive tools. `None` means that the frame changed nothing there. `accessibility_action` carries out what such a tool asks for.
