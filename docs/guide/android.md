# On Android

<p class="lead"><code>cargo smudge android</code> makes an app, packs it into an APK with the tools of the Android SDK, and runs it on a phone. There is no Gradle project, no Java file and no manifest to keep.</p>

Android support is not finished. An app opens, draws, and keeps its state while the phone turns or another app is in front.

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

An app bundle for Google Play also needs `bundletool`, as [Release your app](#release-your-app) describes. The command downloads none of these tools. When one is missing, it names it and says how to install it. It is tested on Linux.

## Create and run an app

```sh
cargo smudge android new my-app
cd my-app
cargo run
cargo smudge android run
```

`new` makes one app for both places. `cargo run` opens it in a window on the desktop, and `cargo smudge android run` starts it on a phone. It draws text with the fonts of the system, and its release profile keeps it small. Its `Cargo.toml` holds an id that starts with `com.example`. Choose your own before people install the app, because it cannot change later. The icon is `android/res/mipmap-anydpi/icon.xml`.

The app is in `src/lib.rs`. On x86-64 Linux, `cargo smudge dev` patches it in the desktop window on every save, as [Hot reload](/guide/hot-reload) describes. In a workspace, cargo reads profiles only from the root `Cargo.toml`, so `new` prints the lines for it instead of writing them.

`run` needs a phone with USB debugging turned on, or an emulator, and `adb`, which `sdkmanager "platform-tools"` installs. It builds the app for the architecture of that device, installs it, starts it, and prints its log until you stop it with Ctrl+C. The log holds what this app's processes write, and no lines of other apps.

| Option | Effect |
|---|---|
| `--device NAME` | The device, by its model, such as `"Pixel 8"`, or by the serial number `adb devices` shows. With one device connected it can be left out. With several, the command lists them and stops. |
| `-p NAME`, `--release` | The same as for [`build`](#build-an-app). |

An app that is on the device already, signed with another key, stays there. The command says so and stops, because replacing it means removing it together with its data.

## Set up an app you have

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

The options for the window's size, position and decorations have no effect on Android, where the app fills the screen. The app has [one window](/guide/windows#opening-more-windows). When the app closes its window, the activity finishes.

The binary in `src/main.rs` only calls it, by the name of the package with underscores:

```rust
fn main() -> Result<(), smudge::prelude::PlatformError> {
    my_app::main()
}
```

`Cargo.toml` needs no `crate-type`, because the command asks cargo for the kind of library Android loads. Hot reload cannot patch a library that shares its name with the app, so give it one of its own with `name` in `[lib]`, and call that name in `src/main.rs`. Android needs one table, which says what the app is called:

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
| `icon` | The resource that is the icon, such as `@mipmap/icon`. | the system's |
| `languages` | The languages the app has texts in, such as `["en", "ar"]`. From Android 13 on, the person can then choose one of them for this app alone. | no such choice |
| `backup` | Less backup than Android makes by itself: `device-only` or `none`. | Android's own backup |
| `background` | The color of the window before the first frame, as `"#rrggbb"`, or one for each color scheme as `{ light = "#rrggbb", dark = "#rrggbb" }`. See [Appearance](#appearance). | the window color of the default palette |
| `notifications` | What the app needs to post notifications. See [Notifications](#notifications). | nothing |
| `ads-app-id` | The id of the app at AdMob, such as `ca-app-pub-3940256099942544~3347511713`, which is the one of Google for trying ads out. Only an app with the crate `smudge-ads` can have it, and needs it. See [Java libraries for ads](#java-libraries-for-ads). | none |

The keys `permissions`, `resources`, `java`, `manifest` and `rules` add Android parts to the app itself, in the way the next section describes for a crate.

**Backup.** Android copies the data of an app to the person's cloud backup, and directly to a new phone when they move to one. Smudge leaves both on. `backup = "device-only"` keeps the data out of the cloud and allows the direct copy, and `backup = "none"` stops both. Files in the cache and in the folder that `getNoBackupFilesDir()` names are never copied.

## Adding Android code from a crate

Some features of Android need Java, a resource or an entry in the app's manifest. A crate can bring them, and an app gets them by depending on the crate. The crate names them in its own `Cargo.toml`:

```toml
[package.metadata.smudge.android]
permissions = ["android.permission.CAMERA"]
java = "android/java"
resources = "android/res"
manifest = "android/entries.xml"
rules = "android/rules.pro"
```

| Key | What it names |
|---|---|
| `permissions` | The full names of the permissions the crate needs. |
| `java` | A folder of Java sources. They see the classes of Android and of the other crates, and no others. |
| `resources` | A folder of Android resources, such as `values/strings.xml`. There is no `R` class. Java finds a resource with `getResources().getIdentifier(name, type, getPackageName())`. |
| `manifest` | A file with entries for the manifest. |
| `rules` | A file with rules for R8, which drops every class that nothing names. A class that Android starts by its entry in the manifest needs no rule. One that is found by its name needs `-keep class`. A method with `@JavascriptInterface`, which a page in a `WebView` calls, needs none. |

All paths start at the crate's folder and stay inside it. A crate that is published has to include these files in its package.

The manifest file holds only the crate's own entries:

```xml
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-feature android:name="android.hardware.camera.any" android:required="false" />
    <application>
        <service android:name="com.example.camera.Watch" android:exported="false" />
    </application>
</manifest>
```

It can hold `uses-permission`, `uses-feature` and `queries`, and `activity`, `service`, `receiver`, `provider` and `meta-data` inside `application`, with all they contain. The build refuses anything else by name, attributes of `application` too, because they would change the whole app. Every attribute needs its `android:` prefix, because Android does not read one without it. Write the full name of a class, which has to be in the Java sources or a part of Android. `${applicationId}` stands for the id of the app.

An entry that two crates bring appears once. When they bring different versions of it, the build stops and names both crates. The build also prints every permission with the crates that ask for it:

```
the app asks for android.permission.CAMERA, needed by camera 1.2.0
```

Only crates that are built into the Android app count. One that is left out by a feature, or that only a build script needs, brings nothing.

### Java libraries for ads

A crate brings Java sources and no compiled libraries. The one exception is `smudge-ads`, which [Ads](/guide/ads) describes, because Google gives its SDK for ads only as compiled files. The key `libraries` names the list of these files, and it works for no other crate.

An app without `smudge-ads` downloads nothing and holds nothing of this. For an app with it, the build does the following:

- **It downloads each file once for the machine,** from Google's Maven repository or Maven Central and from nowhere else. They stay in the user's folder for caches, below `cargo-smudge/libraries`. One build with a network is enough for all later ones.
- **It checks the SHA-256 of a file before it uses it,** also when the file comes from the cache. When it is not the one in the list, the build stops and names the file.
- **It adds what the libraries ask for,** and prints their permissions like those of a crate. It also prints each part of a library that other apps can use, and each feature that a library wants a phone to have. A library cannot change what the app or a crate says. When both have a resource with the same name, the one of the app counts.
- **It writes the licenses** to `my-app-licenses.txt` beside the APK or the bundle. The app has to show them to people, for example on a page in its settings. Each text is there once, with the names of all it belongs to, and the build prints the size of the file.

One of the permissions is `com.google.android.gms.permission.AD_ID`, which lets the app read the advertising id of the phone. The Play Console asks whether the app or an SDK in it uses one, and why. Answer yes, for advertising or marketing. It also asks whether the app contains ads. The Play Console may word these questions differently.

Only `cargo smudge android release` makes an app that shows real ads. Every other build shows Google's test ads, whichever ads the app names, so nobody taps a real one by mistake while trying the app. The build says which of the two it makes. `release` refuses an app with Google's id for trying ads out, because its ads earn nothing.

### Fonts

The app brings Smudge's own fonts by default, which have no emoji and cover few scripts. The phone has fonts for many more. Let the app use those instead, and the APK gets smaller too:

```toml
[dependencies]
smudge = { version = "0.8", default-features = false, features = ["window", "a11y", "system-fonts"] }
```

Add `"grid"` when the app uses [grid layout](./layout#grid-layout). Emoji then draw in color, with the emoji font that Android itself uses, also after Android has updated it.

The app starts with the phone's default font, Roboto, and reads the other fonts on a thread of its own meanwhile. A text that needs one of them, such as an emoji, an Arabic word or code, waits until they are read. That is noticeable at most in the first moment after the start. Registering a font waits for them too. On a phone without Roboto the app reads all fonts first.

## Calling Android code

An app calls Java code of its own through a bridge, without unsafe code on either side. Write a public class that implements `dev.smudge.SmudgeHandler`, in the folder that the key `java` names. This one reads the light sensor:

```java
package com.example.light;

import android.app.Activity;
import android.content.Context;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;
import java.nio.ByteBuffer;

public final class Light implements SmudgeHandler, SensorEventListener {
    private SmudgeSender app;
    private SensorManager sensors;
    private Sensor light;

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
        Context context = activity.getApplicationContext();
        sensors = context.getSystemService(SensorManager.class);
        light = sensors.getDefaultSensor(Sensor.TYPE_LIGHT);
    }

    @Override
    public void onResume(Activity activity) {
        if (light != null) {
            sensors.registerListener(this, light, SensorManager.SENSOR_DELAY_UI);
        }
    }

    @Override
    public void onPause(Activity activity) {
        sensors.unregisterListener(this);
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        if (light == null) {
            reply.failed("This phone has no light sensor.");
        } else {
            reply.ok(light.getName().getBytes());
        }
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        app.publish("lux", ByteBuffer.allocate(4).putFloat(event.values[0]).array());
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}
}
```

The app names the class. Smudge creates it at its first use:

```rust
use std::thread;
use std::time::Duration;

use smudge::android::bridge::{Reply, bridge};
use smudge::core::channel::channel;
use smudge::prelude::*;

fn light() -> impl IntoElement {
    let text = RwSignal::new(String::from("Measuring"));
    let (failed, measured, shown) = (text.clone(), text.clone(), text);

    let light = bridge("com.example.light.Light");
    light.call("name", &[], move |reply| {
        if let Reply::Failed(reason) = reply {
            failed.set(reason);
        }
    });

    let mut samples = light.receiver("lux", 16);
    let result = channel(move |lux: f32| measured.set(format!("{lux:.0} lux")));
    thread::spawn(move || {
        let mut smooth = 0.0;
        while let Ok(sample) = samples.recv(Duration::MAX) {
            let lux = sample.try_into().map_or(0.0, f32::from_be_bytes);
            smooth += (lux - smooth) / 8.0;
            if result.send(smooth).is_err() {
                break;
            }
        }
    });

    label(move || shown.get())
}
```

The module exists only on Android, so an app that also runs on the desktop puts such code behind `#[cfg(target_os = "android")]`.

**Three ways to send.** Messages are bytes, and one can hold up to 1 MiB.

| From | To | For |
|---|---|---|
| `Bridge::call` | `onCall`, and from its `SmudgeReply` back to the closure | A question with one answer. The handler can answer later and from any thread. |
| `SmudgeSender.event` | `Bridge::on_event` | News that the user interface shows. It wakes the app. |
| `SmudgeSender.publish` | `Bridge::receiver` | A stream for a thread of the app, such as samples or pictures. The user interface sleeps on. |

Calls run after the event that the app handles, in the order the app made them. Replies and events arrive in the order they were sent, and only while the part of the app that asked is there.

**The UI thread.** Android calls every method of a handler on the thread that also runs the app. Slow work there stops the user interface, so do it on a thread of its own and answer from there.

**A device that others use too,** such as a camera or a sensor, belongs to the app only while it is in front. Open it in `onResume` and close it in `onPause`. The activity waits until `onPause` returns, so the device is free before the next app comes.

**A receiver** holds as many messages as you ask for. When it is full, the oldest one goes, because for a camera only the newest picture matters. `Receiver::dropped` tells how many were lost before the message that `recv` returned last. When it grew with a sample, the gap is right before that sample. After `Disconnected` it also counts those that were lost at the end. One thread receives, because `recv` needs the receiver for itself. `recv` returns `RecvTimeoutError::Timeout` when nothing came in time, and `Disconnected` when nothing can come anymore, which is when the app ends or asks for another receiver of the same topic. Receivers end before the app is cleaned up, so an `Owner::on_cleanup` of the app can join the thread. A part of the app that goes earlier has to tell its thread to stop, and the thread looks for that between two calls of `recv` with a short time.

**How long it lasts.**

- Two bridges to one class lead to the same handler.
- The handler stays until the app ends, also when the last bridge to it is dropped. Calls that run are still answered, and topics go on.
- When the activity goes, calls without an answer are `Reply::Cancelled`, and a late answer is ignored. The handler hears `onDestroy`, and `onCreate` with the next activity. Let go of everything that belongs to the old one.
- With two windows, the handler belongs to the one that shows the app. When the app moves to the other, the handler hears the same as for a new activity.
- A call that is made while there is no activity is `Reply::Cancelled` too. Do not call again from that reply, because it goes round until an activity comes. Call again in an effect that sees `window::activity()` become `Active`.
- When the app ends, the calls that its parts make while they are cleaned up still reach the handler, before `onDestroy`. That is the place to tell a camera to stop.
- Do not keep a `Bridge` in a `thread_local!`. Android can start the app again in the same process, and then a bridge from before fails every call and its receivers have ended.

**When something is wrong,** the call is `Reply::Failed` with a text that names the class and the method, and Android's log has the same text once, under the tag `smudge`. That covers a class that is missing or no handler, an exception, and a handler that lets go of its `SmudgeReply` without an answer. Java finds the last one only when it cleans up its memory. No message goes to the log, and neither does the text of an exception.

**Shrinking.** Every build drops the Java classes that nothing names, and a release build renames the others. Smudge brings the rule that keeps each class that implements `SmudgeHandler`, with its name. Other classes that you look up by their name need a rule of your own.

## Permissions

The camera, the microphone, the place and notifications need a yes from the person. List each one in `Cargo.toml`, which is the only place for Android's own name:

```toml
[package.metadata.smudge.android]
permissions = ["android.permission.CAMERA"]
```

A crate that needs a permission lists it in its own `Cargo.toml`, and then the app has nothing to add. In the app, `smudge::permissions` asks for it:

```rust
use smudge::permissions::{self, Permission, PermissionState};
use smudge::prelude::*;

fn camera_page(start: impl Fn() + Clone + 'static) -> impl IntoElement {
    let camera = permissions::state(Permission::Camera);
    let settled = PermissionState::Denied { can_ask_again: false };
    let text = move || {
        let settled = camera.get() == settled;
        String::from(if settled { "Allow the camera" } else { "Take a picture" })
    };
    button(text).on_press(move || {
        let start = start.clone();
        permissions::request(Permission::Camera, move |answer| match answer {
            PermissionState::Granted => start(),
            PermissionState::Denied { can_ask_again: false } => permissions::open_settings(),
            _ => {}
        });
    })
}
```

Ask when the person does something that needs the permission, and not when the app starts. `request` calls the closure once with one of these answers:

| Answer | When |
|---|---|
| `Granted` | The app may use it. When it had the permission already, no dialog came. |
| `Denied { can_ask_again: true }` | The person said no. The next request shows the dialog again. |
| `Denied { can_ask_again: false }` | The person said no for good. No dialog comes anymore, and only the settings change it. |
| `Restricted` | Whoever manages the device forbids it. |
| `Cancelled` | The person dismissed the dialog without a choice, which Android 10 does not allow, or the window went away. Ask again when the person tries again. |

`state` returns a signal with the same values, except `Cancelled`. It is read again each time the app comes to the front, so it follows a change in the settings. Before the first answer of Android it is `Denied { can_ask_again: true }`.

- **Only this time.** Such a permission ends when the app was away for a while. Android then also ends the app, and the next start reads `Denied { can_ask_again: true }`. Look at `state` when you need the permission, and do not store that you once had it.
- **`can_ask_again` is known after a request.** Android does not say beforehand whether a dialog would come. So the state says `true` until a request was refused for good, and again when the app returns from the background, because the person may have changed it in the settings. At worst one request finds out without a dialog. Always call `request` when the person wants to use the feature, and offer the settings when its answer is a no for good, as the sample does.
- **A dismissed dialog and a refusal without one** get the same answer from Android. Smudge tells them apart by a note that the person said no before, which it keeps on the phone and outside of backups. One case stays wrong: when a person refused for good, chooses "Ask every time" in the settings and then dismisses the dialog, the app gets `Denied { can_ask_again: false }`, although a dialog can come again. So the app may ask again whenever the person presses the button for it.
- **Several requests** show their dialogs one after the other. Requests for the same permission share one dialog.
- **The scope that asked** hears the answer. When it is gone, the closure is dropped, and `state` still follows the answer. When Android ends the process while the dialog is open, the closure is gone too.
- **A line that is missing** in `Cargo.toml` is a mistake in the app, and the settings cannot help the person there. The answer is `Denied { can_ask_again: false }`, and Android's log names the line under the tag `smudge`, in a debug build at each request. Add the line and build the app again.
- **Java code of your own** that asks for permissions at the same moment gets in the way, because Android refuses the second request. Ask through Smudge there too.
- **Chosen photos.** With `android.permission.READ_MEDIA_IMAGES`, the person can allow only some photos since Android 14, and Smudge cannot tell you that. The answer is `Granted` until the app was away for a while, or a no when the app also lists `android.permission.READ_MEDIA_VISUAL_USER_SELECTED`. An app that only wants some pictures needs no permission with the system's picker.

| `Permission` | Name for `Cargo.toml` |
|---|---|
| `Camera` | `android.permission.CAMERA` |
| `Microphone` | `android.permission.RECORD_AUDIO` |
| `Location` | `android.permission.ACCESS_COARSE_LOCATION`. Add `android.permission.ACCESS_FINE_LOCATION` to let the person choose the exact place. |
| `Notifications` | `android.permission.POST_NOTIFICATIONS`. Before Android 13 there is no dialog, and the answer is whether the person has blocked them. |
| `Permission::other(name)` | The name you give it. |

On the desktop and in the web everything is `Granted` and no dialog comes, so shared code needs no `cfg`. A browser asks the person itself when the app opens the device, so handle a device that does not open.

## Notifications

An app can post a notification itself, at once or every day at a time that the person chose. No server takes part, and the app does not run in the meantime. `Cargo.toml` says that the app does this:

```toml
[package.metadata.smudge.android]
notifications = { scheduled = true, icon = "@drawable/heart" }
```

| Key | Meaning |
|---|---|
| `scheduled` | The app has some posted while it does not run. Without this it can only post at once, for which `notifications = {}` is enough. |
| `icon` | The small icon, a resource with a transparent background, of which Android shows only the shape. The app's own icon takes its place, which is often a plain square then. |

The build adds the permissions and the receiver that this needs, and nothing to an app without the key. `smudge::notify` does the rest:

```rust
use smudge::notify::{self, Notification, NotifyError, Schedule};
use smudge::permissions::{self, Permission};
use smudge::prelude::*;

/// What the app stores.
#[derive(Clone, Copy)]
struct Reminder {
    on: bool,
    hour: u8,
    minute: u8,
}

fn schedule(reminder: Reminder, problem: RwSignal<String>) {
    let note = Notification::new("daily", "Time to measure", "It takes two minutes.");
    let when = Schedule::Daily {
        hour: reminder.hour,
        minute: reminder.minute,
    };
    notify::schedule(note, when, move |answer| {
        let text = answer.err().as_ref().map(NotifyError::to_string);
        problem.set(text.unwrap_or_default());
    });
}

fn at_the_start(stored: Reminder, problem: RwSignal<String>) {
    if stored.on {
        schedule(stored, problem);
    }
}

fn when_the_person_changes_it(reminder: Reminder, problem: RwSignal<String>) {
    if reminder.on {
        permissions::request(Permission::Notifications, move |_| schedule(reminder, problem));
    } else {
        notify::cancel("daily");
        problem.set(String::new());
    }
}

fn follow_taps(page: RwSignal<&'static str>) {
    notify::on_tap(move |id| {
        if id == "daily" {
            page.set("measure");
        }
    });
}
```

`notify::schedule` with an id that has a schedule takes its place, so the app calls it at every start while the reminder is on. That also tells it when the person has turned notifications off since. It does not ask for the permission there, only when the person turns the reminder on or moves it. The answer to that question does not matter to the schedule, which is kept either way with the new time. `cancel` ends the schedule and takes away the notification that shows. An app that stops using an id in an update cancels it, because the old schedule goes on otherwise. `send` posts one at once.

The answer is an error whenever the person would not see the notification:

| Error | Why | The schedule |
|---|---|---|
| `NotAllowed` | The person has not allowed notifications, or has turned them off. | is kept |
| `ChannelOff` | The person has turned off this kind of notifications. | is kept |
| `UnknownChannel` | The app did not declare the channel. | is not made |
| `Undeclared` | `Cargo.toml` lacks the key above. | is not made |
| `NoSuchTime` | The hour or the minute does not exist. | is not made |
| `Unavailable` | No app runs, Android refused, or the phone could not store the schedule. | is not made |

- **Not to the minute.** On Android 10 and 11, a daily notification comes at its time, also while the phone sleeps. On Android 12 and later, it comes within an hour of its time, also while the phone sleeps, and later when the phone saves its battery. Two reminders within a few minutes can come together while the phone sleeps. When the person sets the battery use of the app to "Restricted", the system holds them back. An exact time takes a special permission there, which is meant for alarm clocks and calendars, so Smudge does not ask for it.
- **At most three hours late.** When more time has passed, such as for a phone that was off all day, that day is left out.
- **The clock on the wall counts.** On a journey the notification keeps its local time. The same day does not bring it twice, also when the clock is set back. When the app moves it to a time that is still to come, it comes at that time too. A time that the change to summer time leaves out comes at the moment the clock goes on, and one that comes twice in autumn counts the first time.
- **After a restart, an update or a change of the clock** the schedule goes on by itself, after a restart once the phone was unlocked for the first time. A forced stop in the system's settings ends it until the person opens the app again.
- **A phone without free storage** answers a new schedule with `Unavailable` and keeps the one from before. No schedule posts anything meanwhile, because the phone could not note that the day is done. A `cancel` then holds only until the app's process ends, and the schedule can be back at the next start. An app that also calls `cancel` at every start while the reminder is off ends it then.
- **A tap** opens the app and calls `on_tap` with the id. A tap that starts the app waits until the app calls `on_tap`, so call it when the app starts. Any other app can open yours with an id that it made up. Use the id to choose a page, and for nothing that only the person may decide.
- **Nothing private.** The text shows on the lock screen and stays in the app's storage. Say that it is time to measure, and not what was measured.

**Channels.** Android lets the person turn off each kind of notifications without the others. An app with more than one kind declares them with `notify::channels` when it starts, and puts a notification into one with `Notification::channel`. A channel needs an id and a name. Android's log names one that lacks either, and the others are declared all the same. One without a channel belongs to a kind that has the name of the app.

Android shows no buttons of a notification. A desktop on Linux or a BSD [posts at once](/guide/windows#notifications), and answers a schedule with `NotifyError::Unsupported`. Elsewhere each request gets that error, and `notify::supported()` is false.

## Android views in a Smudge app

Some parts of Android exist only as a view, such as a web page, a map or an ad. A handler can make such a view, and the app places it between its own elements. This handler makes web pages, for which the app needs the permission `android.permission.INTERNET`:

```java
package com.example.news;

import android.app.Activity;
import android.view.View;
import android.webkit.WebView;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;

public final class Pages implements SmudgeHandler {
    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        reply.failed("There is nothing to call.");
    }

    @Override
    public View onCreateView(Activity activity, String name) {
        WebView page = new WebView(activity);
        page.loadUrl("https://example.com/" + name);
        return page;
    }

    @Override
    public void onDestroyView(Activity activity, String name, View view) {
        ((WebView) view).destroy();
    }
}
```

`Bridge::view` names a view, and `hosted_view` shows it:

```rust
use std::rc::Rc;

use smudge::android::bridge::{HostedView, bridge, hosted_view};
use smudge::prelude::*;

fn articles() -> impl IntoElement {
    let pages = bridge("com.example.news.Pages");
    let articles: Rc<[HostedView]> = (1..=20)
        .map(|number| pages.view(&format!("article-{number}")))
        .collect();
    let count = articles.len();
    virtual_list(
        move || count,
        240.0,
        move |row| {
            hosted_view(&articles[row])
                .width(pct(100.0))
                .height(px(240.0))
        },
    )
}
```

**Make the views outside of the rows,** as the sample does. A list takes away the rows that are out of sight. A view that its row makes ends with the row, and the page loads again when the row comes back. A view from outside only leaves the window meanwhile. Every view that has shown once stays in memory, so an app with hundreds of rows drops the ones that are far away.

**How long it lasts.** `onCreateView` runs when the view is about to show for the first time, or as soon as the layout needs to know its height. When it returns `null`, it is not asked for that view again in the same activity. The view lives until the last clone of its `HostedView` is dropped or the part of the app that called `Bridge::view` goes, and then `onDestroyView` gets it. When the phone turns, the view only gets another size. When the activity goes, `onDestroyView` gets the view too, and the next activity asks for a new one. To tell a view something later, call its handler with the name.

**Its size.** The layout gives the width. With a `height` the layout gives that too. Without one, the view says how high it is at this width, and says it again when that changes. An ad has no height until it has loaded, so what follows it jumps down at that moment, perhaps under a finger that is about to tap. Set a `min_height` that is as high as the ad will be, and nothing moves:

```rust
use smudge::android::bridge::{HostedView, hosted_view};
use smudge::prelude::*;

fn banner(ad: HostedView) -> impl IntoElement {
    hosted_view(&ad).width(px(320.0)).min_height(px(50.0))
}
```

A view without a `height` is made as soon as its element is in the layout, also out of sight. A `WebView` keeps the height it had before its page came, which is zero, so always give it a `height`. The height that a view wants must not depend on the height it has, because then it never comes to rest. One that keeps going up and down ends with the larger height, and the log says so.

**What lies above it.** What the app draws after the view, such as a menu or a toast, lies above it. An ad must not be covered, so `hide_when_covered` hides a view until nothing lies over it any more:

```rust
use smudge::android::bridge::{HostedView, bridge};

fn ad() -> HostedView {
    bridge("com.example.news.Ads").view("banner").hide_when_covered()
}
```

Everything counts that paints on the part of the view that shows, except for shadows and for lines of up to 4 logical pixels, such as the bar of a scroll area. So a thin line that you draw over an ad yourself does not hide it.

**Ads** need a handler that also pauses them and lets them go. This one shows a banner of Google's ads library, which the app adds as a library of its own:

```java
package com.example.news;

import android.app.Activity;
import android.view.View;
import android.widget.FrameLayout;
import com.google.android.gms.ads.AdRequest;
import com.google.android.gms.ads.AdSize;
import com.google.android.gms.ads.AdView;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;

public final class Ads implements SmudgeHandler {
    private boolean allowed;
    private FrameLayout place;
    private AdView ad;

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        allowed = true;
        load(activity);
        reply.ok(new byte[0]);
    }

    @Override
    public View onCreateView(Activity activity, String name) {
        place = new FrameLayout(activity);
        load(activity);
        return place;
    }

    private void load(Activity activity) {
        if (!allowed || place == null || ad != null) {
            return;
        }
        ad = new AdView(activity);
        ad.setAdSize(AdSize.BANNER);
        ad.setAdUnitId("the ID of your ad unit");
        place.addView(ad);
        ad.loadAd(new AdRequest.Builder().build());
    }

    @Override
    public void onResume(Activity activity) {
        if (ad != null) {
            ad.resume();
        }
    }

    @Override
    public void onPause(Activity activity) {
        if (ad != null) {
            ad.pause();
        }
    }

    @Override
    public void onDestroyView(Activity activity, String name, View view) {
        if (ad != null) {
            ad.destroy();
        }
        ad = null;
        place = null;
    }
}
```

The app calls the handler once the person has agreed to ads. Until then the view is an empty container. Adding the ad to it changes its height, and the app follows that. Any view that is not ready yet can start this way.

**What lies above.** The app draws what comes after the view above it, such as a menu, a dialog or a toast, and touches there go to the app. Some views, such as ads, must not be covered.

**Touches.** A finger on the view belongs to the view. When it moves and something around the view scrolls that way, the app takes it, and the view hears `ACTION_CANCEL`. A view that needs the movement itself, such as a map, calls `getParent().requestDisallowInterceptTouchEvent(true)` when the finger comes down, as in any scrolling view of Android. It lets the finger go again with `false`. Two fingers always stay with the view, and so do a mouse and a pen that press it. When something of the app comes over the view during a touch, the view hears `ACTION_CANCEL` instead of the end, so nobody taps an ad that a dialog has just covered.

**When a view does not show.** Android cannot fade such a view with what is around it or cut it to round corners. While the view or something around it has an opacity below 1, and wherever round corners are set on it or on an area that cuts it, the view hides and the background of its element shows. A tap there goes to what is around the element. A debug build says so once in Android's log, under the tag `smudge`. A view that throws an exception leaves the app until the next activity, and the log names the class and the place in the code. A view also needs a width above zero, and it shows in one place at a time.

**Focus and reading order.** The view stands where its element stands, for a keyboard and for a screen reader. Tab goes from the element before it to the first thing in the view that takes the focus, through the view, and on to the element after it. Shift+Tab goes the same way back. A view that does not show or has nothing to focus is passed over. The arrow keys stay in the view, and only Tab leads out of it, also from a text field with several lines. A view that handles Tab itself keeps the focus until it lets that key go. When something in the view takes the focus by itself, for example after a tap, Tab goes on from there. A text field that scrolls out of sight keeps the focus and gets what is typed, like a field of the app, until its element leaves the app. A dialog of the app takes the focus from the view and gives it back to the same thing in it. A screen reader reads what the view says about itself, so give a view without text a `setContentDescription`. When the view goes, scrolls out of sight or is behind a dialog with the reader on it, the reader moves to the nearest thing that it can read then. Once the dialog closes, it returns to the view it was on. In a web page that is the page and not the link, because Android does not say where in the page it was.

**What does not work yet.** A mouse that only hovers does not reach the view. A text field in the view takes the keyboard with a tap, and a tap on the app takes it back. Where two views with a `SurfaceView`, such as a map and a video, lie over each other, Android decides which one is on top.

## Build an app

```sh
cargo smudge android build
```

This writes `target/android/debug/my-app.apk` for `arm64-v8a`, the architecture of phones. `cargo smudge android run` also installs and starts it. When a step fails, the command shows the message of the tool that failed, and the APK of the last good build stays as it was.

| Option | Effect |
|---|---|
| `-p NAME` | Builds the package `NAME` of the workspace, instead of the one of the current directory. |
| `--release` | Builds with the release profile, into `target/android/release`. A debug build can be debugged on the device, and a release build cannot. |
| `--target ABI` | Builds for `arm64-v8a` or `x86_64`, the architecture of most emulators. Give it twice for an APK that holds both. |

The APK runs on Android 10 and later. The library in it carries no symbols. The one cargo built keeps them, below `target/android/build`. Every app has a build folder of its own there, so two apps in one workspace compile their dependencies once each.

The APK holds only the app's own library. When that needs another one that Android does not have, the build stops and names it. The usual one is `libc++_shared.so`, which C++ code brings in. Link it into the app instead. Set `CXXSTDLIB=c++_static` for the build, which crates that use `cc` follow, and link its second part from the app's build script with `println!("cargo:rustc-link-lib=c++abi");`.

A small release build wants link-time optimization, which the app's `Cargo.toml` turns on as [Shipping a small binary](/guide/small-binary) describes.

### 16 KB pages

Some newer devices have memory pages of 16 KB instead of 4 KB, and Google Play asks that an app runs on both. The command links the library with `-Wl,-z,max-page-size=16384` and stores it uncompressed at the start of such a page. It then checks every native library in the finished APK. When one does not fit, the build stops, the last good APK stays, and the message names the library and what is wrong with it:

| Message | What helps |
|---|---|
| A load segment is not aligned to `0x4000` bytes | Something links with a smaller page size. Look for an NDK older than version 28, and for `max-page-size` in `RUSTFLAGS` and in the linker arguments of a build script. |
| A load segment lies at different places in a page of the file and of memory | A tool or a linker script moved the segment after or while it was linked. Link the library without it. |
| The RELRO segment ends inside a page that the library writes to | Android would make that data read-only, and the app would crash. Link with the linker of a newer NDK. |
| The archive holds the library compressed, or not at the start of a page | Something changed the APK after it was packed. |

In a release build `apksigner verify` then checks the signature of the APK in the same way, because an APK with a broken signature does not install.

For an app bundle the command reads the finished file with `bundletool dump config`. When the bundle does not ask Google Play to store the libraries at the start of a page of 16 KB, the build stops too. It then has `bundletool` make the APKs of the bundle and checks the libraries in each of them.

## The life of an app

Android decides when an app is seen. `window::activity()` returns where it stands, and a binding or an effect that reads it follows every change:

| Value | When | What still runs |
|---|---|---|
| `Active` | The app is in front. | Everything. |
| `Paused` | Something else has the person's attention, such as a dialog of the system. The app can still be visible. | A change of the app's state is drawn, and timers run. Animations and the tick stand still. |
| `Stopped` | Another app or the lock screen covers the app. | Values from other threads arrive through `smudge::core::channel`, effects run, and the app can close itself. Nothing is drawn, and timers wait for the return. |

An effect hears a change at once, before Android goes on. The step to `Stopped` can be the last one, because Android may end the process of a stopped app at any time without another word. [Process death](#process-death) shows how the page comes back as it was. Save here what has to outlast that, such as a document:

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

An app that was opened twice, in two windows of the recent apps, is still one app. It shows in the window that was opened last or returned to last. When that window closes or something else covers it, the app goes on in the other one if that is still on the screen. Side by side, the window without the app keeps its last picture until the person touches it, or is empty until then if both were in the background or Android replaced them, as it does for bold text.

**Smooth motion.** While frames follow each other, whether an animation, a timer or another thread brings them, Smudge asks Android for the fastest mode of the display at its resolution, and gives that back about two seconds after the last one. It does so only on Android 12 and later and only for a mode that the display can change to without a flicker, because older versions do not tell which ones those are. Otherwise Android chooses the rate. Animations move by the time of the display's refresh. A thread that sends values faster than the display refreshes costs one frame for each refresh, and a value that changes nothing on the screen draws nothing. An app that shows a still picture does not wake up at all.

### Process death

When Android ends the process of an app that nobody sees, the app still stands in the list of recent apps, and the person expects to come back to the same page. Give a restore key to each element that should be there again, and keep the rest in a few bytes of your own:

```rust
use smudge::core::app::{on_save_state, restored_state};
use smudge::prelude::*;

const VERSION: u8 = 1;

fn notes(text_of: impl Fn(u8) -> String) -> impl IntoElement {
    let id = match restored_state().as_deref() {
        Some([VERSION, id]) => *id,
        _ => 0,
    };
    on_save_state(move || vec![VERSION, id]);
    let page = column()
        .child(text_area(RwSignal::new(text_of(id))).restore_key(format!("note-{id}")));
    scroll(page).restore_key(format!("page-{id}"))
}
```

| What | What comes back |
|---|---|
| `restore_key` on a text input or a text area | The text, the selection and the scrolling. The text is in the bound signal as soon as the field has its key, in place of what the app put there, because it is what the person saw last. |
| `restore_key` on a scroll view or a virtual list | The offsets, and whether it follows its end. A list comes back at the row that was at its top, by the key of the row where the list has keys. |
| `on_save_state` | The bytes that the handler returned. `restored_state()` gives them out from the first build on, and only once. While a page or a dialog has a handler of its own, that one runs. |
| `smudge::core::restore::keep` | The state of a widget of your own, under a key. |

**A key names the thing and not the field.** With `"note"` as the key, note 7 would open with the text of note 5. Of two elements that have the same key at the same time, only the first is saved, and the log names the key. State whose element is not there yet waits for it. The first save after the start keeps it, and the second one drops it.

**A page that is closed saves nothing.** Its elements are gone, and their state with them. What the person should find there again belongs in `on_save_state`.

**Content can come later.** A scroll view holds its place until its content is long enough, unless something scrolls it before that. A text that you load after the build would replace the draft that came back, so ask first:

```rust
use smudge::core::restore;
use smudge::prelude::*;

fn loaded(id: u8, from_disk: String, text: &RwSignal<String>) {
    if !restore::came_back(&format!("note-{id}")) {
        text.set(from_disk);
    }
}
```

**An element without a key saves nothing.** A field that hides its text saves nothing either, whatever its key. That is a password field, also while it shows the password, every input with `purpose(ImePurpose::Password)`, and every field with `sensitive(true)`. Your own bytes are yours to check: Android keeps them outside of the process, so put no password and no other secret into them.

**Keep it small.** Android waits for the save, which happens each time the app leaves the screen. Up to 64 KB for everything together, Android holds the state itself. More than that goes into a file in the app's private folder, which no backup takes. An unfinished write leaves the state from before. When the phone has no room for the file, only your own bytes are kept.

**Two windows show one app.** Each of them saves the whole app, so the window that comes back first brings what the app had when that window was left.

**It is no storage.** Nothing comes back after the person closed the app, and state in a file that is older than seven days may be gone. An update of the app can come between the save and the return, so begin your bytes with a version, and expect `restored_state()` to be `None` at any start. A state that is damaged, or that another version of Smudge wrote, is left out as a whole, and the log says so without its contents.

To try it, open the app, go to the home screen, end the process and open the app again:

```sh
adb shell am kill com.example.my_app
```

The desktop and the web end no app this way. There the same code builds, saves nothing and gets `None`.

## Touch, pens and the mouse

Fingers press, scroll, fling and pinch as [Touch, pens and gestures](/guide/text-and-input#touch-pens-and-gestures) describes, with the same handlers as on a desktop. Some things are Android's own:

- A finger becomes a long press after the time the person chose in Android's accessibility settings, which `app.set_long_press_time` would set elsewhere.
- When a gesture of the system takes the finger, such as a back swipe from the edge, `on_pointer_cancel` runs and nothing is pressed. From Android 13, a finger that Android takes for the palm of the hand ends the same way.
- A pen reports its pressure and its tilt, and its eraser end is a pointer of its own kind, `PointerKind::Eraser`. When someone turns the pen over during a stroke, `on_pointer_cancel` ends that stroke and `on_pointer_down` begins one with the other end. The buttons on its side are `PointerButton::Secondary` and `PointerButton::Middle`.

A fling takes its speed from the times at which the screen noticed the finger, so it is the same when the app is busy for a moment.

## Keyboards, mice and resizing

The same app runs on a tablet, a Chromebook and a phone at a desk, and has nothing to turn on for that:

- **Keyboards.** The keys of a hardware keyboard reach `on_key` and your shortcuts as on the desktop, with Ctrl, Shift and Alt.
- **Mice.** A mouse hovers and presses with all its buttons, so its right button opens a context menu. The wheel scrolls what is under the mouse, as far for each step as in Android's own lists, and sideways with Shift or a wheel that tilts. `on_wheel` hears both.
- **The mouse pointer** has the icon of Android for the `cursor` of the element under it, and none for `Cursor::Hidden`.
- **Resizing.** The window can have any size, down to a small part of a split screen, and a person can change it at any time. The app is laid out again and keeps running with its state. Do not take the size of the screen for the size of the window. [Lengths](/guide/layout#lengths) in percent follow the window.

## Text input and the keyboard

The phone's keyboard works with `text_input` and `text_area` as with any other text field: it corrects and suggests, takes gliding and speech, and moves the caret with its own tools. A tap in a field shows it, and it goes when the focus leaves for something that takes no text. `purpose` asks for the one that suits the text:

```rust
use smudge::core::input::ImePurpose;
use smudge::prelude::*;

fn contact(email: RwSignal<String>, phone: RwSignal<String>) -> impl IntoElement {
    column()
        .child(text_input(email).purpose(ImePurpose::Email))
        .child(text_input(phone).purpose(ImePurpose::Phone))
}
```

`ImePurpose::Number` asks for digits, `ImePurpose::Url` for a keyboard with a slash, and `ImePurpose::Password` for one that suggests nothing. The app checks the text itself, because a keyboard can send any text for every purpose.

The action key of the keyboard goes to the next field, in the order of the Tab key. In the last field, and in the last one of a dialog, it is Done, which presses `Key::Enter` in your `on_key` handlers and then hides the keyboard, unless the handler moved the focus. In a `text_area` the key breaks the line.

The word that the keyboard still works on is part of the text. It reaches the signal with every letter, and the keyboard may replace it as a whole when it corrects it. When your code writes the signal meanwhile, for example to filter what was typed, the keyboard starts again with the text you wrote.

**Keep handlers short.** The app runs on Android's UI thread, and the keyboard waits there for the answer to every letter. A handler or an effect that takes long makes typing stutter. A debug build logs when one kept the keyboard waiting for more than 16 milliseconds. Do long work on a thread and send the result through a [channel](/guide/recipes/work-off-the-ui-thread).

**What is typed is never logged.** The log of Android holds none of it, only that a call came for a field that had lost the focus or that the app was slow. A panic is logged with its place. Its message can quote text, so a release build logs only one that is written out in the code, as in `panic!("no such page")`.

A password field, one with `purpose(ImePurpose::Password)` and a `sensitive` one give the keyboard none of their text and ask it to suggest and learn nothing. The panel of the keyboard pastes into them, and copies and cuts nothing there, also while the field shows its text. A `sensitive` field with the purpose `ImePurpose::Number` still gets the keyboard for digits.

**The menu that cuts, copies and pastes** is Android's own, with its labels in the person's language. The app has nothing to turn on. It opens over a text field when a finger lifts after it selected something, after a long press beside the text or in an empty field, and with a tap on the handle of the caret. Within 15 seconds of a copy, a tap in any field opens it too, so the next tap can paste. An edit ends that time, as in Android's own fields.

| Item | When it is there |
|---|---|
| Cut, Copy | Something is selected, and the field is neither a password field nor `sensitive`. |
| Paste | The clipboard has text. The menu asks for that without reading it, so the notice about a read comes only with a paste. |
| Select all | The field has text that is not selected. A password field that hides its text has no such item, because a long press selects all of it. |

The menu goes away while a finger drags and while the text scrolls, and comes back afterwards. It also goes when another window or another app takes over. When the person returns, the menu of a selection comes back. The one over a caret does not, as in Android's own fields. Typing, a text that your code writes, a turn of the phone and the loss of the focus close it. So does the back action, which ends the selection and does nothing else at that press. After a cut or a copy the caret stands at the end of what was selected.

Over text in a [`selection_scope`](/guide/text-and-input#in-a-selection-scope) the same menu opens after a finger selected something. It has two items, Copy and Select all, which selects every block of the scope. A copy, the back action and a tap end that selection.

The items that other apps add in Android's own text fields, such as a translation, are missing on purpose, because each of them would hand the selected text to another app. An app cannot add items of its own yet.

## Screen readers

TalkBack and other screen readers read the app and operate it, through the `a11y` feature of `smudge`, which is on by default. The app has nothing to turn on, and while no reader is on, it does no work for one. [Accessibility](/guide/accessibility) says what each widget reports. On Android a reader also hears the hint and the error of a field, headings, the title of a dialog, and the place of a row, a tab or a choice among the others. It can scroll a list by the page, and set, copy, cut and paste the text of a field.

A field shows the keyboard after a double tap, not when the reader only comes across it. When a dialog, a menu or the list of a dropdown closes, the reader goes back to where it was before.

A password field that hides its text gives a reader neither the text nor its length, not even as bullets. While the field shows the text, a reader can read it, but not copy it.

Some things only you can say:

- **Names for what has no text.** Give a button that shows only an icon an `accessible_label` that says what it does, such as "Delete". A picture that says something needs `role(Role::Image)` and an `accessible_label`. One that only decorates needs neither, and a reader passes over it.
- **Headings.** Give the title of a screen and of each of its parts `role(Role::Heading)`, so that a person can jump from one to the next.
- **Roles for your own controls.** [Naming your own elements](/guide/accessibility#naming-your-own-elements) shows them.

Then try the app with TalkBack, which is in the settings of Android under Accessibility:

1. Swipe right from the top of each screen to its end. Every control is reached once, in an order that makes sense, and what you hear says what it is and what it does.
2. Move a finger over the screen. You hear what lies under it.
3. Do what the app is for with the screen covered: fill in a form, make a mistake in it, open a dialog and close it.
4. Scroll through a long list with two fingers and by swiping past its last visible row.

When a handler of your own calls Java and that asks for the accessibility tree at once, it gets no answer, because the app is still at work.

[Views of Android in the app](#android-views-in-a-smudge-app) are read at their place among the elements around them. While a dialog is open, a reader reaches only those inside the dialog.

What a scroll view cuts off is not there for a reader until it scrolls into view, as in other Android apps. A text that changes is not read out by itself, whether it shows or not. For news that a person must hear, use an [announcement](/guide/accessibility#announcing-what-no-widget-shows), which needs no place on the screen.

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

## Appearance

An app follows Android's settings while it runs, through the same signals and media queries as on the desktop, and needs no code of its own for that:

| Setting | What follows | Since |
|---|---|---|
| Dark theme | `window::color_scheme()`, `tokens_for` and `prefers-color-scheme` | Android 10 |
| Animations turned off | `window::reduced_motion()` and `prefers-reduced-motion` | Android 10 |
| The colors of the wallpaper | `ColorToken::ACCENT` | Android 12 |
| Contrast | `prefers-contrast` | Android 14 |

On Android 10 and 11, which cannot blur, `prefers-reduced-transparency` holds. [Blur and filters](/guide/styling#blur-and-filters) shows how to keep text on glass readable there.

What the app chooses itself, for example with `app.set_color_scheme`, counts more than the setting. [Styling](/guide/styling#switching-the-color-scheme) shows how.

Each of them changes the app at once, and Android does not replace the activity for it.

**An accent of your own.** From Android 12 on the default accent is the person's color, so every app that uses it changes with the wallpaper. An app with a brand color sets `--accent` in its stylesheet, as [Accent and contrast](/guide/styling#accent-and-contrast) shows, and keeps it on every phone.

**The first moment.** Android shows the window before the app draws its first frame. It has the window color of the default palette then, light or dark as the setting says. An app with a window color of its own names the same color in `Cargo.toml`, so that nothing flashes at the start:

```toml
[package.metadata.smudge.android]
id = "com.example.myapp"
background = { light = "#f6f7f9", dark = "#14161a" }
```

**An app that is always light** needs both: `app.set_color_scheme(Some(ColorScheme::Light))` for what it draws, and one color such as `background = "#f6f7f9"` for the moment before. An app that is always dark does the same with its own scheme and color.

**The bars of the system** lie over the app, and their icons are dark or light after what the app draws there. Each bar goes by itself, so a dark header gets light icons while the bar at the bottom keeps dark ones. What counts is the last square-cornered rectangle that covers the whole bar, such as the background of the root, a header or the shade behind a dialog, blended over what lies below it. Without one it is the window color. Content that scrolls does not count, and neither does a photo behind a bar. Of a gradient background the color nearest to the bar counts. Put a header with a plain color over a photo that would hide the icons.

## Languages

An app shows the first of the person's languages that it has texts in, and mirrors when that one is written from right to left. The app names its languages in its options, as [Right-to-left interfaces](/guide/layout#right-to-left-interfaces) shows. A change in the settings of Android reaches the app while it runs, and what the person has typed, selected and scrolled to stays.

From Android 13 on, the person can also choose a language for one app alone. Android offers that only for an app whose package says which languages it has, so name them in `Cargo.toml` too:

```toml
[package.metadata.smudge.android]
id = "com.example.myapp"
languages = ["en", "ar"]
```

**Both lists have to be the same.** Android offers the languages of the package, and the app shows only those that it names itself. A debug build on Android 13 or later compares the two when the app starts, and writes a line to the log when they differ. It does not notice a list that the app changes later.

`commands::locale()` has the person's languages in order. Its `hours_24` says whether they chose a clock of 24 hours, and a change of that counts once the person comes back to the app. Its `formats` is the language and the region whose formats Android itself uses for dates and numbers.

Views of Android in the app are mirrored with the part of the app around them, also when the system reads the other way. The menu of Android over a selection is in the language of the system, or in the one that the person chose for the app, and has the direction of that.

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

## Platform services

**The clipboard.** Text inputs copy, cut and paste with the clipboard of the phone. Since version 12 Android shows the person a notice when an app reads what another app copied, so Smudge reads it only when the person pastes. It pastes the text that the clipboard itself holds. A copied file or picture is only an address there, and pastes nothing for now. That has one consequence for code of your own: `Clipboard::get` returns the text while the app handles a paste, as in `Element::on_clipboard`, and `None` at any other time, also in the handler of a button.

A cut takes two steps. The app hears `ClipboardAction::Cut`, and `Clipboard::try_set_for_cut` returns `false` while the text goes to Android. Once the clipboard has it, the app hears the same action again, and then the call returns `true` for that text. When the focus, the selection or the text of the field changed meanwhile, the app does not hear it again and nothing is removed. Text inputs handle this. A handler of your own does too when it removes the text only after `true`, and outside of a cut the call always returns `false`.

These work at any time:

| Call, inside `smudge::core::clipboard::with` | Effect |
|---|---|
| `has_text()` | Tells whether there is text to paste, without reading it and without a notice. It is `false` while another window has the focus, because Android hides the clipboard from the app then. |
| `try_set(text)` | Copies the text. It returns `false` for more than 256 KiB, which Android could not take. |
| `try_set_sensitive(text)` | Copies a secret, such as a password. Android 13 and later hide it in the preview they show after a copy. |

A copy also arrives when nothing shows the app anymore, so an app can clear the clipboard when it is left. A password field copies nothing while it hides its text. While it shows the text, the keys of a real keyboard copy it, marked as a secret.

**Links.** `window::open_url` opens a link in the browser or the mail app, and tells what became of it:

```rust
use smudge::core::window;
use smudge::prelude::*;
use smudge::widgets::hyperlink;

fn guide() -> impl IntoElement {
    let failed = RwSignal::new(String::new());
    let shown = failed.clone();
    let link = hyperlink("Read the guide", move || {
        let failed = failed.clone();
        window::open_url("https://example.com/guide", move |opened| {
            if let Err(error) = opened {
                failed.set(error.to_string());
            }
        });
    });
    column().child(link).child(label(move || shown.get()))
}
```

It takes `https`, `http` and `mailto` links. Every other scheme is refused with `OpenUrlError::Scheme`, on desktop systems as on Android, because a link from elsewhere could reach into another app or into files. The same goes for a link with white space or a control character in it. `NoApp` means that no app on the phone took the link, and `Unavailable` that the app was not on the screen or that the link is longer than 256 KiB. The answer comes after the call, and not at all when the part of the app that asked is gone. Other systems open no links yet and answer `Unavailable` to the three allowed schemes.

**A screen that stays on.** The phone turns its screen off when nobody touches it for a while. `window::inhibit_idle()` returns a value that prevents that for as long as it lives, for example during a measurement:

```rust
use std::cell::Cell;

use smudge::core::reactive::RenderEffect;
use smudge::core::window;
use smudge::prelude::*;

fn keep_on(measuring: RwSignal<bool>) {
    let awake = Cell::new(None);
    RenderEffect::new(move || awake.set(measuring.get().then(window::inhibit_idle)));
}
```

The request ends when the value is dropped. Here the effect owns the cell that holds it, so a page that closes never leaves the screen on. Every call is a request of its own, and the screen can go off once the last one has ended. A request also belongs to the window that shows the calling scope and holds only while that window is on the screen. It needs no permission and costs nothing in the background. On other systems the call does nothing yet.

**What a finger feels.** `window::haptic` plays one of the phone's own effects, so a person notices something without looking at it:

```rust
use smudge::core::window::{self, Haptic};
use smudge::prelude::*;

fn save(store: impl Fn() -> bool + 'static) -> impl IntoElement {
    button("Save").on_press(move || {
        let effect = if store() { Haptic::Confirm } else { Haptic::Reject };
        window::haptic(effect);
    })
}
```

| Effect | What it is for |
|---|---|
| `Haptic::Tick` | A value moves on by one step, as in a picker. |
| `Haptic::LongPress` | A finger rested long enough. |
| `Haptic::Confirm` | Something succeeded. |
| `Haptic::Reject` | Something failed or is not possible. |

A long press needs no call. The finger feels it when it selects a word, opens the menu of `on_context_menu` or runs `on_long_press`, and nothing when nothing takes it. In a handler of one of the two, a call of your own replaces that effect. The widgets play nothing else by themselves, so an app decides where an effect helps.

The person decides in Android's settings whether they feel touches and how strongly. Android applies that by itself, and an app has no way around it. The effects need no permission. How they feel is up to the phone, and Android 10 has none of its own for `Confirm` and `Reject`, so there they feel like a key and like a long press. An effect belongs to what the finger does right now, so a call does nothing while the app is out of sight. On other systems it does nothing yet.

## The app's own files

`smudge::android::files_dir()` returns the folder for the files of the app, such as a database. Java calls it `getFilesDir()`. It exists, no other app can read it, and the app has it from the first line of `main` on:

```rust
use std::error::Error;
use std::fs::{self, File};
use std::path::PathBuf;

use smudge::prelude::*;

#[cfg(target_os = "android")]
fn folder() -> Option<PathBuf> {
    Some(smudge::android::files_dir())
}

#[cfg(not(target_os = "android"))]
fn folder() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".my-app"))
}

pub fn main() -> Result<(), Box<dyn Error>> {
    let folder = folder().ok_or("there is no home directory")?;
    fs::create_dir_all(&folder)?;
    let notes = File::options()
        .read(true)
        .append(true)
        .create(true)
        .open(folder.join("notes.txt"))?;
    run_view(
        WindowOptions::new("Notes", Size::new(320.0, 160.0)),
        notes,
        |_| label("Notes").into_any(),
    )?;
    Ok(())
}
```

The function exists only on Android, so the desktop gets a folder of its own here. On Android, `main` returns at once and the app goes on, so give what you open to the app, as the state of its view does here. Every thread can ask for the folder.

Android backs this folder up unless [the rules of the app](#set-up-an-app-you-have) leave it out.

## Saving, sharing and opening files

The person says where a file goes and which one the app gets, in screens of the system. No permission is needed for it. This page saves a table, sends it to another app and takes one back:

```rust
use std::fs;
use std::path::{Path, PathBuf};

use smudge::files::{self, Export, FileError, OpenResult, SaveResult};
use smudge::prelude::*;

const LARGEST: u64 = 10 * 1024 * 1024;

fn backup(table: RwSignal<String>, folder: PathBuf) -> impl IntoElement {
    let told = RwSignal::new(String::new());
    let (saved, shared, opened) = (told.clone(), told.clone(), told.clone());
    let (to_save, to_share) = (table.clone(), table.clone());
    column()
        .hidden(|| !files::supported())
        .child(button("Export").on_press(move || {
            let told = saved.clone();
            files::save(export(&to_save), move |result| {
                told.set(match result {
                    SaveResult::Saved => String::from("Saved"),
                    SaveResult::Failed(error) => error.to_string(),
                    _ => String::new(),
                });
            });
        }))
        .child(button("Send").on_press(move || {
            let told = shared.clone();
            files::share(export(&to_share), move |error: FileError| {
                told.set(error.to_string());
            });
        }))
        .child(button("Import").on_press(move || {
            let (table, told) = (table.clone(), opened.clone());
            let copy = folder.join("import.csv");
            files::open(&["text/*"], copy.clone(), LARGEST, move |result| {
                told.set(match result {
                    OpenResult::Opened { name } => read(&copy, &table, &name),
                    OpenResult::Failed(error) => error.to_string(),
                    _ => String::new(),
                });
            });
        }))
        .child(label(move || told.get()))
}

fn export(table: &RwSignal<String>) -> Export {
    Export::bytes("sleep.csv", "text/csv", table.get())
}

fn read(copy: &Path, table: &RwSignal<String>, name: &str) -> String {
    let text = fs::read_to_string(copy);
    let _ = fs::remove_file(copy);
    match text {
        Ok(text) => {
            table.set(text);
            format!("Opened {name}")
        }
        Err(_) => format!("{name} is no text"),
    }
}
```

`Export::file` takes the path of a file instead, for content that is too large to hold in memory. `files::share_text` sends a text of up to 64 KiB, which is as much as Android takes. A longer one gets `FileError::TooLarge`, so share it as a file, with `files::share` and `Export::bytes("notes.txt", "text/plain", text)`. `folder` is [the app's own](#the-app-s-own-files).

Reading and writing happen on threads of their own. The answer comes after the call, and not at all when the part of the app that asked is gone. One request waits for the person at a time, and a second one meanwhile fails with `FileError::Busy`. The same happens to a save to a file that an earlier save still writes.

The place a person chooses can belong to an app that is slow or has no connection. Smudge sets no limit, because a slow service is no failure, so the answer can take as long as that app does. Let the person go on meanwhile, and do not make a page wait for it.

**Saving.** `Saved` means that the place the person chose took every byte. When that place belongs to another app, such as one that uploads its files to a service, that app goes on by itself, and Android does not say whether it gets to the end. The person can also choose a file they had before and replace it. When a write fails, Smudge deletes nothing at that place, because Android does not say for certain whether the file is new. `Unwritten { part_left: true }` says that a part of the file, or an empty one, can be there. Tell the person then.

Android can end the app while the screen of the system is open, or while the file is written. The next start finishes the save, and the app that has started afresh hears nothing of it. A file that is half written is finished however late that start comes. When its place cannot be reached, the starts after it try again for a day, and a later one tries once more. A save that had not begun to write is given up after a day, so that no old content appears by surprise. A file that somebody has changed meanwhile is left alone, and a newer save to the same file takes the place of the older one.

**Sharing.** The person chooses the app. Android does not say which one it was, or whether there was one, so the closure hears only of errors. When no app takes the type, the screen of the system says so itself. When the app has gone to the background before the screen could open, the closure gets `FileError::Unavailable`. The request is over once the screen opens, so another one can follow. The other app can read this one file and nothing else, until its screen closes. What it has read is its own from then on, and you cannot take it back.

**Opening.** The app gets a copy at the path you give, which appears once it is whole. It cannot read the original again later. Smudge counts the bytes and stops at the limit you name, whatever the file says of its size. A copy that fails leaves the file that was at the path before. Show `name` to the person if you like, and do not make a path of it, because whoever made the file chose it. Read the content with the same care. When Android has ended the app meanwhile, the choice is dropped, and the person starts again.

**What stays where.** A private copy of what you save lies in the folder `smudge-files` below the path that `activity.getNoBackupFilesDir()` gives, and one of what you share in the folder of the same name in the app's cache. Only the app can read them, and Android never copies them to a backup. A file that is being opened lies in the folder you chose.

| Copy | How long it stays |
|---|---|
| of a file to save | until it is saved, cancelled or failed, and at most until the first start after a day, which finishes a file that is half written |
| of a file to share | It can be read for a day. The first start of the app after that deletes it. |
| of a file being opened | until it is at your path, or has failed. It lies beside your path, and its name begins with `.smudge-`. |

When the app ends in the middle, its next start finishes the save or deletes the copy, as described above. Android can also empty the cache when the phone runs out of space, and the person can do so in the settings. That ends what you have shared, but no save.

On other systems `files::supported()` is `false` and each request fails with `FileError::Unsupported`. A desktop app gets paths from `files::FileDialog` or from a dialog library, as in [Opening a file picker](/guide/drag-and-drop#opening-a-file-picker). Android answers `DialogError::Unsupported` to the dialogs of `FileDialog`.

## The debug key

Android installs only signed apps, so the first build makes a key and later builds use it again. It lies in `cargo-smudge/debug.keystore` in your data directory, which is `~/.local/share` on Linux, and only you can read it. `android build` and `android run` sign every APK with it, with `--release` too, so it installs, but it is only for trying the app. Google Play does not accept it, and it is not one to give away. [Release your app](#release-your-app) needs a key of your own. A device refuses an update signed with another key. Uninstall the app first if you removed the key or build on another machine.

## Release your app

```sh
cargo smudge android release
```

This builds with the release profile and writes `target/android/signed/my-app.aab`, an app bundle for Google Play. With `--apk` it writes `my-app.apk` instead, for people who get the app from you. It takes `-p` and `--target` as `android build` does. Both are signed with a key that you make and keep, so read about the key first. A bundle also needs [`bundletool`](#make-the-release).

### What the key means

A phone installs an update only when it is signed with the same key as the app that is there. Who signs what depends on how people get your app:

- **From Google Play.** Two keys are at work. Google keeps the one that signs the app on the phones, the app signing key, and makes it for you unless you give it one. Your own key only proves to Google that a bundle comes from you, and is called the upload key. When you lose it, ask for a new one in the Play Console. Google can also [replace the app signing key](https://support.google.com/googleplay/android-developer/answer/9842756), but phones with an older Android keep the old one.
- **From you, as an APK.** Your key signs the app on the phones, and nobody can give you another one. Without it you can never update that app again. People have to remove it, which deletes its data, and install a new one. Keep a copy of the key and of its password in a safe place, before you give the first APK away.

An app from Google Play and an APK that you signed have different keys, so a phone does not update one with the other. When you want to offer both, the simple way is to give away the APK that Google signed. In the Play Console, open the latest releases and bundles of the app, choose the bundle, and download the signed, universal APK. You can also give Google your own key when you set up the signing for the app. Then keep that key as safe as one for APKs, because it signs the app on the phones.

Android also begins to ask who made an app that does not come from Google Play. As of December 2026, Google plans for 2027 that phones everywhere install an app only when a [verified developer](https://developer.android.com/developer-verification) has registered it, unless a person allows others in the settings or installs it with `adb`.

### Make the key

`keytool` is part of the JDK. It asks for a password and for your name, which becomes part of the certificate that everybody can read:

```sh
mkdir -p ~/keys
keytool -genkeypair -keystore ~/keys/my-app.p12 -alias release -keyalg RSA -keysize 4096 -validity 10000
```

Whoever has the key and its password can sign an app as you, and a project is copied, shared and published, so keep the file outside of it. `cargo smudge` makes no release key and does not copy it. It refuses:

- a key in the project or its workspace, in their repositories or behind a link in one of these, and one in a directory the build writes to
- a key in another repository around the project, such as one that holds your home directory, unless git says that it does not track the key
- a debug key, one whose certificate has ended or is not valid yet, and a file with more than one key
- a file with a second name, a hard link, because that one can lie in the project
- for a bundle, a key that Google Play does not take. It wants [RSA with 2048 bits or more](https://support.google.com/googleplay/android-developer/answer/9842756) and a certificate that is valid [past 22 October 2033](https://developer.android.com/studio/publish/app-signing#considerations)

### Make the release

| Variable | Content |
|---|---|
| `SMUDGE_ANDROID_KEY` | The path of the key. |
| `SMUDGE_ANDROID_KEY_PASSWORD` | The password of the key, for a build without a terminal. |
| `BUNDLETOOL` | The path of `bundletool-all-1.18.3.jar` from [the releases of `bundletool`](https://github.com/google/bundletool/releases). Only a bundle needs it, and the SDK does not have it. |

```sh
export BUNDLETOOL=~/tools/bundletool-all-1.18.3.jar
SMUDGE_ANDROID_KEY=~/keys/my-app.p12 cargo smudge android release
```

In a terminal, leave the password out. The command asks for it and does not show it, which is the safest way. On Windows it does not ask, so set the variable there.

Do not write the password before the command, because the shell keeps what you type in its history. An automated build sets the variable from its store of secrets. In a shell, `read` takes it without showing or keeping the line:

```sh
IFS= read -rs SMUDGE_ANDROID_KEY_PASSWORD
export SMUDGE_ANDROID_KEY_PASSWORD
SMUDGE_ANDROID_KEY=~/keys/my-app.p12 cargo smudge android release
unset SMUDGE_ANDROID_KEY_PASSWORD
```

The command opens the key and signs an empty file with it before it builds, so a wrong password or a key that cannot sign shows at once. It hands the password only to the tools that open the key, through their standard input. No argument, file or message holds it. Cargo and the build scripts of your dependencies get neither the password nor the path of the key. They run as the same user, though, so a malicious one could still look for the variable in the command that started it. When the command asks for the password, no variable holds it.

An APK goes through the same checks as every other one. For a bundle, the command has `bundletool` validate the bundle, makes the APKs that come from it, and checks the [pages](#_16-kb-pages) of their libraries. For both it checks that the signature is whole and comes from the key that it opened. When something is wrong, the last good file stays as it was.

Raise the [`version-code`](#set-up-an-app-you-have) with every release. Google Play takes each number only once, and a phone does not go back to a lower one.

## When it does not start

What the app prints with `println!` and `eprintln!`, an error that `main` returns, and the message of a panic go to Android's log under the tag `smudge`. `cargo smudge android run` prints them, and this shows them for an app that is installed already:

```sh
adb logcat -s smudge
```

A line of `println!` is there as information (`I`) and one of `eprintln!` as a warning (`W`). They show once the line ends. A long line comes in parts of 4000 bytes, and Android drops lines when an app prints thousands at once. A release build writes them too, and everybody who connects the phone to a computer can read them, so print nothing that belongs to the person. From the message of a panic, a release build leaves out what the app put together at run time.
