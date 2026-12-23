# On Android

<p class="lead"><code>cargo smudge android build</code> packs an app into an APK with the tools of the Android SDK. There is no Gradle project, no Java file and no manifest to keep.</p>

Android support is not finished. An app opens, draws, and keeps its state while the phone turns or another app is in front. This does not work yet:

- The keyboard, the wheel of a mouse, the back gesture and the clipboard do not reach the app.
- Nothing tells the app how much room the status bar, the navigation bar and a camera take. The app draws behind them.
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

An app that comes back goes on where it was. Its state is the same, its animations continue without a jump, and timers that came due meanwhile run before the first frame. This also holds when the phone turns, when the person opens the app from the launcher again, and when Android replaces the activity. The app ends when its activity finishes, which the back gesture does on some versions of Android. The next start runs `main` again.

An app that was opened twice, in two windows of the recent apps, is still one app. It shows in the window that was opened last or returned to last.

**Smooth motion.** While frames follow each other, whether an animation, a timer or another thread brings them, Smudge asks Android for the fastest mode of the display at its resolution, and gives that back about two seconds after the last one. It does so only on Android 12 and later and only for a mode that the display can change to without a flicker, because older versions do not tell which ones those are. Otherwise Android chooses the rate. Animations move by the time of the display's refresh. A thread that sends values faster than the display refreshes costs one frame for each refresh, and a value that changes nothing on the screen draws nothing. An app that shows a still picture does not wake up at all.

## Touch, pens and the mouse

Fingers press, scroll, fling and pinch as [Touch, pens and gestures](/guide/text-and-input#touch-pens-and-gestures) describes, with the same handlers as on a desktop. Some things are Android's own:

- A finger becomes a long press after the time the person chose in Android's accessibility settings, which `app.set_long_press_time` would set elsewhere.
- When a gesture of the system takes the finger, such as a back swipe from the edge, `on_pointer_cancel` runs and nothing is pressed. From Android 13, a finger that Android takes for the palm of the hand ends the same way.
- A pen reports its pressure and its tilt, and its eraser end is a pointer of its own kind, `PointerKind::Eraser`. The buttons on its side are `PointerButton::Secondary` and `PointerButton::Middle`.
- A mouse hovers and presses with all its buttons, so its right button opens a context menu.

A fling takes its speed from the times at which the screen noticed the finger, so it is the same when the app is busy for a moment.

## The debug key

Android installs only signed apps, so the first build makes a key and later builds use it again. It lies in `cargo-smudge/debug.keystore` in your data directory, which is `~/.local/share` on Linux, and only you can read it. Debug and release builds are both signed with it, so both install, but Google Play does not accept them. A device refuses an update signed with another key. Uninstall the app first if you removed the key or build on another machine.

## When it does not start

An error that `main` returns, and the message of a panic, go to Android's log under the tag `smudge`:

```sh
adb logcat -s smudge
```
