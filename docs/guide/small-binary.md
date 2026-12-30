# Shipping a small binary

<p class="lead">Two levers control how large a Smudge application ships: how the release is built, and the features the application turns off. Neither changes how the application is written.</p>

## The release profile

The default release profile builds quickly and runs quickly. A profile tuned for size builds the same application at under three fifths of the size. Set it through environment variables, without touching any manifest:

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=z \
CARGO_PROFILE_RELEASE_LTO=fat \
CARGO_PROFILE_RELEASE_PANIC=abort \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
CARGO_PROFILE_RELEASE_STRIP=true \
cargo build --release
```

Or put the same settings in the workspace's `Cargo.toml`:

```toml
[profile.release]
opt-level = "z"
lto = "fat"
panic = "abort"
codegen-units = 1
strip = true
```

| Setting | What it does | What it costs |
|---|---|---|
| `opt-level = "z"` | Optimizes for size instead of speed. | The generated code runs slower than at the default `opt-level = 3`. |
| `lto = "fat"` | Optimizes across crate boundaries at link time, which lets the linker drop code no call path reaches. | Builds take longer. |
| `codegen-units = 1` | Hands the optimizer the whole build in one unit instead of sixteen, so it sees more of the program at once. | Builds take longer. |
| `panic = "abort"` | Ends the process at once when a panic happens, and drops the unwinding landing pads from the application's own code. | A panic cannot be recovered from, so [`catch_error`](./dynamic-content#when-part-of-the-view-fails) has no effect, and destructors on the panicking call stack do not run. |
| `strip = true` | Removes symbol tables and debug information from the binary. | Backtraces lose their symbol names. |

On the `lists` example (see [Measured sizes](#measured-sizes)), these settings took the stripped binary from 13,665,368 to 8,472,336 bytes.

### Android

The app that `cargo smudge android new` makes builds for size as well, except for the crates that run for every frame:

```toml
[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"

[profile.release.package]
smudge-android.opt-level = 3
smudge-core.opt-level = 3
smudge-cpu.opt-level = 3
smudge-text.opt-level = 3
taffy.opt-level = 3
```

This took its `arm64` library from 4,360,880 to 4,055,248 bytes, compared with `opt-level = 3` for everything and measured on 2026-12-24. A frame takes nearly as many instructions as before: four scenes changed by less than 2 percent, counted on the desktop. With `opt-level = "s"` for every crate, a list of text rows took 74 percent more.

Compressed with gzip, which is close to what a phone downloads, its APK has about 2.2 MB. Smudge builds this app for every change and refuses a change that makes the library or the compressed APK more than 2 percent larger, unless the new size is recorded with a reason.

To see how fast your app starts, end it with `adb shell am force-stop <id>` and start it with `adb shell am start -W <id>/dev.smudge.SmudgeActivity`. Android prints the time until the window showed as `TotalTime`. Smudge writes one line for each process into the log, such as `first content after 213 ms`, when it has handed the first picture of the app to Android. That time counts from the start of the process, so it leaves out what Android did before. The picture is on the screen a little later, once Android has drawn it.

An app that you already have can take the same lines. In a workspace they belong in the `Cargo.toml` at its root, because cargo reads profiles only there. The desktop build of the app uses them too.

### WebAssembly

On the web, use the same profile with `strip = "debuginfo"` in place of `strip = true`, then run `wasm-opt` on the module that `wasm-bindgen` generates:

```sh
wasm-opt -Oz --reorder-functions-by-name my-app_bg.wasm -o my-app_bg.wasm
```

The last flag sorts the functions by name, which puts similar ones next to each other, so the module compresses better. `strip = true` removes those names, and also the list of WebAssembly features the module uses, without which `wasm-opt` refuses it. `wasm-opt` leaves the names out of the module it writes, so keeping them for the build adds nothing to the download.

These are the sizes of the repository's `web_boxes` example with the size profile, measured on 2026-12-23 with Rust 1.100.1, `wasm-bindgen` 0.2.129, Binaryen 123, `gzip -n -9` and `brotli -q 11 -w 24`:

| `strip` | `wasm-opt` | Bytes | Gzip bytes | Brotli bytes |
|---|---|---:|---:|---:|
| `true` | not run | 3,716,024 | 1,921,521 | 1,668,087 |
| `"debuginfo"` | not run | 4,883,505 | 2,095,207 | 1,764,139 |
| `"debuginfo"` | `-Oz --reorder-functions-by-name` | 3,526,797 | 1,885,485 | 1,665,889 |

## The smallest build

One command goes further than the size profile. It needs [rustup](https://rustup.rs) and a nightly toolchain with the source of the standard library, and names the command that installs them when they are missing:

```sh
cargo smudge build --profile minimal
```

It takes the other options of `cargo build`, such as `--bin` and `--features`, and changes no manifest. On top of the size profile it does this:

| Setting | What it does | What it costs |
|---|---|---|
| `-Z build-std` | Compiles the standard library with the app, for size and without the parts that nothing uses. | Needs the nightly toolchain, and the first build takes longer. |
| `-Z build-std-features=optimize_for_size` | Takes the smaller ways of the standard library to sort, to search and to write numbers. | Sorting a long list of numbers takes about three times as long, 4 ms in place of 1.4 ms for 100,000 of them. Lists of texts take the same time. |
| `panic = "immediate-abort"` | Leaves out the messages of panics and the code that prints them. | A panic ends the app at once and says nothing. |
| `-C force-unwind-tables=no` | Leaves out the tables that describe the stack. | Debuggers, profilers and crash reports cannot walk the stack. |

The flags are unstable, so the command always uses the same toolchain, `nightly-2026-11-14`. Because the build names its target, the program is in `target/<target>/release`, such as `target/x86_64-unknown-linux-gnu/release`. The command is only for releases. `cargo build` and `cargo smudge dev` keep their panic messages.

It takes about a fifth from the dialog of [Size budgets](#size-budgets) with the default features, and a quarter with system fonts alone.

## One file for any Linux

A program for Linux normally needs the C library of the machine it runs on, in the version it was built with or a later one. This command builds one file that needs no library at all, so it runs on every distribution for its processor, old or new:

```sh
cargo smudge build --static
```

The program is in `target/x86_64-unknown-linux-musl/release`. It carries the C library [musl](https://musl.libc.org) and opens its windows on Wayland and on X11, as every other build does. The command takes the other options of `cargo build` and builds in release. Once the program is built, the command checks that it needs no library and no loader, and fails otherwise. It also names the libraries that a dependency would ask for while the program runs, because it would never get them.

Rust needs its files for this target. The command downloads nothing itself. When they are missing, it stops and names the command that adds them:

```sh
rustup target add x86_64-unknown-linux-musl
```

Together with `--profile minimal`, it builds [the smallest program](#the-smallest-build), and the nightly toolchain needs the target as well. For computers with an ARM processor, name the other target:

```sh
cargo smudge build --static --target aarch64-unknown-linux-musl
```

The linker comes with the Rust toolchain, so a build for another processor needs no more than its target. It packs the addresses that a program for `x86_64` corrects in itself at its start, which takes three to four percent from the file. Smudge has no C code. The machine you build on still needs its own linker, `cc`, as for every Rust program, because cargo runs build scripts and macros there. When a dependency of your app compiles C code for the program, it needs a C compiler for musl and says so. The command takes no compiler flags from the configuration files of cargo, which are often for another linker. Flags in `RUSTFLAGS` count, and `RUSTFLAGS="-Clinker=my-linker"` chooses another linker, which then packs nothing.

What a static program cannot do follows from one rule: it cannot load a library while it runs.

| What | In a static program |
|---|---|
| [`gpu`](/reference/features) | Does not compile, because the graphics driver is a library of the machine. The CPU renderer draws every window. |
| `hot-reload` and `dev` | Do not compile, because each patch is a library. Use them in the development build. |
| [`system-fonts`](#system-fonts) | Finds [the fonts that the text lacks](#fonts-of-the-machine), without fontconfig, which is a library. Alone, it does not compile, so keep `bundled-fonts` or `app-fonts` on. |
| Users from a directory service | musl reads `/etc/passwd` and asks no other service. Smudge itself takes the folders of the user from `HOME` and the `XDG` variables. |

The clipboard, input methods, screen readers, and the colors and settings of the desktop work as in every other build.

These are the sizes of the dialog of [Size budgets](#size-budgets) with the default features, measured on 2026-12-30:

| Build | `x86_64` bytes | `aarch64` bytes |
|---|---:|---:|
| `--static`, with the size profile | 8,349,192 | 7,275,208 |
| `--static --profile minimal` | 6,713,664 | 5,760,272 |

The first window shows as fast as in the dynamic build, and the app takes about as much memory. Frames that change a lot of text take longer, because the memory allocator of musl is slower. In six scenes of the repository's benchmark, the median frame took between the same time and 1.5 times as long. A label grid whose texts all change went from 2.9 to 3.2 ms, and a growing transcript in Markdown from 0.12 to 0.18 ms. An app that needs the speed sets an allocator of its own, here the one of the crate `mimalloc`. It is written in C, so the build needs a C compiler for musl:

```rs
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
```

Smudge opens the `x86_64` build on Wayland and on X11 for every change, and checks that it loads no library from its start to its end. The `aarch64` build passed the same steps in an emulator on 2026-12-29, and no change is checked on it. It runs at a fixed address, because Rust makes no other static program for that target.

### Fonts of the machine

The bundled fonts have no Chinese, Japanese, Korean or Arabic characters and no emoji. An app that shows them turns on `system-fonts` beside `bundled-fonts`, or [registers a font](./text-and-input#your-own-fonts) that has them.

With `system-fonts`, the bundled fonts and those that the app registers still come first. The first character that they lack, or the first family that a style names and they do not have, starts a thread that reads the font folders once. These are `fonts` in `$XDG_DATA_HOME` or `~/.local/share`, in each folder of `$XDG_DATA_DIRS`, in `/usr/local/share` and in `/usr/share`, and `~/.fonts`. No frame waits for it. The text shows the box of a missing character, or the bundled face, until the font is there, and then only the text that lacked something is laid out again. An app that lacks nothing starts no thread and reads no folder.

The feature adds 53,088 bytes to the static dialog, and 33,920 with the minimal profile. Measured on 2026-12-29 on a machine with 590 font faces, a Chinese font was there 16 ms after the first character that needed it, and 135 ms after it when the files had to come from the disk.

Chinese, Japanese and Korean fonts draw many of the same characters in different shapes. The font is chosen for the language that the app shows, when it [names its languages](./localization), then for the locale in `LC_ALL`, `LC_CTYPE` or `LANG`, and otherwise in the order simplified Chinese, Japanese, traditional Chinese and Korean.

Three things differ from a build with fontconfig:

- The rules of fontconfig do not count, such as a preferred font or a replacement for a family that is not installed.
- Generic families such as `SystemUi` stay with the bundled fonts, because the desktop's choice is one of these rules.
- `TextSystem::prefer_family` takes a family of the machine only after a text showed it. `TextSystem::family_names` starts to read the folders, and a binding that calls it runs again with the whole list.

## Fast debug builds

A debug build of Smudge draws slowly, because nothing in it is optimized. These lines in the `Cargo.toml` at the root of the workspace optimize the crates that run for every frame, and leave your own code as it is:

```toml
[profile.dev.package]
smudge-core.opt-level = 2
smudge-cpu.opt-level = 2
smudge-text.opt-level = 2
taffy.opt-level = 2
parley.opt-level = 2
parley_engine.opt-level = 2
harfrust.opt-level = 2
skrifa.opt-level = 2
read-fonts.opt-level = 2
tiny-skia.opt-level = 2
tiny-skia-path.opt-level = 2
hashbrown.opt-level = 2
```

Measured on 2026-12-29, a frame that lays out 300 changed labels went from 52.5 to 6.6 ms, and one that scrolls 1,000 rows from 6.7 to 0.9 ms. A rebuild after a change to the app took 0.9 s with and without them. The first build takes longer.

## The opt-out features

Besides `window`, three features are on by default, and they exist mostly so an application can leave them out: `a11y`, `bundled-fonts` and [`grid`](#grid). The feature set lives in the application's dependency on `smudge`, because a command line flag can turn a dependency's features on but cannot turn its default features off. These are the configurations with and without the first two:

```toml
# The defaults.
smudge = { version = "0.8" }
```

```toml
# a11y off.
smudge = { version = "0.8", default-features = false, features = ["window", "bundled-fonts"] }
```

```toml
# bundled-fonts off, system-fonts on.
smudge = { version = "0.8", default-features = false, features = ["window", "a11y", "system-fonts"] }
```

```toml
# Both off, system-fonts on.
smudge = { version = "0.8", default-features = false, features = ["window", "system-fonts"] }
```

Only the first of them has grid layout. Add `"grid"` to the features of another one when the application uses it.

An application that ships its own fonts can use them as its only source, with `app-fonts` in place of `system-fonts` in either of the last two, as [`app-fonts`](#app-fonts) describes:

```toml
# bundled-fonts off, the application's own fonts on.
smudge = { version = "0.8", default-features = false, features = ["window", "a11y", "app-fonts"] }
```

A headless application, one that drives `App` without a window, leaves out `window` and keeps a font feature:

```toml
smudge = { version = "0.8", default-features = false, features = ["bundled-fonts"] }
```

An application for Linux that only runs on Wayland names `wayland` in place of `window`, as [`wayland`](#wayland) describes:

```toml
smudge = { version = "0.8", default-features = false, features = ["wayland", "bundled-fonts"] }
```

One that only runs on X11 names `x11` instead, as [`x11`](#x11) describes:

```toml
smudge = { version = "0.8", default-features = false, features = ["x11", "bundled-fonts"] }
```

An application that wants these switchable at build time forwards the features through its own:

```toml
[dependencies]
smudge = { version = "0.8", default-features = false, features = ["window"] }

[features]
default = ["a11y", "bundled-fonts", "grid"]
a11y = ["smudge/a11y"]
bundled-fonts = ["smudge/bundled-fonts"]
grid = ["smudge/grid"]
system-fonts = ["smudge/system-fonts"]
app-fonts = ["smudge/app-fonts"]
```

With this manifest, `cargo build --release` builds the defaults, `--no-default-features --features bundled-fonts` leaves out `a11y`, `--no-default-features --features system-fonts` leaves out both and finds the machine's fonts instead, and `--no-default-features --features app-fonts` leaves out both and draws with the fonts the application registers. Each of these also leaves out `grid`, unless the command names it. A plain `--no-default-features` leaves no font source, so it fails to build on purpose: nothing could draw text.

### `wayland`

The windows of `window`, on Linux and the BSDs for Wayland alone, new in 0.8. That takes 663,040 bytes from the dialog of the [size budgets](#size-budgets) with its default features. What is lost: the application does not start where there is only an X server. Started there, `run` returns an error that names the feature it needs. On Windows, macOS, Android and the web, `wayland` is the same as `window`.

`window` includes `wayland` and adds X11, and it is on by default, so the dependency needs `default-features = false`. Cargo joins the features that all crates of a build ask for. When a library that the application depends on asks for `window`, the application gets X11 again. `a11y`, `gpu`, `devtools` and `hot-reload` ask for no window system, so an application adds the ones it needs beside `wayland`, such as `features = ["wayland", "a11y", "bundled-fonts"]` to keep the support for screen readers. To see whether something brings X11 back, look for `x11rb` in the output of `cargo tree`.

### `x11`

The windows of `window`, on Linux and the BSDs for X11 alone, new in 0.8. The application then compiles no Wayland crate, which takes 1,203,712 bytes from the same dialog. In a Wayland session it runs on the X server that the compositor brings, as programs without Wayland support do. Where there is no X server, `run` returns an error that says so. What is lost is what only Wayland has: locking the session, blurring what is behind a window, and the module `smudge::window::wayland`. On Windows, macOS, Android and the web, `x11` is the same as `window`.

`a11y`, `gpu`, `devtools` and `hot-reload` work beside `x11` as well. With `gpu`, a window that asks for the GPU renderer starts the Vulkan drivers of the machine, and these load the libraries of X11 and Wayland on their own, whichever of the two the application was built for. A window on the CPU renderer, which is the default, starts no driver. The dependency needs `default-features = false` here too, and a library that asks for `window` or `wayland` brings Wayland back. To see whether something does, look for `wayland-client` in the output of `cargo tree`.

### `a11y`

The accessibility projection that screen readers read. Without it, the build drops the code that talks to the platform's accessibility APIs. On Linux, the feature costs 581,208 bytes on the default release profile and 261,488 on the size profile. On the BSDs it costs more, because it brings a D-Bus client of its own there. What is lost: a screen reader can no longer see, read or operate the interface. Keyboard navigation still works, without narration. Leave it off only where no assistive tool will ever connect, such as a dedicated appliance build.

On Android it costs less: 348,744 bytes in the arm64 library of the app that `cargo smudge android new` makes, measured on 2026-12-24 in its release build.

### `bundled-fonts`

The five embedded font faces, Noto Sans in regular, bold, italic and bold italic, and Noto Sans Mono, that make text layout produce the same result on every machine. With the feature off, the application needs another font source: the machine's fonts through `system-fonts`, or its own through `app-fonts`.

Replacing the embedded faces with system font discovery saves 1,845,832 bytes on the default release profile and 1,843,272 on the size profile. What is lost: determinism. Layout wraps and breaks lines for whichever faces the host has, so text settles differently on machines with different fonts, and a machine without a face that covers the application's text draws missing glyphs.

System fonts are found on Linux, FreeBSD, Windows, Android and Apple platforms. Elsewhere, the web included, `system-fonts` finds nothing. A [static program](#fonts-of-the-machine) on Linux only looks for what its own fonts lack. An application there keeps `bundled-fonts` or `app-fonts` on, and a build that relies on system fonts alone fails.

### `system-fonts`

Discovery for the fonts installed on the machine. Adding it on top of the bundled faces costs 105,464 bytes on the default release profile and 93,704 on the size profile, a small fraction of what the five embedded faces cost. Turn it on together with `bundled-fonts` when the application should use the fonts the user has installed, with the bundled faces as the fallback. Discovery only makes the installed fonts available: text keeps the bundled sans by default, and uses the host's interface font where its style names the `SystemUi` family, as [Text and input](./text-and-input#fonts) describes. Turn it on instead of `bundled-fonts` only when the host is known to carry suitable faces.

### `app-fonts`

Makes the fonts the application registers itself, as [Text and input](./text-and-input#your-own-fonts) describes, its font source, so the build needs neither the bundled faces nor the machine's. The feature adds no code: the binary carries the font files the application embeds instead of the five bundled faces, which suits the web best, where it is the only alternative to them.

The first family the application registers becomes the font of the sans serif, system UI and monospace families, so text in the default style and monospace text draw in it without naming it. Text draws nothing until a font is registered, so register the fonts before the window opens. If non-empty text is laid out first, Smudge warns once on stderr (native) or in the browser console (web), naming `TextSystem::register_font` and pointing to the Fonts guide. The devtools Inspector lists the available families in its Text section. What is lost: the bundled faces' coverage. Characters the application's fonts have no glyph for draw as missing.

### `grid`

Grid layout: the `grid` container, `Display::Grid`, and `display: grid` in stylesheets. Without it, code that uses them does not compile, and a stylesheet that names it is reported. Rows, columns, wrapping, block layout and everything else stay. The `markdown` feature brings grid layout along, because its tables need it.

An app that `cargo smudge android new` makes leaves it out, which takes 160,248 bytes from its `arm64` library, measured on 2026-12-24 with the [profile it gets](#android). Its `Cargo.toml` says how to turn it on.

## Measured sizes

The numbers above are stripped release binaries of the repository's `lists` example, drawn by the CPU renderer and built as an application of its own that depends on `smudge`. They were measured on 2026-12-30 for `x86_64-unknown-linux-gnu`, with Rust 1.101.0 (`4fe83d837`) and the mold 2.40.4 linker. No row has grid layout, which the example does without.

| Feature set | Flags | Default release profile | Size profile |
|---|---|---:|---:|
| Defaults (`a11y` and `bundled-fonts` on) | none | 13,665,368 | 8,472,336 |
| `a11y` off | `--no-default-features --features bundled-fonts` | 13,084,160 | 8,210,848 |
| `bundled-fonts` off, `system-fonts` on | `--no-default-features --features a11y,system-fonts` | 11,819,536 | 6,629,064 |
| Both off, `system-fonts` on | `--no-default-features --features system-fonts` | 11,239,152 | 6,367,560 |
| Defaults and `system-fonts` | `--features system-fonts` | 13,770,832 | 8,566,040 |

Build the example this way rather than with `cargo build --example lists` inside the repository. An example also gets the development dependencies of its package, and those of `smudge` turn `bundled-fonts` on, whatever features the command names.

To reproduce a row, create the application next to a checkout of the repository, with the example's source and the repository's lockfile:

```sh
cargo new lists-size
cd lists-size
cp ../smudge/crates/smudge/examples/lists.rs src/main.rs
cp -r ../smudge/crates/smudge/examples/lists src/
cp ../smudge/Cargo.lock .
```

Add the `[dependencies]` and `[features]` of the forwarding manifest [above](#the-opt-out-features) to its `Cargo.toml`, with `path = "../smudge/crates/smudge"` in place of the version and without `grid` in `default`. Then check the features a row resolves to, and build it with the same flags. This is the row with both off:

```sh
cargo tree -e normal -f '{p} {f}' --no-default-features --features system-fonts | grep -E 'smudge-(text|platform) '
cargo build --release --no-default-features --features system-fonts
strip -o lists target/release/lists-size
stat -c %s lists
```

The first command lists the features of `smudge-text`, which name the font sources, and those of `smudge-platform`, which include `a11y` when it is on. In this row they are `system-fonts` alone, and `window` with the features it consists of. The release profile strips debug information but keeps the symbol table, so the binary is stripped before it is measured. For the size-profile column, set the environment variables from the top of this page for the build.

### SVG on WebAssembly

Adding `image-svg` to a headless wasm image loader increased the stripped module by **702,798 bytes uncompressed** and **239,540 bytes with gzip**. These measurements were taken on 2026-12-03 with Rust 1.100.1 (`20ddd0171`), LLVM 23.1.5, and the `wasm32-unknown-unknown` target.

| Feature set | Cargo `.wasm`, bytes | Cargo `.wasm`, gzip bytes | Web `.wasm`, bytes | Web `.wasm`, gzip bytes |
|---|---:|---:|---:|---:|
| `bundled-fonts,image` | 867,584 | 289,136 | 513,005 | 209,582 |
| `bundled-fonts,image,image-svg` | 1,570,382 | 528,676 | 1,174,079 | 454,902 |
| SVG increase | 702,798 | 239,540 | 661,074 | 245,320 |

Both builds disabled default features, kept `bundled-fonts` enabled, and omitted `window`. The same temporary example exported a `wasm-bindgen` function taking caller-supplied bytes and an optional SVG size. It created an `App` with a panel, started the load inside `App::configure`, advanced four frames, and returned image dimensions and a pixel checksum or loading state. With `image-svg` enabled, a supplied size selected `load_svg_bytes`; otherwise it used `load_image_bytes`. The raster path remained reachable in both builds, so the SVG build did not replace the baseline PNG decoder. The export kept the loading and decoding code reachable without executing the probe.

The Cargo modules used `opt-level=z`, fat LTO, `panic=abort`, one codegen unit, and `strip=true`, the size profile described above. The build command for the temporary `svg_size_probe` example was:

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=z \
CARGO_PROFILE_RELEASE_LTO=fat \
CARGO_PROFILE_RELEASE_PANIC=abort \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
CARGO_PROFILE_RELEASE_STRIP=true \
cargo build --release --target wasm32-unknown-unknown \
  -p smudge --example svg_size_probe --no-default-features \
  --features bundled-fonts,image
```

The second build changed only the feature list to `bundled-fonts,image,image-svg`. Each Cargo artifact was copied before the next build. The Web columns measure only the resulting wasm module after `wasm-bindgen 0.2.129 --target web`, not its generated JavaScript or TypeScript files. All gzip columns use `gzip 1.15 -n -9`, which omits the original filename and timestamp. No `wasm-opt` pass was applied. The SVG dependency graph used resvg and usvg 0.50.0 without their text, system-font, or raster-image features.

These are retained-code measurements of a minimal loader, not a prediction of a complete application's download size. The panel did not draw text, so enabling `bundled-fonts` did not force all font and text code to survive linking. Existing rendering code, fonts, assets, and the application's reachable SVG operations can change both absolute sizes and the incremental cost. The probe was compiled and processed, not run.

### WebP and ICO on WebAssembly

The same setup measured the raster formats `image-webp` and `image-ico` on 2026-12-03, with a temporary example that passes caller-supplied bytes to `load_image_bytes`. Each build added one feature to `bundled-fonts,image`. The ICO decoder adds little because it reuses the PNG decoder for PNG entries and reads bitmap entries itself.

| Feature set | Cargo `.wasm`, bytes | Cargo `.wasm`, gzip bytes | Web `.wasm`, bytes | Web `.wasm`, gzip bytes |
|---|---:|---:|---:|---:|
| `bundled-fonts,image` | 867,563 | 289,392 | 512,998 | 209,576 |
| `bundled-fonts,image,image-webp` | 1,009,735 | 338,769 | 647,077 | 258,025 |
| `bundled-fonts,image,image-ico` | 870,336 | 290,255 | 515,589 | 210,806 |
| WebP increase | 142,172 | 49,377 | 134,079 | 48,449 |
| ICO increase | 2,773 | 863 | 2,591 | 1,230 |

### Languages

`locale` is off by default, and turning it on adds nothing by itself. An app
pays for the code when it writes its first text with it, and then for each
language that it names. The dialog of the [size budgets](#size-budgets) with
`system-fonts` alone, with seven texts in each language and every kind of
format in use:

| Languages | Added bytes | Added gzip bytes |
|---|---:|---:|
| None, with the feature on | 16 | 14 |
| One | 46,520 | 24,617 |
| Two | 48,120 | 25,347 |
| Five | 56,904 | 27,827 |

This was measured on 2026-12-29 with the size profile. The names and patterns
of a language take between one and four kilobytes. See
[Languages and formats](./localization).

### Syntax highlighting

`syntax-highlighting` is off by default. It turns on `markdown`, which
leaves the grammar engine out on its own. In a release probe that highlighted
runtime input, the engine and its grammars added 3,178,184 bytes to
stripped native `lists` and 2,746,891 bytes to a standalone wasm module.
Leave it off if you only need plain monospace code. Fenced code and the
standalone viewer still scroll, wrap where requested, select and copy.

## Inspecting a binary

`cargo smudge inspect` says how the system starts a program and which libraries it can reach. It reads any ELF file, which is what Linux, the BSDs and Android run, on every system `cargo smudge` runs on.

```sh
cargo smudge inspect target/release/my-app
```

```text
ELF type:       pie
interpreter:    /lib64/ld-linux-x86-64.so.2
needed:         libc.so.6, libgcc_s.so.1, libm.so.6
embedded names: libfontconfig.so.1
load alignment: 0x1000 (every PT_LOAD)
```

| Line | What it says |
|---|---|
| `ELF type` | `pie`, `static-pie` or `exec` for a program, `shared-object` for a library, and `unknown` for anything else. |
| `interpreter` | The loader that starts the program, or `none` when it needs no loader. |
| `needed` | The libraries the loader maps before the program starts. It does not start on a machine without one of them. |
| `embedded names` | Other library names in the program, which it may open while it runs. A name alone does not say that the program opens the library. |
| `load alignment` | The alignment of the parts of the file that are mapped into memory. |

## Size budgets

Smudge builds a small dialog with a label, a text input and two buttons for every change, with the size profile above. The repository keeps its source in `tests/consumers/entry-dialog`. It refuses a change that makes the dialog more than 2 percent larger, or that makes it reach another library, unless the new numbers are recorded with a reason in `tests/consumers/size-budget.toml`. These are the sizes for `x86_64-unknown-linux-gnu`, and for `x86_64-unknown-linux-musl` in the static rows, measured on 2026-12-30 with its own linker and Rust 1.101.0, or `nightly-2026-11-14` for the minimal profile:

| Feature set | Bytes | Gzip bytes |
|---|---:|---:|
| Defaults (`a11y`, `bundled-fonts` and `grid` on) | 8,537,000 | 4,120,539 |
| `system-fonts` alone | 6,272,584 | 2,918,146 |
| Defaults, with [`--profile minimal`](#the-smallest-build) | 6,840,880 | 3,482,600 |
| `system-fonts` alone, with `--profile minimal` | 4,657,968 | 2,317,213 |
| Defaults, with [`--static`](#one-file-for-any-linux) | 8,349,192 | 4,162,212 |
| Defaults, with `--static --profile minimal` | 6,713,664 | 3,516,172 |

This command, run in a checkout of the repository, prints the numbers of the current code, except for the third row, which has no limit:

```sh
CI=1 cargo test -p cargo-smudge --test native_size -- --nocapture
```

The dialog with the default features splits into these crates, in bytes of their symbols. Each symbol counts toward the crate its name starts with, so generic code that a crate uses counts toward the crate that defines it. The bundled font faces, the unwind tables and the relocations have no symbols and are not in the table.

| Crate | Bytes |
|---|---:|
| `smudge-core` | 616,357 |
| `smudge-platform` | 532,354 |
| `core` | 409,868 |
| `harfrust` | 332,476 |
| `tiny-skia` | 251,637 |
| `kbvm` | 250,093 |
| `wayland-client` | 221,699 |
| `read-fonts` | 210,612 |
| `taffy` | 183,786 |
| `std` | 181,385 |
| `smudge-text` | 171,453 |
| `skrifa` | 159,803 |
| `encoding_rs` | 154,267 |
| `alloc` | 124,798 |
| `smudge-cpu` | 119,236 |
| `hashbrown` | 102,855 |

On Linux the application talks to Wayland and X11 itself and loads no library of either. That is why the crates for their protocols and for keymaps are in the table. An application for one of the two leaves out what only the other needs, as [`wayland`](#wayland) and [`x11`](#x11) describe. With the feature `gpu` the application uses `libwayland-client.so.0` on Wayland and `libxcb.so.1` for a window on X11 that the GPU draws, because graphics drivers ask for them.

To list the crates of your own app, build it with `strip = false` and sum its symbols:

```sh
nm -S -C target/release/my-app | awk 'NF >= 4 && $3 !~ /[bB]/ {
    name = $4; gsub(/^[<&(*]+/, "", name); split(name, part, /::|[<>]/)
    size[part[1]] += strtonum("0x" $2)
} END { for (name in size) print size[name], name }' | sort -rn | head -20
```

## A complete dialog tool

The repository also has a whole app that is meant to be small: a dialog tool for shell scripts, in `tests/consumers/dialog`. It shows messages and questions, asks for text, passwords, dates, numbers, colors and whole forms, lets the user choose from a list, and shows the progress of a task. The answer goes to the standard output, and the exit code tells whether the dialog was accepted, canceled or out of time. This builds it as one file that loads no library:

```sh
cd tests/consumers/dialog
cargo smudge build --static --profile minimal
cp target/x86_64-unknown-linux-musl/release/smudge-dialog ~/.local/bin/
smudge-dialog --help
```

A script then uses it like this:

```sh
smudge-dialog --question "Delete the old backups?" && rm -r old
name=$(smudge-dialog --entry --text "Your name")
ls | smudge-dialog --list --multiple --text "Files to pack"
```

These are its sizes for `x86_64`, measured on 2026-12-30. The repository checks the first, the second and the fourth for every change, as it does for the small dialog above:

| Build | Bytes | Gzip bytes |
|---|---:|---:|
| `cargo build --release`, with the size profile | 8,922,912 | 4,277,080 |
| `--static`, with the size profile | 8,685,960 | 4,319,878 |
| The same with `system-fonts` beside the bundled fonts | 8,738,728 | 4,346,907 |
| `--static --profile minimal` | 6,944,704 | 3,636,606 |
| The same with `system-fonts` beside the bundled fonts | 6,978,688 | 3,656,902 |

The calendar has its names and its order in English. With the feature `locale` and five languages it follows the language of the user, which adds 13,344 bytes to the smallest build and 15,552 to the static one with the size profile.

On a virtual screen, the smallest build showed the first frame of a message or a text input 5 to 6 ms after its start on Wayland, and 7 to 13 ms on X11. A list of 10,000 lines from the standard input, the calendar and the color chooser took 8 to 16 ms. A shown dialog uses between 4.5 and 8 MB of memory, of which 1.1 to 4.5 MB are its own and the rest is the program file. It has four threads on Wayland and three on X11, and takes no processor time while nothing changes.

This is what the bytes of the smallest build are. The rows of Wayland, X11 and screen readers were measured by building the tool without the part. The faces count as they are, and the rest adds up the symbols:

| Part | Bytes |
|---|---:|
| The five bundled font faces | 1,928,320 |
| Windows on Wayland | 825,152 |
| Windows on X11 | 502,464 |
| Screen reader support (`a11y`) | 198,144 |
| `smudge-core` | 711,644 |
| `core`, `alloc`, `std` and `hashbrown` | 542,789 |
| Shaping and reading fonts: `harfrust`, `read-fonts`, `skrifa`, `parley` and `fontique` | 853,911 |
| `smudge-text`, `smudge-cpu` and `smudge-widgets` | 418,847 |
| `tiny-skia` | 269,064 |
| Relocations | 2,536 |
| The dialog tool itself | 29,029 |

The rows overlap in places, because the standard library also counts in the rows of Wayland, X11 and screen readers, so they do not add up to the whole.

## How small an app can be

This is what the bytes of the small dialog are in its smallest form, one static file with the default features and the minimal profile, measured on 2026-12-30. Each byte counts once:

| Part | Bytes |
|---|---:|
| The five bundled font faces | 1,928,320 |
| Reading, shaping and laying out text: `harfrust`, `read-fonts`, `skrifa`, `parley`, `fontique` and `smudge-text` | 1,065,629 |
| Widgets, layout, stylesheets and state: `smudge-core`, `smudge-widgets` and `taffy` | 819,054 |
| The standard library, with the vectors, maps and sorts of all other crates | 579,687 |
| Windows: `smudge-platform` | 514,904 |
| Drawing: `smudge-cpu` and `tiny-skia` | 380,747 |
| Constants and texts without a name | 349,365 |
| The protocols of Wayland and X11 | 333,727 |
| Keyboard layouts: `kbvm` | 240,304 |
| Old encodings, which input methods on X11 use: `encoding_rs` | 151,755 |
| Tables of addresses | 110,488 |
| The C library `musl` | 87,952 |
| Screen readers: `accesskit` and the tree for them | 82,798 |
| Pictures in fonts: `png` and its compression | 57,402 |
| Everything else | 9,780 |
| Total | 6,711,912 |

A script in the repository makes this table for any program that keeps its symbols:

```sh
cd tests/consumers/entry-dialog
cargo smudge build --static --profile minimal --config profile.release.strip=false
../size-areas.py --data ../../../crates/smudge-text/assets/fonts \
    target/x86_64-unknown-linux-musl/release/consumer-entry-dialog
```

With `--crates` it lists the crates, and with `--symbols smudge_core` the functions and constants of one.

These are the choices of an app that make this dialog smaller, each measured alone:

| Choice | Bytes saved | What is gone |
|---|---:|---|
| One font face of its own through [`app-fonts`](#app-fonts), here Noto Sans Regular | 1,537,920 | Bold, italic and monospace letters of their own shape |
| [`x11`](#x11) alone | 838,464 | Windows on a desktop that has only Wayland |
| [`wayland`](#wayland) alone | 502,432 | Windows on a desktop that has only X11 |
| Without [`a11y`](#a11y) | 197,952 | Screen readers |
| Without [`grid`](#grid) | 126,656 | Grid layout, which this dialog does not use |

With one face, for Wayland alone, and without screen readers and grid layout, it has 4,349,024 bytes. The rest is what every window with text needs.

See [Cargo features](/reference/features) for the complete feature tables of every crate.
