# On Android

<p class="lead"><code>cargo smudge android build</code> packs an app into an APK with the tools of the Android SDK. There is no Gradle project, no Java file and no manifest to keep.</p>

Android support is not finished. An app opens, draws, and keeps its state while the phone turns or another app is in front. This does not work yet:

- The keyboard, the wheel of a mouse and the clipboard do not reach the app.
- The system's dark mode, its reduced motion setting and screen readers have no effect.
- There are no app bundles for Google Play, no icons and no permissions.

Drawing looks as it does on the desktop, apart from a few edges. [Known limits](/reference/limits#drawing) lists them.

## What you need

| Tool | Version | Found through |
|---|---|---|
| Android SDK platform | 36 | `ANDROID_HOME`, or the place Android Studio installs the SDK to |
| Android SDK build tools | 35 or later, tested with 36.1.0 | the same SDK, the newest one installed |
| Android NDK | tested with 28.2.13676358 | `ANDROID_NDK_HOME`, or the newest one in the SDK |
| JDK | 17 or later, tested with 21 and 25 | `JAVA_HOME`, or the `javac` on the `PATH` |

Install the first three with the SDK's own manager, and the Rust targets with rustup:

```sh
sdkmanager "platforms;android-36" "build-tools;36.1.0" "ndk;28.2.13676358"
rustup target add aarch64-linux-android x86_64-linux-android
```

The command downloads none of them. When one is missing, it names it and says how to install it. It is tested on Linux.

## Set up the app

Android loads an app as a library, while a desktop starts a binary. Keep the app in `src/lib.rs` and let both use its `main`:

```rust
use smudge::prelude::*;

smudge::android_main!(main);

pub fn main() -> Result<(), PlatformError> {
    run_view(
        WindowOptions::new("My app", Size::new(320.0, 160.0)),
        (),
        |_| label("Hello").into_any(),
    )
}
```

`android_main!` lets Android find that function, and does nothing on other systems. The function takes no arguments and returns a `Result`. On Android, `run_view` and the other `run` functions hand the app over to the activity and return at once, so what follows them in `main` runs before the first frame.

The options for the window's size, position and decorations have no effect on Android, where the app fills the screen. The app has [one window](/guide/rendering#opening-more-windows). When the app closes its window, the activity finishes.

The binary in `src/main.rs` only calls it, by the name of the package with underscores:

```rust
fn main() -> Result<(), smudge::prelude::PlatformError> {
    my_app::main()
}
```

`Cargo.toml` needs no `[lib]` section and no `crate-type`, because the command asks cargo for the kind of library Android loads. It needs one table, which says what the app is called:

```toml
[package.metadata.smudge.android]
id = "com.example.myapp"
label = "My app"
```

| Key | Meaning | Default |
|---|---|---|
| `id` | The application id, which names the app on a device and in a store. Two or more parts with a dot between them, of letters, digits and underscores, each starting with a letter. It cannot change once people have the app. | required |
| `label` | The name people see. Any text. | the package's name |
| `version` | The version people see. | the package's version |
| `version-code` | A whole number that grows with every version you publish. | `1` |

### Fonts

The app brings Smudge's own fonts by default, which have no emoji and cover few scripts. The phone has fonts for many more. Let the app use those instead, and the APK gets smaller too:

```toml
[dependencies]
smudge = { version = "0.6", default-features = false, features = ["window", "a11y", "system-fonts"] }
```

Emoji then draw in color, with the emoji font that Android itself uses, also after Android has updated it.

## Build an app

```sh
cargo smudge android build
```

This writes `target/android/debug/my-app.apk` for `arm64-v8a`, the architecture of phones. Install it with `adb install -r`. When a step fails, the command shows the message of the tool that failed, and the APK of the last good build stays as it was.

| Option | Effect |
|---|---|
| `-p NAME` | Builds the package `NAME` of the workspace, instead of the one of the current directory. |
| `--release` | Builds with the release profile, into `target/android/release`. A debug build can be debugged on the device, and a release build cannot. |
| `--target ABI` | Builds for `arm64-v8a` or `x86_64`, the architecture of most emulators. Give it twice for an APK that holds both. |

The APK runs on Android 10 and later. The library in it carries no symbols. The one cargo built keeps them, below `target/android/build`. Both are aligned for devices with 16 KB memory pages. Every app has a build folder of its own there, so two apps in one workspace compile their dependencies once each.

The APK holds only the app's own library. When that needs another one that Android does not have, the build stops and names it. The usual one is `libc++_shared.so`, which C++ code brings in. Link it into the app instead. Set `CXXSTDLIB=c++_static` for the build, which crates that use `cc` follow, and link its second part from the app's build script with `println!("cargo:rustc-link-lib=c++abi");`.

A small release build wants link-time optimization, which the app's `Cargo.toml` turns on as [Shipping a small binary](/guide/small-binary) describes.

## The life of an app

Android decides when an app is seen. `window::activity()` returns where it stands, and a binding or an effect that reads it follows every change:

| Value | When | What still runs |
|---|---|---|
| `Active` | The app is in front. | Everything. |
| `Paused` | Something else has the person's attention, such as a dialog of the system. The app can still be visible. | A change of the app's state is drawn, and timers run. Animations and the tick stand still. |
| `Stopped` | Another app or the lock screen covers the app. | Values from other threads arrive through `smudge::core::channel`, effects run, and the app can close itself. Nothing is drawn, and timers wait for the return. |

An effect hears a change at once, before Android goes on. The step to `Stopped` can be the last one, because Android may end the process of a stopped app at any time without another word. Save there what the person would miss:

```rust
use smudge::core::reactive::RenderEffect;
use smudge::core::window::{self, Activity};
use smudge::prelude::*;

fn save_when_hidden(draft: RwSignal<String>, save: impl Fn(&str) + 'static) {
    RenderEffect::new(move || {
        if window::activity() == Activity::Stopped {
            draft.with(|draft| save(draft));
        }
    });
}
```

Create the effect inside the app's view or its setup, which keep it alive. It reads the draft only while the app is stopped, so typing does not run it.

An app that comes back goes on where it was. Its state is the same, its animations continue without a jump, and timers that came due meanwhile run before the first frame. This also holds when the phone turns, when the person opens the app from the launcher again, and when Android replaces the activity. The app ends when its activity finishes, which [the back action](#insets-and-the-back-action) does on some versions of Android. The next start runs `main` again.

An app that was opened twice, in two windows of the recent apps, is still one app. It shows in the window that was opened last or returned to last.

**Smooth motion.** While frames follow each other, whether an animation, a timer or another thread brings them, Smudge asks Android for the fastest mode of the display at its resolution, and gives that back about two seconds after the last one. It does so only on Android 12 and later and only for a mode that the display can change to without a flicker, because older versions do not tell which ones those are. Otherwise Android chooses the rate. Animations move by the time of the display's refresh. A thread that sends values faster than the display refreshes costs one frame for each refresh, and a value that changes nothing on the screen draws nothing. An app that shows a still picture does not wake up at all.

## Touch, pens and the mouse

Fingers press, scroll, fling and pinch as [Touch, pens and gestures](/guide/text-and-input#touch-pens-and-gestures) describes, with the same handlers as on a desktop. Some things are Android's own:

- A finger becomes a long press after the time the person chose in Android's accessibility settings, which `app.set_long_press_time` would set elsewhere.
- When a gesture of the system takes the finger, such as a back swipe from the edge, `on_pointer_cancel` runs and nothing is pressed. From Android 13, a finger that Android takes for the palm of the hand ends the same way.
- A pen reports its pressure and its tilt, and its eraser end is a pointer of its own kind, `PointerKind::Eraser`. The buttons on its side are `PointerButton::Secondary` and `PointerButton::Middle`.
- A mouse hovers and presses with all its buttons, so its right button opens a context menu.

A fling takes its speed from the times at which the screen noticed the finger, so it is the same when the app is busy for a moment.

## Insets and the back action

The app covers the whole screen, behind the status bar, the navigation bar and the camera. `safe_area_padding()` on the root keeps its children clear of them and of the on-screen keyboard, while the background still reaches every edge:

```rust
use smudge::prelude::*;

fn screen(form: impl IntoElement) -> impl IntoElement {
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(ColorToken::SURFACE)
        .safe_area_padding()
        .child(scroll(form).grow(1.0))
}
```

While the keyboard moves, the padding moves with it, and the focused element scrolls into the part that stays visible, unless a finger scrolls it at that moment. On Android 10 the keyboard has no movement to follow, so both happen at once. Dialogs, menus and other overlays keep clear of the same edges by themselves.

An app that wants to draw closer reads the numbers, in logical pixels, in a binding or an effect. `window::safe_area()` returns what the bars and the camera cover at each edge, and `window::keyboard_inset()` how far the keyboard reaches above the bottom of that. Both are zero on other systems.

**The back action** belongs to Android as long as nothing in the app wants it, with Android's own animation. An open dialog or menu closes on it. For a page of your own, add a handler with `on_back`:

```rust
use smudge::prelude::*;

fn details(open: RwSignal<bool>) -> impl IntoElement {
    column()
        .child(label("Details"))
        .on_back(move || open.set(false))
}
```

The handler counts while the element shows. `window::on_back` adds one that lives as long as the scope it is called in, such as the app's view. Whatever was opened or added last gets the action first, so a dialog closes before the page under it does.

| Android | While something in the app takes the action | Otherwise |
|---|---|---|
| 10 and 11 | It gets the action. | The activity finishes, and the app ends. |
| 12 | It gets the action. | An app that was opened from the launcher goes to the background and keeps its state. |
| 13 | It gets the action. | The same, with Android's own animation where the person turned that on. |
| 14 and later | It gets the action, and before that the progress of the gesture. | The same, with Android's own animation. |

While the finger pulls on Android 14 and later, `window::back_progress()` returns how far the gesture has come and from which edge, so the app can show where it leads. It returns `None` again when the person lets go, whether or not the action followed:

```rust
use smudge::core::window;
use smudge::prelude::*;

fn sheet(content: impl IntoElement) -> impl IntoElement {
    panel().child(content).opacity(|| {
        let pulled = window::back_progress().map_or(0.0, |back| back.progress);
        1.0 - 0.5 * pulled
    })
}
```

## The size of text

People choose the size of text in Android's settings, and every font size in the app follows it, whether a builder, a stylesheet or a span of a rich text names it. A change of the setting lays the text out again while the app runs. Lengths in `em` grow with the text, and lengths in pixels stay, so give a box that holds text a height that can grow.

Since Android 14, large text grows less than small text. At the setting that doubles small text, text of 14 pixels becomes 26 pixels, and text of 96 pixels keeps its size. Something that draws text itself, such as a canvas, asks `text_scale()` for the size:

```rust
use smudge::core::text::{TextRole, text_scale};

fn axis_label_size() -> f32 {
    text_scale().scaled(11.0, TextRole::Caption)
}
```

The role says what the text is for. Android treats all roles alike.

## The debug key

Android installs only signed apps, so the first build makes a key and later builds use it again. It lies in `cargo-smudge/debug.keystore` in your data directory, which is `~/.local/share` on Linux, and only you can read it. Debug and release builds are both signed with it, so both install, but Google Play does not accept them. A device refuses an update signed with another key. Uninstall the app first if you removed the key or build on another machine.

## When it does not start

An error that `main` returns, and the message of a panic, go to Android's log under the tag `smudge`:

```sh
adb logcat -s smudge
```
