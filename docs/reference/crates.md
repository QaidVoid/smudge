# Crates

<p class="lead">Smudge is a workspace of small crates with one job each. Most applications depend on `smudge` alone, which re-exports the rest.</p>

| Crate | What it holds | API |
|---|---|---|
| [`smudge`](https://crates.io/crates/smudge) | The facade: re-exports, the prelude, and the examples. | [docs.rs](https://docs.rs/smudge) |
| [`smudge-core`](https://crates.io/crates/smudge-core) | The widget tree, reactive signals, style, layout, paint, damage tracking and the headless `App`. No window, GPU or rasterizer dependency. | [docs.rs](https://docs.rs/smudge-core) |
| [`smudge-text`](https://crates.io/crates/smudge-text) | Fonts, text layout, the label, rich text, the text input and the text area. | [docs.rs](https://docs.rs/smudge-text) |
| [`smudge-widgets`](https://crates.io/crates/smudge-widgets) | Containers, the button, the image, the scroll view, split panes, the virtual lists, the canvas, form controls, tabs, menus, tooltips, dropdowns, comboboxes, the command palette, calendars and date fields, trees, tables, charts, the terminal, separators, hyperlinks, the color picker and the window frame. | [docs.rs](https://docs.rs/smudge-widgets) |
| [`smudge-image`](https://crates.io/crates/smudge-image) | Loads encoded images into reactive sources. | [docs.rs](https://docs.rs/smudge-image) |
| [`smudge-locale`](https://crates.io/crates/smudge-locale) | Texts in several languages, and formats for numbers, dates and times. | [docs.rs](https://docs.rs/smudge-locale) |
| [`smudge-markdown`](https://crates.io/crates/smudge-markdown) | Markdown rendered from a source that grows while it shows, views of code and of its changes, and a code editor. | [docs.rs](https://docs.rs/smudge-markdown) |
| [`smudge-devtools`](https://crates.io/crates/smudge-devtools) | Devtools drawn over a running app. | [docs.rs](https://docs.rs/smudge-devtools) |
| [`smudge-cpu`](https://crates.io/crates/smudge-cpu) | The CPU renderer, which repaints only damaged regions. | [docs.rs](https://docs.rs/smudge-cpu) |
| [`smudge-gpu`](https://crates.io/crates/smudge-gpu) | The GPU renderer. | [docs.rs](https://docs.rs/smudge-gpu) |
| [`smudge-platform`](https://crates.io/crates/smudge-platform) | Windows, input, presentation, renderer choice, and the web build. | [docs.rs](https://docs.rs/smudge-platform) |
| [`smudge-android`](https://crates.io/crates/smudge-android) | The Android window: its activity and view in Java, the encoder that hands each frame to the system's canvas, and the bridge to an app's own Java code. The facade brings it along on Android. | [docs.rs](https://docs.rs/smudge-android) |
| [`smudge-ads`](https://crates.io/crates/smudge-ads) | Ads from AdMob in apps for Android, with consent: full-screen ads, banners and native ads. The facade does not bring it, so an app adds it by itself, as [Ads](/guide/ads) describes. | [docs.rs](https://docs.rs/smudge-ads) |
| [`smudge-a11y`](https://crates.io/crates/smudge-a11y) | The bridge from the widget tree's semantics to the platform accessibility APIs. | [docs.rs](https://docs.rs/smudge-a11y) |
| [`cargo-smudge`](https://crates.io/crates/cargo-smudge) | The `cargo smudge` subcommand: `new` and `init` make an app from the template, `dev` builds, runs and hot-patches it, `build` makes a small release of it, `inspect` says what a binary needs to run, and `android new`, `android build`, `android run` and `android release` make, pack, run and sign one for Android. | [docs.rs](https://docs.rs/cargo-smudge) |

Add [`smudge-test`](https://crates.io/crates/smudge-test) as a development dependency to drive and render your app without a window using [`Harness`](https://docs.rs/smudge-test/latest/smudge_test/struct.Harness.html). Use the same release as `smudge`.

The repository also holds two unpublished crates: `smudge-bench` runs benchmarks and `docs-check` compiles the guide's samples.

## `cargo smudge`

| Command | What it does |
|---|---|
| `cargo smudge new PATH` | Makes a package at `PATH` with `cargo new --bin`, adds `smudge` at the version of this `cargo-smudge`, pinned exactly, declares a `hot-reload` feature, and writes the counter template to `src/main.rs`. Takes `--name`, `--vcs` and `--edition`, which it passes to cargo. Works on every platform. |
| `cargo smudge init [PATH]` | The same in an existing directory, the current one by default, with `cargo init --bin`. Refuses where a `Cargo.toml`, a `src/main.rs` or a `main.rs` already exists. |
| `cargo smudge dev` | Builds the app, starts it and patches it on every save, as [Hot reload](/guide/hot-reload) describes. Turns on the package's own `hot-reload` feature when it declares one. Takes `--bin`, `--example`, `-p`, `--features` and `--profile`. Runs on x86-64 Linux. |
| `cargo smudge build --profile minimal` | Builds the smallest release of the app with a nightly toolchain, as [Shipping a small binary](/guide/small-binary#the-smallest-build) describes. Passes every other option to `cargo build`. Needs rustup. |
| `cargo smudge build --static` | Builds a release of the app as one file for Linux that loads no library, as [Shipping a small binary](/guide/small-binary#one-file-for-any-linux) describes. Goes together with `--profile minimal`, and passes every other option to `cargo build`. |
| `cargo smudge inspect FILE` | Prints how the system starts a program or a library and which libraries it can reach, as [Shipping a small binary](/guide/small-binary#inspecting-a-binary) describes. Reads ELF files of every machine, and works on every platform. |
| `cargo smudge android new PATH` | Makes an app that runs on the desktop and on Android. Takes the options of `new`. |
| `cargo smudge android run` | Builds the app for the connected device, installs and starts it there, and prints its log. Takes `-p`, `--release` and `--device`, which names the device by its model or serial number. |
| `cargo smudge android build` | Builds the app for Android and packs it into a signed APK, as [On Android](/guide/android) describes. Takes `-p`, `--release` and `--target`, which is `arm64-v8a` or `x86_64`. |
| `cargo smudge android release` | Builds the app for other people and signs it with a key of yours, as an app bundle for Google Play or, with `--apk`, as an APK. [Release your app](/guide/android#release-your-app) describes the key. Takes `-p`, `--apk` and `--target`. |

## How they fit

```text
                            smudge  (facade)
                 ┌────────────────┴─────────────────┐
          smudge-widgets                    smudge-platform
                 │                     ┌──────────┼───────────┐
            smudge-text           smudge-cpu  smudge-gpu  smudge-a11y
                 │                     │     (gpu feature)    │
                 └───────────────► smudge-core ◄──────────────┘
```

The diagram shows the main paths; most crates also depend on `smudge-core` directly. `smudge-core` sits at the bottom and knows nothing about windows or pixels. It produces a display list and a set of damaged rectangles per frame. A renderer turns those into pixels, and the platform crate puts the pixels on screen.

## Through the facade

| Path | Is |
|---|---|
| `smudge::prelude::*` | The types and functions an application names most often. |
| `smudge::core` | `smudge-core` |
| `smudge::text` | `smudge-text` |
| `smudge::widgets` | `smudge-widgets` |
| `smudge::commands` | The window commands, the window state and the cursors, which is `smudge::core::window` under a name apart from `smudge::window` |
| `smudge::window` | `smudge-platform`, with the `window` feature (on by default). On Linux with the `wayland` feature, its functions that run an app also set the [frame](/guide/windows#a-frame-that-the-app-draws) for windows that nobody else frames |
| `smudge::permissions` | What the person has to allow, such as the camera, with the `window` feature |
| `smudge::notify` | Notifications that an app posts by itself, with the `window` feature |
| `smudge::files` | Saving, sharing and opening a file through screens of the system, which only Android does. With the `window` feature |
| `smudge::embed` | The `embed` module of `smudge-platform`, with the `embed` feature |
| `smudge::kms` | The `kms` module of `smudge-platform`, with the `kms` feature on Linux |
| `smudge::gpu` | `smudge-gpu`, with the `gpu` feature |
| `smudge::image` | `smudge-image`, with the `image` feature |
| `smudge::locale` | `smudge-locale`, with the `locale` feature |
| `smudge::markdown` | `smudge-markdown`, with the `markdown` feature |
| `smudge::devtools` | `smudge-devtools`, with the `devtools` feature |

`smudge-cpu` is not re-exported. Depend on it directly to render frames yourself, for example in [headless tests](/guide/testing).

## Versions

The published crates share one version and are released together. Smudge supports Rust 1.95 and newer.
