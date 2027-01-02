# The run loop and the window system

<p class="lead">A window runs on two halves. The driver decides when the app's frames run and what they present. The backend knows one window system. They talk through plain events and requests, so the same run loop works on any window system, and an app keeps its state while it has no surface to draw on.</p>

Apps see only `run` and its options. The parts that [another crate's window](#a-window-from-another-crate) needs are public in `smudge_platform::backend`, and the rest of this page is private to `smudge-platform`.

## Who owns what

| The driver, `driver.rs` | The backend, `backend.rs` and `backend/` |
| --- | --- |
| The `App` with its tree and signals | The event loop and the thread it runs on |
| When a frame runs, and how frames are paced | The window and its surface |
| The presenter, while there is a surface | Creating a presenter for its surface |
| Timers and deadlines | Sleeping until an event, a wake or the instant the driver named |
| The accessibility tree and what changed in it | The adapter that hands the tree to a screen reader |
| The queue of window commands | Carrying out commands, cursors and input method requests |
| The devtools overlay | Input translation, the clipboard and drag and drop |

`Backend` is an enum with one variant for each backend in the build. Linux has a backend for [Wayland](#the-clipboard-and-drops-on-wayland) and one for [X11](#windows-on-x11), which `smudge-platform` brings itself. Windows, macOS, the BSDs and the web share the winit backend. One variant holds a window that another crate provides. Test builds add a window system in memory, which runs on a virtual clock.

On Linux, the session chooses the backend of the run, in `Prepared::new` of `window.rs`. Wayland comes first, where `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set and not empty, and X11 where only `DISPLAY` is. When the compositor cannot be reached and `DISPLAY` names a server, the app opens its windows there and a warning says so. It makes no difference whether the app starts with a window or a layer surface. What only Wayland has, such as the session lock, then answers as in any session on X11. A build for one window system uses that one alone, and its error names the feature that the session needs. Only the chosen backend connects.

Neither backend loads a library of the window system. Both speak its protocol over a socket, in plain Rust. Only the GPU renderer brings libraries along, because a graphics driver wants the pointer of a connection that the C library made. A build with `gpu` therefore uses `libwayland-client` for the connection on Wayland, and `libxcb` on X11 once a window draws on the GPU.

Everything in the left column that belongs to one window lives in a `Pane`, in `driver/pane.rs`: the presenter, the pacing, the accessibility tree and the devtools overlay. The driver keeps the panes of the open windows in a list, and [several windows](#several-windows) says how it runs them.

On Wayland, the backend decides which of its windows a screen reader gets. A window has an adapter from its first surface until it hides, and while the session is locked only the surfaces of the lock have one. An adapter that ends first replaces its tree by an empty window, because it leaves the message bus on a thread of its own and could be read until then. A request names the adapter that it came through, so one that was meant for an earlier adapter reaches no window. While the app waits for a lock, the loop reads what the compositor sent before it serves a request, or the request could overtake the answer.

## What crosses the seam

- **`BackendEvent`** goes from the backend to the driver. The surface was created, changed its size or scale, or went away. The window system wants a frame. Input arrived. The user closed the window, or the connection to the window system broke.
- **`SurfaceRequest`** goes from the driver to the backend. It sets the title, the icon, the cursor, the pointer lock or the input method area, or carries out a window command. The driver sends one only while there is a surface. What the driver has to know at a given moment, such as whether the window has the input focus, it asks the backend directly.
- **`PlatformEvent`** goes from a service to the driver, through a `Waker` that any thread may hold. The service can be the color scheme watcher, a channel of the app or a screen reader. The backend's loop wakes up and passes the event on.

The driver never blocks and starts no loop of its own. Whichever thread runs the window system's event loop calls into it, and that thread is the app's UI thread.

## One frame

```text
 window system         backend                    driver                  app
      │                   │                          │                     │
      │                   │◄──── ask for a redraw ───│◄── a signal write ──│
      │◄─ request redraw ─│                          │                     │
      │── redraw now ────►│                          │                     │
      │                   │── event(Redraw) ────────►│                     │
      │                   │                          │── frame() ─────────►│
      │                   │                          │◄── list and damage ─│
      │◄─────────────────────── the presenter draws and presents           │
      │                   │◄── input method area ────│                     │
      │                   │◄── cursor ───────────────│                     │
      │                   │◄── returns ──────────────│                     │
```

The presenter takes the whole frame, which is the display list and its damage, so a backend is free to present through a CPU buffer, a GPU surface or a drawing API of the system. [Anatomy of a frame](/internals/frame) describes what happens inside `frame()` and the presenter.

## An idle wait

```text
 window system         backend                    driver              other thread
      │                   │                          │                     │
      │                   │── turn() ───────────────►│                     │
      │                   │◄── sleep until 12:00:05 ─│                     │
      │                   ┆ sleeps                   │                     │
      │                   │◄───────────────────────────────── wake ────────│
      │                   │── service(Wake) ────────►│                     │
      │                   │◄── ask for a redraw ─────│                     │
      │◄─ request redraw ─│                          │                     │
      │                   │── turn() ───────────────►│                     │
      │                   │◄── sleep until 12:00:05 ─│                     │
```

The backend calls `turn` after each batch of events, right before it sleeps. `turn` runs the deadlines and timers that are due and returns the earliest instant something else is due, or nothing when only an event can bring more work. It also polls the tasks that are ready, and asks for another turn at once if it left some. An idle app therefore sleeps without a timeout. A wake sent while the loop is awake makes its next sleep end at once.

A deadline is a callback that a service of the crate leaves with the driver through `add_deadline`. It runs once, between two frames, and never before its instant. It gets the app but runs outside every surface, so it owns nothing and belongs to no window. Code that needs a window, such as a command, runs inside `App::configure`. Deadlines that are due together run in the order of their instants, and `cancel_deadline` takes one back.

## A surface that comes and goes

Some window systems take the surface away while the app goes on, for example when a phone shows another app. The driver then drops the presenter before the event returns, so nothing holds the surface anymore, and keeps the app.

While there is no surface:

- No frame runs, so nothing is laid out, painted or presented. A tick callback does not run. Springs draw nothing but follow the clock, so a transition that ran out meanwhile shows its end in the first frame back. On a [window from another crate](#a-window-from-another-crate) they stand still instead and go on in that frame.
- Timers and deadlines run, and what they write is kept. On a window from another crate the app's timers wait instead, and those that came due run before the first frame back.
- Input that still arrives reaches the app. The input focus, a press, a composition, a hover and a file drag end with the surface, because the events that would end them may never come.
- Messages from other threads are delivered as they arrive, and the effects that react to them run, so work that ends in the background can close the app. What a handler writes shows in the first frame back.
- An effect that opens a window or sets the color scheme does its work too.
- A command that closes the window or quits is carried out. Any other window command is dropped.

When a surface arrives, the driver takes its size and scale, creates a new presenter and asks for a frame, which repaints everything. The window system also learns the latest title and icon, the cursor and the input method state again.

An app may start without a surface. It is laid out at the size its options ask for until the first one arrives.

## Several windows

Every window shows one surface of the app, and a `SurfaceId` names both. The backend hands each `BackendEvent` over together with that name. The driver borrows the surface from the app while the pane of the window handles the event, so a handler reads and commands its own window.

A window opens in three steps:

1. `window::open` creates the surface in the core and notes the wish. When the handler has returned, the driver collects it and queues a `Wanted`.
2. The backend takes it with `take_wanted` and creates the window.
3. It answers with `opened`, and the surface is laid out and drawn, or with `refused`, and the surface is cleaned up with the state `Failed`.

After every event the driver takes the wishes and the commands of the app in turn until both queues are empty. Only then does it decide whether the run ends for want of a window, so the order in which a handler opens and closes makes no difference.

On Wayland, the first ordinary window uses the activation token that the app was started with. The token goes out before the window shows, because a compositor may use it to choose the place.

A window that nothing can present to counts as refused. A later window whose resize or present fails ends as `Failed`, and the run goes on. The same error in the first window ends the run. A backend with one window leaves `SeveralWindows` out of its capabilities, so the wish fails in the core and never reaches it.

The timers, the messages, the tasks and the deadlines belong to the app, so one `turn` runs them once for all windows. It returns the earliest instant any window or timer needs. The tick callback runs with the frames of the first window only, so the other windows of an app that has one still sleep.

Animations of all windows share one time, which stands still while the app is not active. The driver puts together what its panes say. The app is active while one of its windows is, and it is stopped once all of them are. Each window moves its flings and animations by the times of its own frames.

What the system covers and the back action concern the window they are reported for. The text scale and the time of a long press are settings of the person, so they reach every surface, also one that opens later.

Effects and messages normally run in a frame. A covered window may draw none, so what has waited a tenth of a second for a frame runs without one. It runs at once when the first window is not shown, because that is the window its redraws are for. A window that draws no frames does not collect updates either. The frames of the others apply them to its tree now and then, without layout or paint.

When a window closes, its pane goes first, with the presenter, and then the surface with everything its code owned. The first surface is the exception. It lives as long as the app, so where the run goes on without its window it only loses the presenter. `RunUntil` decides whether the run goes on.

The windows that draw on the GPU share one device and one renderer, which hold the compiled pipelines. The last of these windows drops them. A window that this device cannot present to draws on the CPU, or fails when the options ask for the GPU, so a run never has two devices. On Wayland one data device serves all windows, and a file drag goes to the window whose surface it entered. Files that arrive after that window closed go nowhere.

On a window of the Wayland backend, the graphics driver attaches the picture and commits the surface. Everything else that belongs to the frame therefore goes out before the present: the answer to the new size, the request for the next frame callback, the viewport, the shadow of a frame that the app draws, and the opaque region. The GPU surface keeps the `wl_surface` alive through an `Arc`, and the window drops its presenter before the objects of its role, so the driver always lets go first. A surface that shows what is behind it needs an adapter that presents colors multiplied by their alpha. The renderer does not multiply them, so the copy onto the surface does.

### The shadow around a window

A window whose frame the app draws has its shadow on subsurfaces below its own surface. So the surface of the window holds the window and nothing else: its size, its damage, the places of the pointer and the anchors of popups need no offset, and `set_window_geometry` names the whole surface, because the subsurfaces would count otherwise.

The core draws the content inside of the round corners and hands out their radius and the layers of the shadow, but draws no shadow. The backend draws the shadow once, around the smallest window that has all of its corners, and cuts that picture into up to eight parts. The compositor stretches the ones between the corners. A new size therefore only moves and stretches the parts, and content that changes does not touch them. The parts are synchronized, so they change with the same commit as the window. A picture for another scale, another shadow or other corners is drawn anew, and the one before it stays until the next change, because the compositor may still read it.

The input regions of the parts reach as far as the edges of the frame do. An event on a part becomes one of the window, at a place beside it.

### The name for the desktop portal

`portal_parent` gives an app the text by which the desktop portal knows a window, so it needs no pointer. On X11 that is the number of the window. On Wayland the backend asks the compositor for a name with the protocol `xdg-foreign` each time an ordinary window shows, so that the name is there before anybody wants a dialog. The name ends with the protocol objects of the window. A popup answers with the name of the window below it.

### The surface behind a native handle

`with_window_handles` lends raw pointers, and a dialog library or a renderer uses them without a check. On Wayland the pointer names the `wl_surface` of the window, and only the feature `gpu` brings the C library that the pointer belongs to. The backend in `wayland.rs` owns each surface in an `OwnedSurface`, in `raw_handle.rs`, which stands between that pointer and freed memory:

- **One owner destroys the surface.** `OwnedSurface` sends `destroy` when the last holder of its `Arc` lets go. A lint forbids that call and `Backend::destroy_object` everywhere else in the workspace. No lint sees a `destroy` that goes through `Backend::send_request`, so nothing may send one that way.
- **The owner keeps the connection.** A connection that closes frees every surface on it.
- **The protocol objects of the window hold the `Arc` while it shows.** `with_window_handles` finds it through a `Weak` and holds it until the closure returns. A window that hides, opens again on another monitor or covers a monitor for a lock gets a new surface each time, so it lends another pointer after that and none in between.
- **The role may go first.** The protocol lets a surface outlive the object that makes it a window. A popup that goes with its parent uses this: its role ends before its presenter hears of it, and the surface waits for whoever holds the `Arc`.

In every other case the presenter goes first, then the role and then the surface. An app that uses a protocol of its own does so on a second connection, whose events never name a surface of Smudge, so its safe code cannot destroy one.

## A window from another crate

`smudge_platform::backend` holds a contract for Smudge's own backend crates, which show an app where winit does not fit. Apps have no use for it, and it can change in any release. The web build leaves it out.

- **`Setup`** gathers what `run` takes: the options, the build of the root and the configure step.
- **`ExternalWindow`** is what the driver asks things of. It takes requests, notes that the app wants a frame, and creates the presenter for a new surface.
- **`ExternalPresenter`** takes whole frames, with the devtools overlay beside them, and says what became of each. A frame the surface missed comes again after a short wait, whole and without a change of the app. A surface that is gone counts as lost.
- **`DriverHandle`** is the driver of the app. The backend hands it an `ExternalEvent` for what happens to the window, calls `turn` as in the wait above, and ends the run with `finish`.

The backend passes `DriverHandle::open` a function that ends its sleep, which any thread may call. What the other thread posted waits in the handle until the next `turn`.

The driver calls the window only while the backend is inside a method of the handle. The window notes what it was asked for, and the backend acts on it after the call returned. A frame that asks for another one is therefore safe, and the driver is never entered twice. The wish for a redraw is the one call that can come at any other time, because a signal asks as soon as something writes it. The window then has to end the sleep of an idle loop itself.

A surface can go away because nobody looks at the app. The app's timers wait until the next one, so an app in the background does nothing on its own. It still hears from its other threads, and a message can close it.

**The paused state.** A window can also stay visible while something else has the person's attention. The backend says so with `ExternalEvent::Paused`, which keeps the surface and its presenter. A paused app draws what changes. Its tick, its springs and its animated widgets ask for no frame, and the end of the pause needs no new surface. `window::activity()` tells the app all of this: `Stopped` without a surface, else `Paused` or `Active`. The app hears a change inside the call that brings it, because a stopped app may never run again. The time that animations move by stands still unless the app is active, so they go on without a jump.

**The time of a frame.** `ExternalEvent::Redraw` carries the time at which the display refreshed. The tick and the animations of that frame use it instead of the time at which the call came, which is a little later by a different amount in each frame. The tick gets no time before the last input, message or timer that the app handled, or before the end of the last frame's updates, because it would see their work with an earlier time than they did. Animations keep the even steps. Timers follow the clock. The windowing library tells no such time, so there a frame counts as the moment at which its messages and timers are done.

An event about the surface that comes while there is none changes nothing. A size or a scale that the app cannot lay out for, such as a scale of zero, counts as an empty surface, on which nothing shows until a usable size arrives.

## A surface inside a host

`smudge_platform::embed` runs the same driver without a window system. Its backend is a list of requests that the host takes. Its panes have no presenter, because the pixels come with each frame, so the host's `render_cpu` takes the place of a redraw.

`smudge_platform::kms` runs it on a bare display. Its presenter has two buffers of the graphics card and writes into the one that does not show, which it repairs from what both missed. A device has a descriptor only while the login manager says that it is active, so nothing can reach one that another session has. `tests/kms/run.py` shows an app on two virtual graphics cards and compares the pictures, the input and the console. It is no gate, so run it with the image of a kernel when you change that module.

Each pane keeps the damage of its last three shown frames. A buffer of the age N gets the damage of its last N - 1 frames beside that of the new one. A frame enters this list only once the host said that it reached the screen, and the token that `render_cpu` returned says which frame the host means. A discarded frame hands its damage to the next one.

Each of these frames also keeps its key and its moves. A buffer that is one or two frames old gets the pixels of a scroll moved, when the keys prove that it holds the frame before and that every frame since was shown. A discarded or unanswered frame is missing in that chain, and the damage is drawn instead.

`render_gpu` draws all of a frame with a `TextureRenderer` of `smudge-gpu`. The renderer draws into a texture of its own first, because it writes colors that are not multiplied by their alpha, and the copy into the host's texture multiplies them. The commands run inside error scopes, so what the device refuses becomes an error of this one frame and does not reach the handler of the host. A lost device reports nothing by itself. A buffer of a few bytes that cannot be mapped then tells of the loss.

Every entry point holds a guard that notes a panic while the call unwinds. The state of the driver may be half changed then, so no later call reads it, and only the drop runs.

## Input methods on Wayland

The windows of the Wayland backend talk to the input method through `zwp_text_input_v3`, in `wayland/text_input.rs`. Each seat has one text input, which the compositor puts on a surface. What the compositor says to it waits in the same order as the keys, so a word and the key after it cannot change places.

Before the loop sleeps, it compares the focused field with what the compositor knows. A change goes out in one commit, and without one nothing is sent. Another field turns the text input off and on again, so every answer from before counts for the old one and is dropped. The text input is also off while the panel of the devtools has the keys. The protocol ends a text at its first zero byte, so a text with such a byte is not sent.

An answer names the commit that the input method knew. The last eight commits keep the key of the field and the text they sent. A deletion applies only while the field still has exactly that state, because its bytes were counted in that text. Without the deletion, the finished text goes behind the selection instead of replacing it. Finished text applies during the whole stay of the focus. Composed text and deletions need an answer to a commit since the text input was turned on last, which happens again in the same field when its text starts or stops being sent. An answer to a commit that was never sent is dropped. When the answer names an older commit than the last one, the loop holds back the new text, the purpose and the place of the cursor until an answer names the last one, as the protocol asks. A change of the focus never waits.

When two seats write in one window, the composed text belongs to the one that composed last, and the text input of the other one starts again. What that one answers before is dropped.

## Windows from the windowing library

Windows, macOS, the BSDs and the web take their windows from winit, pinned to one beta of 0.31 in the manifest. A beta may change its interface without a new major version, so an update is always a change of the code too. For the next beta or the stable release:

- Remove the `=` from both entries of `crates/smudge-platform/Cargo.toml` and from the one in `tests/consumers/compositor` once a stable version is out.
- Read the changes since the pinned version for the event types, the drags and the popups, and check `events.rs`, `backend/winit.rs` and `backend/winit/` against them.
- Check how the loop ends. `ApplicationHandler` has no callback for that, so the app is finished after `run_app_on_demand` returned. When somebody quits an app on macOS from its menu, the process ends without that, so there the last `Destroyed` finishes the app.
- Check whether a new child window on macOS keeps the level of its parent, and whether `is_maximized` still changes the style of a window there. If not, `share_level` and `Window::is_maximized` can go.
- Measure the size of the web app, whose limit is in `.github/workflows/ci.yml`. The windows and the loop of 0.31 are trait objects, so what a page never uses of them, such as custom cursors and monitors, stays in its Wasm file. The limit went up for that, so lower it again if the next version leaves such code out.

A popup is a child window on macOS and an owned one on Windows. The library keeps it above its parent and moves it along, and the backend finds its place with `PopupPlace::place`, as on X11. A popup never takes the keyboard when it opens. The first window below it keeps it and hands the keys to the menu that opened last, and the input method writes in that window too, with the place of the text moved. The window still counts as active while its menu has the keys. On macOS the library puts each new window on the normal level, so the backend gives a popup the level of the window it belongs to, and changes it when that one changes. Nothing grabs the pointer: a press on another window of the app closes the menus that are in its way, and the lost focus tells of a press on another program. The handle of the parent goes to the library in `popup_parent`, the one place there with `unsafe`. The popup holds the window of its parent, which therefore closes last.

A drag out of the app waits in `backend/winit/drag.rs` for its preview, which the library takes only at the start. Until then, or for a quarter of a second, the pointer moves it inside of the app. After that every drag that enters a window is the one of the app, because the systems run only one at a time. Windows runs it in a loop of its own, and the library hands its events over but no redraw. When that loop fails, no event tells the end, so the next press ends the drag for the app.

The loop is woken by a proxy that carries nothing. The events for it wait in a queue behind a lock, and `proxy_wake_up` takes them out in order. `about_to_wait` does the same before every wait, so an event whose wake-up got lost does not lie there until the next one.

An event must never lead to a question that changes the window. On macOS the library answers `is_maximized` for a window without a frame or of a fixed size by giving it another style for a moment. That reports a new size, whose handler asks again. `Window::is_maximized` in `backend/winit.rs` therefore compares such a window with the free area of the monitors.

What another app drags in arrives some time after the drag entered the window. The backend asks for the files, or else for a link or a text if the app takes text, and refuses a drag without any of them. `drag_in.rs` keeps the drag until the content is there, and a drop that came first waits for it. The library has a name for files and for text but none for a link. On macOS the backend asks for the type of the system, and on Windows the library passes on no other types, so a link is a text there.

Images go through the clipboard of the library, in `image_clipboard.rs`, and only on Windows and macOS. It hands over the bytes of a PNG as they are and copies no more than the other program put there, so the limits of `smudge-image` hold before anything is decoded. Only the running loop reaches it, so copies and pastes wait for the next turn of the loop. macOS takes all bytes of a copy at once, and Windows would ask for them on the thread of the window, so a thread encodes the image right after the copy. A later copy ends that one. For a copy of another program the backend compares the count of changes that the system keeps with the one from before. On Windows that count also moves when a program takes the image the app copied last, so there it looks at the owner of the clipboard too. Text goes through arboard, because the library cannot mark a secret on Windows and reads every type there for each paste.

## The clipboard and drops on Wayland

`wayland_data_device.rs` holds the clipboard and the file drags of a connection, for the backend on Wayland and for the windowing library on the BSDs. There it holds only the clipboard, because the library runs the drags. It has an event queue of its own. A copy and a drag need the serial of a press, and the text counts only while the app has the keyboard. On Linux the backend tells it what its keyboards, pointers and touch screens hear, so each device is bound once. On the BSDs it binds them a second time, because the windowing library keeps the serials to itself.

A copy waits for the compositor inside the app's code, where the events of the windows wait too. So the app can have lost the keyboard without knowing it yet, and the compositor can have the text although the app heard no answer. Such a copy counts as failed, but its source stays until the loop has heard everything that was read before the answer.

A drag that leaves the app starts there too, with the serial of the press that is still held. Without such a press the drag stays in the app. The compositor reports the drag over the app's own windows like any other one, with an offer that has a random type of this drag. The offer with that type goes to the app as its own drag, and nothing is read from it. A drag ends for the app with `dnd_finished` or `cancelled` of its source.

The windowing library does not tell when the shared socket has news for that queue, so a thread reads the socket on the BSDs. The backend on Linux reads its socket itself, in the one place where its loop sleeps, and the thread follows only the pipes of drags. It sleeps while there are none. An event that something else reads, such as a roundtrip of the app, rings the bell of the loop.

A paste into a field reads the pipe in a thread of its own, and the text comes back as a message. The thread ends after a second without a byte, and after ten seconds in any case. The field keeps its pastes in a queue, so a slow program cannot change their order.

A copy waits until the compositor offers the app its own text back, and `Clipboard::get` until the other program closed its end of the pipe. Each takes a second at most, and the loop reads no socket in that time, so the wait reads it. The events for the windows stay in their queue until the wait is over, and keep their order. The wait reads only what is there already, because a thread of the app may be about to read the socket as well, and the library lets both read only together.

Each seat has a clipboard of its own on this route. While the app handles a press, the backend on Linux names the seat of that press, so a key pastes what the same person copied. At any other time, and on the BSDs, the seat that typed last counts.

The text that was selected last goes the same ways, through the data control protocol or through `zwp_primary_selection_v1` in `wayland_data_device/primary.rs`. The app sets it without waiting for the compositor. Whether it still has that text shows in the offer, which carries a mark of its own for each selection.

What the other program sends is not trusted. A paste ends at 64 MiB and a list of files at 1 MiB. A list has a second from the drop on, and the app goes on meanwhile. A program that ends before it sent anything pastes nothing. The program that the files come from hears that they arrived only if their window is still there, because it may delete files that it believes to have been moved.

## Fingers on Wayland

The fingers come from `wl_touch`, in `wayland/touch.rs`. The compositor numbers the fingers of each seat from zero and uses a number again, so the app gets a new number for every finger. A finger stays with the window it went down on until it is up, also when it moves over a menu that opened meanwhile. When the compositor cancels the fingers, or their screen or their seat goes, what they held ends without a tap.

The press of a finger belongs to its motions and its release, as that of a button does. A long press comes from a timer, which has no press of its own. What the app does between the events therefore belongs to the finger that went down last, as long as it is down. What it does on an event without a press, such as a motion of the mouse, has none.

The speed of a finger comes from the times that the compositor gives its events, because a slow frame lets several of them arrive at once.

Pinches and swipes on a touchpad come from `zwp_pointer_gestures_v1`, in `wayland/gestures.rs`. A pinch becomes `InputEvent::Pinch`, and what it moves on the way becomes `InputEvent::Pan`, as a swipe does. The compositor tells the scale since the start, and the app hears of the change since the last event.

A pointer is locked with `zwp_pointer_constraints_v1`, in `wayland/pointer_lock.rs`, once it is over a window that wants that. The request may never be answered, so the cursor hides and motion counts only between `locked` and `unlocked`. Motion comes from `zwp_relative_pointer_v1`, before the compositor makes it faster. There is no confinement to the window instead, because it comes from the same global, and nothing tells that only it works.

## Pens on Wayland

Pens come from `zwp_tablet_v2`, in `wayland/tablet.rs`. The compositor tells what a tool does in parts and ends them with a frame. The app hears of one move for each frame and then of the button that changed in it. If a frame changes several buttons, the parts before each of them are told first, so nothing has to be kept in a list. A press comes with the pressure and the tilt of its frame.

Each end of a pen is a tool. It gets a new number each time it comes near. When a tool leaves with something held, and when its tablet, its seat or the tool itself is gone, the window hears that the press was cancelled and that the pen left. A compositor that sends the releases before it says that the pen leaves ends the press as usual.

The press of a pen has a serial like that of a button. The protocol for dragging content out was made for the mouse and for fingers, though, and a compositor may ignore a serial that it does not expect, without a word. So the app goes on with a drag of a pen and hands it over at the first sign that the compositor runs it. Such a sign is a drag over one of its windows, an action for its source, or the pen being taken away.

The objects of the buttons beside a tablet are destroyed. A pad waits until the compositor has named all its parts, because an object that is gone could not take the names of the others.

## Windows on X11

The backend for X11 is in `x11.rs` and the files in `x11/`. One connection in plain Rust carries all windows, and one thread sleeps until that connection or a service has news. An event only changes what a window's `Shown` holds. The loop looks at that afterwards, so no code of the app runs while an event is read.

**Presenting.** The window keeps its last frame and sends the damage of the next one. The pixels go through shared memory where the server is on the same machine and has MIT-SHM 1.2, and in the requests themselves otherwise, in strips that fit the longest request. While the server still reads the memory, the next frame waits. What another window covered and uncovered is sent again without a frame. Present tells when the next frame is due, and a clock does where the server has no Present. A visual with other masks, another byte order or 16 bits gets converted pixels.

**Input.** Everything comes from XInput 2.2, which the backend needs. The devices are asked for when the first pointer enters a window, and the keymap when the first key goes down, so an app that nobody touches reads neither. X11 has no lock for the pointer. The backend grabs it, confines it to the window, puts it back into the middle and takes the motion of the mouse itself.

**The window manager.** Before a window shows, properties say what it is and how it starts, and requests to the root window change that later. What the app asks for counts only once the property of the window says so. `_NET_SUPPORTED` decides what `commands::supports` tells, and the app hears when another window manager takes over. Some window managers empty the states of a window as they take it, so the backend asks for them once more after the window shows. The app hides a window by giving it up, and it opens a new one when it shows the window again, at the same place.

**Scales.** The settings of the desktop count first, then the resolution for text in the resources of the server, and otherwise the size of each monitor. A window that moves to a monitor of another scale keeps its logical size. It grows towards its far corner, which can bring most of it back to the monitor that it left, so only a move changes the scale and a new size does not.

**Copies and drags.** A window that nobody sees owns what the app copies and drags and receives what it pastes, so an app without an open window keeps its copy. It opens with the first copy, paste or drag. Content over 256 KiB goes in parts, and the next part waits until the other program took the last one. A paste ends after one second of silence, after ten seconds, or beyond 64 MiB. When the app ends, the program that keeps the clipboard gets a short time to take the copy, unless it is a secret. During a drag out of the app the backend grabs the pointer and looks for the window below it itself. A drag over the app's own windows sends no message to the server.

**Popups.** No window manager handles a popup. The backend puts it beside its parent with the rules of `PopupPlace::place` and moves it along with the parent. While a menu is open, the backend grabs the pointer, so a press on another program closes the menu and reaches nothing else of the app. The keyboard stays with the window that has it, and the run loop hands its keys to the menu that opened last. A popup and a transparent window let the desktop through only while a program puts the windows together, which the owner of `_NET_WM_CM_S0` tells for the first screen. Without one a popup has no shadow, and its rounded corners are filled.

**Surfaces of a desktop shell.** `layer.rs` works out where such a surface sits, and does so again when the monitors, the scale or `_NET_WORKAREA` change. The window manager gets it as a dock or a desktop with a strut, and none hears of an overlay. An app that changes the layer gets a new window for the same content, because few window managers follow the type of a window that shows. One place decides who has the keyboard of its own: the surface that a menu hangs off, or the highest one that asks for it. It is grabbed once the window has been on the screen and after another program has let go of it.

**The GPU renderer.** A graphics driver wants a connection of the C library `libxcb`, which the backend does without. The first window that the GPU draws therefore opens one that all windows share, in `lent.rs`, and each such window one more, because the type that knows its handle wants to own a connection. Nothing reads events there. Without the library the app draws on the CPU, or fails when it asked for the GPU. The driver keeps no pixels that the backend can send again, so what the server lost needs a new frame.

**Assistive technology.** `reader.rs` holds what a screen reader sees of a window, for this backend and the one for Wayland, and hands it to [the message bus](#the-message-bus). On X11 it also tells where the window is on the desktop.

**Input methods.** The backend talks to the input method that `XMODIFIERS` names, over the protocol XIM. `xim.rs` reads and writes the messages, and `ime.rs` decides what to say. The search starts with the first text field that has the keyboard, and again when the root window tells of a new input method. Keys go to the input method first, which hands back those it has no use for. Nothing waits for it: keys type by themselves until it has introduced itself, and up to 64 of them wait while it makes a context for a field. A field that gets the focus gets a new context, so late text for the field before it is dropped. A window that only loses the keyboard keeps its context, because many input methods remember there which language was chosen. A password field has none. The input method never learns the text around the cursor, since hardly any asks for it here.

**Handles for dialogs.** In a build without the feature `gpu` no other library can use the connection of the backend. `NumberedWindow`, in `raw_handle.rs`, then lends the number of the window and that of its screen, which is all that a dialog library needs to name a parent. With the feature, the handles come from `lent.rs` and have the connection of the C library too.

Properties and messages can come from any program. Every read has a limit, numbers are cut to what the protocol can hold, and what makes no sense is ignored.

## The message bus

On Linux and the BSDs the desktop's colors, its reduced-motion setting, notifications, file dialogs and, on Linux, screen readers come over D-Bus. `bus.rs` speaks it itself, on one thread with the name `smudge-bus`. The thread starts with the first service that needs it, and sleeps in one call of `poll` until a bus or the app has news. It ends when nothing needs it any more, and also without a session bus, where the app goes on without one. The first window waits only for the thread to say that there are no colors.

`bus/connection.rs` lets the user in at the socket and never blocks afterwards. What the socket does not take yet waits in memory, and a bus that takes nothing while more than two of the longest messages wait counts as gone. `bus/wire.rs` reads and writes the messages. Nothing that arrives is trusted: every length is held against what is there before anything uses it, types nest only 64 deep, and a message that makes no sense ends the connection. The fuzz targets `bus_message`, `portal_settings` and `portal_response` read whatever comes.

`bus/notices.rs` serves the notifications and `bus/dialogs.rs` the file dialogs. The thread knows both only through a trait, and a wish of the app brings the way to make them, so an app that uses neither does not contain their code.

The portal answers the call for a dialog with the path of an object, and sends the answer of the person from that object later, straight to the app. A signal that is sent straight to a connection passes without any match rule, so every program on the bus can send one. The thread therefore asks the bus who the portal is before the first call. It takes an answer only from the connection that took the request, and keeps one that overtakes the return of its call only when it is from the portal. When the portal leaves the bus, every dialog it showed ends.

The thread keeps a second connection, to the bus of assistive technology, only while the desktop says that accessibility is on. `bus/reader.rs` decides that, `bus/atspi.rs` knows the names, types and paths of the protocol AT-SPI, and the crate `accesskit_atspi_common` turns the tree of a window into its terms.

```text
 UI thread                                   smudge-bus
 ---------                                   ----------
                                             accessibility is on
 the whole tree of the window    <--------   somebody reads
 an update, held against the tree
   what changed, in order        -------->   signals
                                             a question from a reader
                                             the answer, from the tree
 the action runs in the app      <--------   an action from a reader
```

The UI thread compares an update with the tree before it, so the events keep the order in which things happened. The bus thread answers a question from the tree that was shown last and waits for no code of the app, so a busy app can still be read. An action travels to the UI thread like any other message.

`bus/notices.rs` posts the notifications of the app. The server names each one by a number that only its answer tells, so what the app wants in the meantime waits, and only the last of it counts. The thread stays while one shows, because a click can still come. When the server starts again, the numbers belong to others and are forgotten.

When the registry of the desktop starts again, the app introduces itself once more. A panic in the crate ends only accessibility: the app says so once on its standard error and goes on without it until it starts again, because the locks of the crate panic on every later use. An app that is built with `panic = "abort"` ends with any panic, and with this one too. When a bus ends, the windows forget their readers, and an app whose accessibility is turned on later hands its tree over then.

`src/reader_tests.rs` runs apps on a private bus. It records what the `form` and `editor` examples read as, and holds the answers and signals of four examples against those of the adapter that AccessKit has for Linux. The BSDs use that adapter in the app as well.

## The Android window

`smudge-android` provides the window on Android through that contract. The Java side has these parts. `SmudgeActivity` loads the app's library and forwards the lifecycle. `SmudgeView` covers the whole window, draws and keeps the time. `Replay` turns a picture into calls on a `Canvas`, `Motion` hands the events of touch, pens and mice over, `Services` reaches the clipboard and other apps, `Handlers` runs the Java code that the app calls, and `Native` declares the native methods.

**One thread runs the app.** The app, the driver, the encoder and the Java code that the app calls run on Android's UI thread. Smudge starts two others, which only carry what the app prints to Android's log. Android's render thread turns the recorded canvas into pixels.

**Only Java calls Rust.** A native method does its work, writes what the app wants from Android into a header, and returns. Java then reads the header and carries it out. It asks the choreographer for a frame or takes that back, sets one delayed message for the next deadline, or finishes the activity. No native method ever calls Java, so no call can find the driver busy with another one.

```text
 Android               SmudgeView                 Rust                   app
      │                   │                          │                     │
      │                   │                          │◄── a timer writes ──│
      │                   │◄── returns "a frame" ────│                     │
      │◄─ frame callback ─│                          │                     │
      │── doFrame ───────►│                          │                     │
      │                   │── frame(view, time) ────►│── frame() ─────────►│
      │                   │                          │◄── list and damage ─│
      │                   │                          │ encodes two streams │
      │                   │◄── returns "a picture" ──│                     │
      │                   │ copies the streams       │                     │
      │◄─── invalidate ───│                          │                     │
      │── onDraw ────────►│                          │                     │
      │◄─ canvas calls ───│                          │                     │
```

The two streams hold integers and floats in memory that Rust owns, reuses and lets grow. They are cells that Rust only writes through shared references, because Java keeps a pointer to them between two calls. Java copies the picture, so it can draw the same one again whenever Android asks. A frame without damage copies nothing and draws nothing. When the view got a new size or density, or shows for the first time, `onDraw` runs a frame first, so a rotation never shows the picture of the old size.

**Pacing.** The choreographer calls a view back at the next refresh only when it is asked in time. A frame that asked at its end would lose a refresh whenever it takes long. When the last frame asked for another one, `doFrame` therefore asks before it calls Rust, and takes that back when Rust's answer does not ask. The first of such frames also asks for the display's fastest mode at this resolution, and a message two seconds after the last one gives the choice back to Android. Values from another thread can bring a frame at every refresh although none of them asks for the next, so ten frames in a row ask for that mode as well. The view names a mode only when Android lists its rate as one that the display changes to without a flicker. Java's clock and Rust's are compared once, when the library is loaded, so the steps between the frames are exactly those between the refreshes. A refresh that seems to lie ahead shows that the thread was held up during that comparison, and corrects it. An idle view has no callback and no message.

**The keyboard.** One native call hands over what the bars, the camera and the keyboard cover. Android first tells where the keyboard will end up and then moves it, so the view marks that first value as ahead, and Rust keeps the keyboard's part of it back. The positions during the movement arrive after the frames of the same refresh ran. The view therefore draws once more in that refresh, because the content would trail the keyboard by one frame otherwise. Android 10 tells no movement, and its insets have one bottom edge for the bar and the keyboard, of which the part beyond the bar is the keyboard.

**The back action.** Every answer says whether something in the app takes the back action. The activity registers a callback with Android when that begins and removes it in the same turn when it ends, because Android plays its own animation only while no callback is registered. Up to Android 12 there is no callback, and the activity looks at the last answer when Android calls it. What the app does not take always runs the platform's own method, so Smudge never decides between closing the app and sending it to the background.

**The size of text.** The view asks Android what twelve sizes from 8 to 96 become, at the start and after every change of the configuration, and the core draws lines between them. One factor would be wrong since Android 14, where large text grows less than small text.

**The look of apps.** The view reads the dark theme, the animations, the contrast and the accent in one go and hands them over in one native call. It does so before it creates the app, and the host reports it before the root is built, so a builder that reads the color scheme once gets the right one. It does so again at a change of the configuration, when the activity comes to the front, and when the scale of the animations or the contrast changes, for which it watches both. Only the view that shows the app reads them, because another window can be on another display. The host reports to the app only what differs from before, through the same functions as the desktop, so a choice of the app counts more. Android changes the dark theme and the colors of the wallpaper without a new activity, because the manifest names both among the changes that the activity takes itself.

Each picture says for each of the two bars whether it is light there, and the activity gives the bar dark or light icons after it. The host reads that from the whole display list, not from what changed: it blends every plain rectangle that covers the bar over the clear color, with the groups it is in, and leaves out what scrolls. A shade close to the one where black and white show equally well keeps the icons of the picture before, so a fade changes them once. Until the first picture comes, the theme of the window decides. `cargo smudge android build` writes that theme, once for light and once for dark, with the color that the app names. Android keeps the background of a window when the theme changes under it, so the activity sets it again.

**Services.** The app asks for its clipboard in the middle of a handler, where Rust cannot ask Java. A paste therefore starts in Java, which reads the clipboard and passes the text with the call, and the app finds it there while it handles the paste. The driver tells the window when the input is handled, before it does anything else, and the text is gone then. A cut runs twice, because the text may go only when the clipboard has it: the first run hands the text to Java, and after a write that worked Java sends the cut again. Whether there is text comes from the clip's description, which Java passes on when it or the focus changes. What the app copies and the links it opens wait in Rust. The header says that something waits, and Java fetches one after the other, each with its text in a buffer of its own. Java answers a link with another call. What the app asks for during that call is fetched by the same loop, which pauses after a while so that the thread gets to other work. A copy needs no view, only the context of the application. A screen that stays on is a bit of the header, which Java sets on its own view. Android combines it with what other parts of the window ask for.

**Files.** The functions for files stand on the same bridge as the handlers of an app. What goes out is first copied into a folder that Android neither empties nor backs up, on a thread of Rust, under the number of the request. Only what is shared goes on into the cache. Android gives that number back with the person's answer, also to an activity in a new process. The copy alone then tells Java that this is a save and what to write, so the save needs neither the app nor its library. Before Java touches the document, it writes a journal beside the copy, which says how far the save is: chosen, writing or written. A process that ends in the middle leaves both, and the next one goes on from there. It writes the copy again when nothing has touched the document or it holds nothing but the beginning of the copy, and leaves it alone when it holds anything else. Before the first write, another size or date than the journal has is enough to leave it alone, unless the document is empty. A document that cannot be reached keeps the copy and the journal for a day. After that, the next start still finishes what was being written, but begins no save that had only been chosen. Each document has one writer at a time, and of two interrupted saves to it the newer one counts. Saves to different documents go on side by side, so an app that does not answer holds up only its own. No document is ever deleted, because its size and date do not prove who made it. The provider for shared copies looks for the name of an address among the files that are there and never makes a path of it.

**Calls to Java code of the app.** A call waits in Rust as one record of bytes, and the header says so. Java fetches the records after the native call has returned, one after the other, and runs the handlers, so a handler never meets a borrowed driver. Two ways lead back.

```text
 any thread            UI thread, Java             UI thread, Rust           thread of the app
      │                      │                            │                         │
      │                      │◄── returns "a call" ───────│                         │
      │                      │── bridge() ───────────────►│                         │
      │                      │ onCall                     │                         │
      │── ok, event ────────►│ one queue                  │                         │
      │                      │── replied, event ─────────►│ in the scope that asked │
      │                      │                            │                         │
      │── publish ──────────────────────────────────────────── a full one drops ───►│ recv
```

Replies and events go through one queue on the UI thread. It keeps their order, and it runs as a message of its own, so an answer inside `onCall` waits until that call is over. Rust runs the closure in the scope that asked, which it remembers without keeping it alive. What a handler publishes takes the other way. That native method is the only one that runs on any thread. It puts a copy into a table of the process that a lock guards, and touches neither the app nor its wake. The end of a receiver, its queue and its losses share one lock, so each message is received, or counted as lost at its place.

Java decides when a call is over. It has the numbers of the calls without an answer, and whoever takes a number out gives the one answer. A handler does that on any thread. When the activity goes, Java takes out the rest and sends `Cancelled` through the same queue, so an answer that came before stays the answer. Rust takes the closure out of its table with the answer, or when the scope that asked is gone.

An app that ends with its activity hears the answers that wait, ends its receivers, and cleans up. Java carries out the calls from that before it takes the activity from the handlers. A handler has a number that no later app of the process gives again, so a bridge or a sender from before reaches nothing.

The handlers belong to the activity of the view that shows the app, and hear of a pause inside the activity's own callback.

**Views of Android** are children of `SmudgeView`, each in a frame of its own, and stay in step with the app because one frame moves both. Every picture says where each view is, in whole pixels, and has a command at the point of the drawing order where the view belongs. When a picture arrives, Java moves the views in the same turn and asks Android to draw. `onDraw` then replays the picture and draws each view where its command comes, so the row and its view are recorded into one frame and reach the screen together. No layout runs for a view that only moves. The encoder rounds each edge of a view to the nearest pixel, while the app can draw a row on parts of a pixel, so a view is up to about half a pixel from the exact edge of its row and never further. What a view shows on a surface of its own, as a `SurfaceView` does, is placed by Android's compositor and not by this frame, so it can be late.

**Permissions** use that way too, with a handler that Smudge brings. Java only says what Android knows at the moment, and Rust decides what that means and which request comes next. A request looks first, because most need no dialog, and only the first one of the queue is with Android. Its number comes back with the answer, so an answer that comes twice or late reaches nobody.

The first request of the queue always ends, because otherwise no other one could go on. It ends with Android's answer, with a call that fails, or with the activity that asked. Android gives the answer to the next activity when it makes that one anew. The old activity therefore leaves the code of the request in its saved state, and the new one takes the request over. An activity without that code ends it, and so does the old one when another window shows the app by then. `SmudgeActivity` tells all this itself, because its bridge may already belong to another window.

Android answers a refusal without a dialog as it answers one that was dismissed, and the activity pauses and loses the focus in both cases. Its advice to explain the request tells most of the rest. It comes with a first no and goes with the last one. Where it stays away, only the time remains, and no person reads a dialog and leaves it in 0.4 seconds.

**Notifications.** Rust only says what to post and when. Java keeps each schedule in the app's private storage, with the last day that is settled. It sets one alarm for the next time of all schedules. The alarm starts a receiver, which posts what is due, settles the day and sets the next alarm, all without the native library. The same receiver hears of a restart, an update of the app and a change of the clock or the time zone, and the manifest turns it on only while there is a schedule. `Daily.java` holds the calendar and uses nothing of Android, so a test runs it on the computer through whole years.

A tap sends the activity an intent whose action is Smudge's own and whose identifier is the id. The activity reads nothing else of it, because other apps can open the activity too. The list of recent apps opens an app with its last intent again, and such an intent counts as no tap.

**The last pixels.** The layout ends at a whole logical pixel, which can be up to half of one before the edge of the surface. At a density of 2.625 that leaves a strip of one physical pixel on many phones. The encoder moves every edge that lies at the end of the layout to the end of the surface, so a background covers the strip.

**Memory.** When Android asks an app to free memory because it is hidden, which can come before the activity stops, both sides drop the picture, the memory of the streams, and every page, image, path and part, and the first frame back makes them anew.

**Another thread** wakes the app through a pair of sockets, whose one end the UI thread's message queue watches. A signal that other native code writes between two calls takes the same way.

**The app outlives its activity.** Android can destroy an activity and create the next one at any time, and it may destroy the old one last. Each view therefore has a number, and a call with any but the highest one changes nothing. The surface exists while the activity is started and its view has a size. People can also open the app twice, in two activities of one process. The app shows in the one that Android calls the top one, which takes it over with a new number. One that Android creates or starts beside it does not, because Android can make all of them anew at once and in any order. When the activity that shows the app leaves the screen, another one that is still there takes over. Every view keeps its own copy of the last picture that was encoded for it, so it never draws one of another size. The last activity that finishes ends the app before the next one can open, and that one runs `main` again. Android also replaces an activity whose app handles every change of the configuration itself, for example shortly after the phone started, when the system's own resources change.

The module `wire` of the crate describes the methods, the header, every command of the streams and the bitmaps.

## Text on Android

Android 10 and 11 cannot draw a glyph at a given position, and the glyphs of later versions lie up to a quarter of a pixel elsewhere. Smudge therefore brings its own. Text has the same pixels as on the desktop, because the code that draws it there makes the glyphs and rounds their positions here too. `smudge-cpu` shares both through its module `glyphs`.

A glyph is rasterized once and copied into a page, a bitmap of 512 by 512 pixels that Android keeps on the GPU. A page holds either coverage, which the paint tints, or the colors of emoji. Text is then drawn by calls that draw a textured rectangle for each glyph, pixel by pixel. A glyph with a side of more than 256 pixels gets a bitmap of its own, and one that lies outside its clip gets no place at all.

**Strips.** A new glyph first goes into a strip, a low bitmap that is 512 pixels wide and holds a line or a few lines of glyphs. A frame with one new glyph therefore sends some 30 KiB and not a whole page. Once the full strips together fill a page, the next picture brings them as one, so that text draws from few bitmaps.

**One call for many runs.** The glyphs of a run wait until something draws over them or a clip or a group begins or ends. They are then sorted by bitmap and color, so a screen of text needs about one call for each page it uses.

**The limit.** All pages together take at most 8 MiB. A page of coverage takes 0.25 MiB and a page of colors 1 MiB. When a new page would pass the limit, the page that was unused for the longest time goes, and its glyphs are rasterized again when text needs them. While a picture is made, a page that the last one drew from stays, because the rest of the picture can still need it. When the picture is complete, the pages it did not use go until the others are within the limit. A picture that shows more than the limit holds is still whole. If the pages of a picture pass the limit although its glyphs take at most half of it, the next picture packs glyphs from the pages it uses least into new ones.

**A page only ever gets more glyphs.** Android's render thread may still draw the frame before, so nothing changes a pixel that a picture reads. A page that goes is not cleared for others. Java makes a new bitmap in its place, and the old one lives until nothing draws it.

**What a frame sends.** The bitmaps that are new or got more glyphs travel with the picture that needs them first. Java copies their pixels before any other call, and Rust keeps only the strips that are not part of a page yet. A picture with the same text as the one before sends none, with one exception. The first one after a change can bring the pages that full strips became, one for each page that they fill, and the ones into which glyphs were packed to stay within the limit. Doing so earlier would put that work into the frame that already brings the new glyphs. Every picture after it sends none, also when something beside the text changes, such as a caret that blinks.

The pages belong to the window and not to its surface, so an app that returns to the front has its glyphs already, unless Android asked it to free memory in between. After that, and in a view that takes the app over, there is no page yet, and the first picture brings the ones it draws from.

## Shadows, images and paths on Android

The canvas draws fills, borders and clips itself. The other operations need something that outlives a frame, which Rust numbers and Java keeps. A picture says which of these are new and which go, after its commands, and Java applies that before it draws. A frame that brings nothing new creates no Java object.

**Shadows** come from the CPU renderer's own mask, through the module `shadows` of `smudge-cpu`. A mask is one quarter of a shadow, measured in blurs and not in pixels, so shadows of many sizes share it. It is drawn in nine parts, with mirrored corners and a stretched middle. A shadow with a very large radius and a tiny blur would need a huge mask to keep its edge, so it gets one with exactly the pixels that show.

**Images** become one Android bitmap each, whatever size they are drawn at. The canvas scales and filters them. Java keeps a shader for each bitmap in each size under a number that Rust gives out, so images that scroll need no new objects. An image with a side of more than 4096 pixels is made smaller first. An image with a tint is sent as its coverage alone, and the paint brings the color. Android 10 adds a translucent tint as if its color were opaque, so such an image draws opaque into a small layer that has the opacity instead.

**The limit.** Images and shadow masks are copies of what the app or a short calculation can bring again. Together they take at most three times what the last picture drew, but may always take 4 MiB and never more than 64 MiB. Beyond that, the ones that were unused for the longest time go. Nothing that the current picture draws goes, so a picture that shows more than the limit holds is still whole. An image that the app dropped goes with the next picture, however much room is left.

**Paths** are kept by content, counted from their first point. A path that only moves, scales, or changes its color or line width is the same path, and so is an equal one in another row. Java makes it once. A gradient counts from the first point of the path that it paints and shares the numbers of the paths, so a shape that moves with its gradient sends neither again. The cache holds the paths and the gradients of the last picture and no others. A rectangle with a gradient is such a path. A border and a text with one are drawn in black into a layer, and a path then replaces what the layer holds by the gradient.

**Blurred lines** are images too. The module `glows` of `smudge-cpu` draws the line with four pixels for each deviation of its blur, blurs that, and keeps the mask while the path, its width and its blur stay the same. The CPU renderer and the GPU renderer stretch the same masks, so a glow looks the same everywhere. A blurred line with a gradient is a second image, which takes its colors from the gradient and its alpha from that mask. Android's own blur would need the outline of a new path as a mask in full size, which it fills on the CPU.

**Clips.** The canvas clips each shape by itself. On a pixel that a clip covers in part, a shape below would shine through an opaque one above it. The encoder therefore looks for shapes that overlap on such an edge, and gives only these clips a layer, which draws the shapes together and clips the result.

Android 10 clips without soft edges, so a pixel at the edge of a rounded clip would show as a whole or not at all. Java finds out once, by clipping a bitmap of one pixel. Where clips are hard, every clip with a soft edge becomes a layer, and its outside is erased from the layer at the end. Clips at whole pixels need none of this.

**Scrolling** moves content by whole physical pixels, as text always does, so an icon and its label keep their distance.

An operation that the encoder does not know draws nothing. The log says so once.

**Parts that stay the same.** The display list names the parts of the picture that draw the same as in the list before, as [the frame](frame.md) describes. The first picture that shows such a part brings its commands under a number, measured from a corner of its own. Java records them once into a `RenderNode`, and each later picture only says where that node goes. A list that scrolls therefore sends the new row and one short command for each of the others, and Android's render thread gets the operations of the new row alone.

A part is drawn anew when its version, its size, the scale or the size of the surface changes. It is also drawn anew when it moves by less than a whole pixel, when it reaches the end of the layout, where edges move to the end of the surface, or when a bitmap goes that it draws from. A part does not keep a bitmap from going. Without showing, it stays for eight pictures, so a list that turns back finds its last rows. A part with a path goes at once, since paths live as long as the picture that draws them.

Some parts are drawn like everything else, because keeping them would gain nothing or be wrong: a part with fewer than four paint operations, such as a row of text, a part more than twice as wide or as high as the surface, whose glyphs would all be made at once, and a shadow that is only right for the pixels that show. Rows of text take the render thread longer to place on a phone than to draw. When the glyphs of a picture do not fit into the limit of the pages, no part is kept until they do.

## The end of a run

A run ends when the first window closes, unless `RunUntil` says otherwise, when the app calls `window::quit`, or when an error stops it. A broken connection to the window system is such an error. The driver then sends no more requests. It drops the app, whose cleanup runs once, and only then returns the error from `run`.

## Testing with a real window system

Most tests run on the window system in memory. The checks in `crates/smudge-platform/tests/servers.rs` open windows on a real compositor, which draws to two outputs that exist in memory only. The compositor, a message bus and each app under test start with an empty environment, with no open descriptor but the standard three and with a private directory for their sockets, so they reach nothing of the session they run in, and nothing shows on the screen. The compositor and the bus also get a `/tmp` of their own from `bwrap`, of the package `bubblewrap`, because the compositor opens the socket of an X server there. The checks give the compositor a virtual keyboard and pointer, because it has neither without a screen.

The compositor is labwc 0.20.3, whose files a script unpacks from a pinned container image with docker or podman:

```sh
export SMUDGE_LABWC=$(crates/smudge-platform/tests/support/labwc.sh target/labwc)
SMUDGE_REQUIRE_SERVERS=1 cargo test -p smudge-platform --all-features --test servers
```

A second compositor, mutter 51.2, runs the checks in `support/mutter.rs`. It shares no code with labwc, leaves the frame of a window to the app, and gives the seat a keyboard only after the first key. Those checks open windows with their usual frame, and move, maximize and close them by it. Another script unpacks it:

```sh
export SMUDGE_MUTTER=$(crates/smudge-platform/tests/support/mutter.sh target/mutter)
```

It has no protocol for a program that plays an input device, so the checks move its pointer and press its keys over its message bus.

The checks in `AGAIN_ON_X11` run a second time on the X server beside the compositor, and their names begin with `x11`. `WITHOUT_WINDOWS` lists those that open no window. What needs no window manager, or plays it, runs on a second X server inside the compositor, in `support/x11.rs` and `support/x11_windows.rs`. What the keys and the mouse say in a window is compared with recorded lines, in the text files beside the checks.

A build for one window system runs the checks of that system alone, and the ones of the other are left out:

```sh
SMUDGE_REQUIRE_SERVERS=1 cargo test -p smudge-platform --no-default-features --features wayland --test servers
SMUDGE_REQUIRE_SERVERS=1 cargo test -p smudge-platform --no-default-features --features x11 --test servers
```

Checks of a screen reader need `a11y` beside it, and the ones of the GPU renderer need `gpu`.

### On Windows and macOS

`tests/consumers/desktop-windows` checks the windows on a real desktop. The job for it in `.github/workflows/ci.yml` runs it on both systems for every change:

```sh
cp Cargo.lock tests/consumers/desktop-windows/
cargo run --manifest-path tests/consumers/desktop-windows/Cargo.toml -- target/desktop-windows
```

It moves the pointer, types and replaces the clipboard, and expects a screen without scaling. So run it only on a machine that nobody works at, such as a virtual one. It starts one app for each of its 21 checks, does what a person would do, and compares pictures of the screen and what the app printed with what should be there. A check that fails leaves a picture and a text in the folder that the command names, and CI keeps them.

The checks are in `CHECKS` of `checks.rs`:

- A window opens, draws, takes a new size, is maximized and comes back, hides and shows again.
- A window at rest costs nearly no processor time.
- A press and typed text arrive, and text and a picture go through the clipboard both ways.
- A PNG that lies about its size and a picture without a PNG paste nothing.
- A second window opens and closes, and closing the first one ends the app.
- A transparent window shows what is behind it.
- Menus leave their window, take the keys, and close with their window.
- A drag reaches another app and another window of the same app.
- A text of another app drops into a field at the pointer, one undo takes it back, and an app that takes no text refuses it.

The checks without a window manager start an Xwayland of their own. `SMUDGE_X_SERVER` names another server with its arguments, such as `Xvfb -screen 0 800x600x16`. A CI job runs them on Xvfb, with shared memory, without it, and with 16 bits per pixel.

The GPU checks of the Wayland backend compare its pictures with those of the CPU renderer. They draw with a Vulkan driver that runs on the processor and presents through shared memory, lavapipe or the SwiftShader that Chromium installs, because the compositor of the checks reads the pixels back. Without such a driver they say so and pass. The ones for X11 in `support/x11_gpu.rs` use the same driver.

One compositor has to offer everything the checks name. The two that were compared, each with two outputs in memory, advertise:

| Global | Needed | labwc 0.20.3 | Sway 1.12 |
| --- | --- | --- | --- |
| `xdg_wm_base` | 6 | 6 | **5** |
| `wp_presentation` | 1 | 2 | 2 |
| `wp_fractional_scale_manager_v1` | 1 | 1 | 1 |
| `zxdg_decoration_manager_v1` | 1 | 1 | 1 |
| `zwp_text_input_manager_v3` | 1 | 1 | 1 |
| `xdg_activation_v1` | 1 | 1 | 1 |
| `zxdg_exporter_v2` | 1 | 1 | 1 |
| `wp_cursor_shape_manager_v1` | 1 | 1 | 2 |
| `zwp_virtual_keyboard_manager_v1` | 1 | 1 | 1 |
| `zwlr_virtual_pointer_manager_v1` | 1 | 2 | 2 |
| `zwlr_layer_shell_v1` | 4 | 4 | 5 |
| `ext_session_lock_manager_v1` | 1 | 1 | 1 |
| `zwlr_foreign_toplevel_manager_v1` | 1 | 3 | 3 |
| `wl_output` | two | two, 4 | two, 4 |
| `wl_seat` | a pointer and a keyboard | 9 | 9 |

labwc is the one, because Sway stops at version 5 of `xdg_wm_base`.

Without `SMUDGE_LABWC` the checks look for `labwc` on the `PATH`, and without `SMUDGE_MUTTER` for `mutter`. A check whose compositor or `bwrap` is missing, or whose compositor offers too little, is skipped with the reason. With `SMUDGE_REQUIRE_SERVERS` set to `1`, as in CI, it fails instead, and so does another version of the compositor.
