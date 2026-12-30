# Cargo features

<p class="lead">The defaults give a desktop window with the CPU renderer, screen reader support and embedded fonts. Everything else is opt-in. <a href="/guide/small-binary">Shipping a small binary</a> shows what each default costs and how to build without it.</p>

## `smudge`

| Feature | Default | What it adds |
|---|---|---|
| `window` | yes | Windows, input and presentation through `smudge-platform`, and `run`. A headless build that only uses `App` leaves it out and keeps a font feature: `default-features = false, features = ["bundled-fonts"]`. |
| `wayland` | no | The same as `window`, but on Linux and the BSDs its windows open on Wayland alone. `window` includes it and adds X11, so it has an effect only while no crate of the build asks for `window`, which the defaults do. On other systems it is the same as `window`. New in 0.8. See [what it takes](/guide/small-binary#wayland). |
| `x11` | no | The same as `window`, but on Linux and the BSDs its windows open on X11 alone. In a Wayland session it runs on the X server that the compositor brings, if it has one. `window` is `wayland` and `x11` together. On other systems it is the same as `window`. New in 0.8. See [what it takes](/guide/small-binary#x11). |
| `a11y` | yes | The accessibility projection that screen readers read, forwarded to the `a11y` feature of `smudge-platform`. It covers the windows and the surfaces of `embed`, and without either it adds nothing. It does not imply `window`, so a build with `default-features = false` names `window`, `wayland` or `x11` beside it. It has no effect on the web. Building without it drops the whole accessibility stack. |
| `embed` | no | Runs an application inside a host program that brings the clock, the input and the pixels, through `smudge::embed`. With `gpu` it also draws into textures of the host's own device. Does not need `window`, and without it the build links no window system. On Windows and macOS `a11y` compiles the windowing library all the same, because the accessibility adapter there depends on it. `embed` has no effect on the web and on Android. See [Inside another program](/guide/embedding). |
| `kms` | no | Shows an application full screen on a display without any window system, through `smudge::kms`, on Linux. See [Kiosks](/guide/shells#kiosks). Does not need `window`, and loads no C library. It has no effect elsewhere. |
| `bundled-fonts` | yes | Embeds Noto Sans in regular, bold, italic and bold italic, and Noto Sans Mono, so text never depends on the machine. Forwarded to the same feature of `smudge-text` and `smudge-widgets`. On wasm this and `app-fonts` are the font sources. |
| `app-fonts` | no | Counts the fonts the application registers with `TextSystem::register_font` as its font source, so it can leave out `bundled-fonts` and `system-fonts`. Adds no code. Text draws nothing until a font is registered. Forwarded to the same feature of `smudge-text`. |
| `grid` | yes | [Grid layout](/guide/layout#grid-layout): the `grid` container, `Display::Grid`, and `display: grid` in stylesheets. Forwarded to the same feature of `smudge-widgets` and `smudge-core`. A build that lists features after `default-features = false` names `grid` to use it. |
| `gpu` | no | The GPU renderer and its window path, with the Vulkan, Metal and DX12 backends. Without a window it adds the renderer alone, as `smudge::gpu`. It does not imply `window`, so a build with `default-features = false` names `window`, `wayland` or `x11` beside it. Windows start on the CPU renderer unless `WindowOptions::renderer` or `SMUDGE_RENDERER` asks for `Auto` or `Gpu`. |
| `complex-scripts` | no | Word and line break dictionaries for Chinese, Japanese, Thai, Lao, Khmer and Burmese. About 3 MB per binary and about 5 percent slower layout of other text. |
| `system-fonts` | no | Also finds the fonts installed on the machine, on Linux, FreeBSD, Windows, Android and Apple platforms. A [static program](/guide/small-binary#fonts-of-the-machine) on Linux uses them only for what its own fonts lack, and needs one of the other two font features beside this one. The same feature of `smudge-text`, forwarded, so applications can turn it on without adding `smudge-text` themselves. |
| `serde` | no | Serialization of dock layouts, forwarded to `smudge-widgets`. The app chooses the format and storage. See [Saving a dock layout](/guide/windows#saving-a-dock-layout). |
| `terminal` | no | The view of a terminal in `smudge::widgets::terminal`, forwarded to `smudge-widgets`. The app runs the program that prints into it. See [Terminals](/guide/widgets#terminals). New in 0.8. |
| `markdown` | no | Markdown rendered from a source that grows while it shows, through `smudge::markdown`. See [Markdown](/guide/markdown). |
| `syntax-highlighting` | no | Colors code in Markdown documents, `code_view` and diff views, with grammars for over 200 languages. Implies `markdown`. Without it, `markdown` alone shows code in one color and leaves the grammar engine out of the build. It is one of the larger features, see [what it costs](/guide/small-binary#syntax-highlighting) and [Highlighted code](/guide/markdown#highlighted-code). |
| `locale` | no | Texts in several languages, and numbers, amounts, dates and times as each language writes them, through `smudge::locale`. An app carries only the languages that it names. See [Languages and formats](/guide/localization) and [what it costs](/guide/small-binary#languages). New in 0.8. |
| `image` | no | Async image files or encoded bytes through `smudge::image`, with PNG decoding and playback of animated PNG. See [Images](/guide/widgets#images). |
| `image-jpeg` | no | Adds JPEG decoding. Implies `image`. |
| `image-gif` | no | Adds GIF decoding and playback. Implies `image`. |
| `image-svg` | no | Adds sized SVG rendering from a file or from bytes, and on the web from bytes only, using the window scale. Implies `image`. |
| `image-webp` | no | Adds WebP decoding, lossy and lossless, and playback of animated WebP. Implies `image`. |
| `image-ico` | no | Adds ICO decoding, which shows the largest image of the icon. Implies `image`. |
| `devtools` | no | Devtools drawn over the running application. A key, Ctrl+Shift+D or Cmd+Shift+D on macOS, shows a panel over the window, in an application of its own, so the application keeps working underneath and its own frames and pixels stay its own. Re-exports `smudge-devtools` as `smudge::devtools`, which is all it does without a window. It does not imply `window`, so a build with `default-features = false` names `window`, `wayland` or `x11` beside it. It brings no font of its own. Meant for development builds. |
| `dev` | no | The development setup: `devtools` and `hot-reload` together, so the devtools panel shows each hot patch as it lands, with its timing, what the remount kept, and the compiler's message when a patch could not be built. Meant for development builds. |
| `hot-reload` | no | Hot reload for applications started with `run_view` or `run_view_with`, on Linux, under `cargo smudge dev` from the `cargo-smudge` crate. The application applies each patch the builder sends and remounts its root through the patched view, keeping the state passed to the entry point and the values of the signals the view created. Turns on the same feature of `smudge-widgets`. Elsewhere, and without a builder, both are plain runs, and without a window neither exists. It does not imply `window`, so a build with `default-features = false` names `window`, `wayland` or `x11` beside it. Meant for development builds. With it off, no patching code is compiled in. See [Hot reload](/guide/hot-reload). |
| `headless-cli` | no | Runs the application without a window where environment variables ask for it, and writes a picture, the tree of a screen reader or an accessibility audit. Without the feature no variable is read. It adds no dependency, needs a window feature to have an effect, and does not compile for the web. See [Running the app headless](/guide/testing#running-the-app-headless). New in 0.8. |

```toml
[dependencies]
smudge = { version = "0.7", features = ["gpu"] }
```

## `smudge-widgets`

| Feature | Default | What it adds |
|---|---|---|
| `bundled-fonts` | yes | Embeds the fonts, as the same feature of `smudge-text` does, so widgets that lay out text find a font even when no other dependency provides one. |
| `app-fonts` | no | Counts the fonts the application registers as its font source, as the same feature of `smudge-text` does. |
| `grid` | yes | The `grid` container, and grid layout in the core crate. |
| `serde` | no | Implements `Serialize` and `Deserialize` for `DockLayout` and its saved parts. |
| `terminal` | no | The `terminal` module, with a view that shows what a program prints and sends it the keys. Adds the `unicode-width` crate. The `smudge` feature of the same name turns this on. New in 0.8. |
| `hot-reload` | no | Turns on hot reload in the core crate, which carries the values of the signals a build created across a hot patch, a keyed list's measured heights among them. The `smudge` feature of the same name turns this on. See [Hot reload](/guide/hot-reload). |

## `smudge-locale`

| Feature | Default | What it adds |
|---|---|---|
| `bundled-fonts` | yes | Embeds the fonts, as the same feature of `smudge-widgets` does. |
| `app-fonts` | no | Counts the fonts the application registers as its font source, as the same feature of `smudge-text` does. |

## `smudge-text`

| Feature | Default | What it adds |
|---|---|---|
| `bundled-fonts` | yes | Embeds Noto Sans in regular, bold, italic and bold italic, and Noto Sans Mono, so text never depends on the machine. |
| `system-fonts` | no | Also finds the fonts installed on the machine, on Linux, FreeBSD, Windows, Android and Apple platforms. A [static program](/guide/small-binary#fonts-of-the-machine) on Linux uses them only for what its own fonts lack, and needs one of the other two font features beside this one. On Linux, fontconfig is loaded at run time, so building needs no fontconfig development files. Elsewhere, the web included, it finds nothing, so it does not count as a font source there. |
| `app-fonts` | no | Counts the fonts the application registers with `TextSystem::register_font` as its font source. The first family registered becomes the font of the sans serif, system UI and monospace families wherever nothing else serves them. Text draws nothing until a font is registered. |
| `complex-scripts` | no | The break dictionaries, as above. |

An application that depends on `smudge` turns these on through the `smudge` features of the same name. It can also turn the bundled fonts off and rely on the system's faces:

```toml
[dependencies]
smudge = { version = "0.7", default-features = false, features = ["window", "a11y", "system-fonts"] }
```

One font source must reach `smudge-text`, through whichever dependency carries the feature. Only `bundled-fonts`, `system-fonts` and `app-fonts` count as sources, so system font discovery is turned on through `system-fonts`, not through the font crates underneath. A build in which none does fails to compile, because nothing could draw text. The check sees cargo's unified features, so a `smudge` with its defaults off builds when another dependency in the graph enables a font feature on `smudge-text`.

A library built on Smudge leaves the font choice to the application the way `smudge-widgets` does: it depends on Smudge with `default-features = false` and has its own default `bundled-fonts` feature that forwards to Smudge's, which an application turns off when it brings its own font source:

```toml
[dependencies]
smudge = { version = "0.7", default-features = false }

[features]
default = ["bundled-fonts"]
bundled-fonts = ["smudge/bundled-fonts"]
```

## `smudge-platform`

| Feature | Default | What it adds |
|---|---|---|
| `window` | yes | The windows of this crate, with `run`, the `handle` module, the clipboard and the desktop's styles. An application that a host program draws leaves it out and links no window system. The web needs it. It has no effect on Android, whose window comes from `smudge-android`. The `smudge` feature of the same name turns this on. A build with `default-features = false` that opens a window names it. |
| `wayland` | no | The same as `window`, but on Linux and the BSDs for Wayland alone. The `handle` module is part of it, so a window lends its native handles without X11 too. `window` includes `wayland` and adds X11. The `smudge` feature of the same name turns this on. New in 0.8. |
| `x11` | no | The same as `window`, but on Linux and the BSDs for X11 alone. The `wayland` module does not exist without the `wayland` feature. The `smudge` feature of the same name turns this on. New in 0.8. |
| `_window` | no | What `wayland` and `x11` share. No build names it: on Linux and the BSDs nothing opens a window without one of the two. |
| `a11y` | yes | The accessibility projection for screen readers on the desktop and on Android. Without a window it serves the surfaces of `embed` and the windows of other crates. It does not imply `window`. It has no effect on the web. |
| `embed` | no | The `embed` module. The `smudge` feature of the same name turns this on. |
| `kms` | no | The `kms` module, on Linux. The `smudge` feature of the same name turns this on. |
| `gpu` | no | The GPU renderer. It draws in the windows of this crate, so without them it adds nothing. It does not imply `window`. The `smudge` feature of the same name turns this on. |
| `hot-reload` | no | The hot reload receiver behind `run_view` and `run_view_with`, on Linux, which exist only with a window. It does not imply `window`. The `smudge` feature of the same name turns this on. See [Hot reload](/guide/hot-reload). |
| `headless-cli` | no | Runs without a window that the environment asks for. It turns on the `devtools` feature of `smudge-core`, which tells what a window shows. The `smudge` feature of the same name turns this on. New in 0.8. |
| `web-images` | no | Images on the clipboard of a web page, which `copy_image` and `paste_image` need there. The `smudge` feature `image` turns this on. It has no effect elsewhere. New in 0.8. |
| `_devtools` | no | The devtools overlay a key shows over the window. The `smudge` feature `devtools` turns this on. |

## Runtime switches

| Variable | Values | Effect |
|---|---|---|
| `SMUDGE_RENDERER` | `cpu`, `gpu`, `auto` | Overrides `WindowOptions::renderer` when the window opens. |
| `SMUDGE_DEVTOOLS` | `1` | With the `devtools` feature, opens the devtools panel when the window opens. |
| `SMUDGE_DEVTOOLS_KEY` | a key, such as `ctrl+shift+d` | With the `devtools` feature, the key that shows and hides the panel: modifiers named `ctrl`, `shift`, `alt` or `cmd`, then one character, joined by `+`. A value that names no key leaves the default. |
| `SMUDGE_HEADLESS_SNAP`, `_TREE`, `_AUDIT`, `_SCRIPT`, `_SIZE`, `_SCALE` | paths, a size and a number | With the `headless-cli` feature, run the application [without a window](/guide/testing#running-the-app-headless). |
| `SMUDGE_HOT_SOCKET` | a socket path | Set by a patch builder, such as `cargo smudge dev`. With the `hot-reload` feature on Linux, an application started with `run_view` or `run_view_with` connects to it and applies the patches it receives. |
| `SMUDGE_HOT_BUILD` | any id | Set by a patch builder next to `SMUDGE_HOT_SOCKET`. The application sends it back unchanged, so the builder knows which build connected. |
