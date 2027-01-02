# On the web

<p class="lead">The same application runs in a browser. The window becomes a canvas, the CPU renderer draws into it, and damage tracking works exactly as on the desktop.</p>

Browser file drops reach the canvas's drop zones as files with names, sizes and readable contents, but never filesystem paths. Hover has no file names until release. A drop over the canvas does not open the file in the page, even outside a drop zone. A drop or clipboard handler can move the browser's focus to another element of the page. The app hears that focus change as soon as the handler finishes, so a press it was holding is canceled even if the focus comes straight back to the canvas. See [File drops](/guide/drag-and-drop#file-drops) for the same bounded read API used on desktop. Text and links from other pages and programs [drop too](/guide/drag-and-drop#text-and-links-from-other-programs).

## What changes on the web

- The window is a `<canvas>` appended to the page's body, or the page's own canvas when `WindowOptions::web_canvas` names one. An appended canvas starts at `WindowAttributes::size`. Either follows any size the page gives it, so a page that sizes the canvas to the viewport gets an application that resizes with the browser window and with page zoom. `commands::size()` reports its current logical size.
- The CPU renderer draws every frame. The `gpu` feature is a desktop feature.
- `run` returns `Ok(())` as soon as the browser's event loop has started, before the first frame. Errors detected before that, such as a translucent literal as the clear color, still come back as an `Err`. A translucent token draws opaque instead.
- The bundled fonts and the fonts the application registers are the only fonts. `system-fonts` is not available.
- The window commands `start_move`, `start_resize`, `toggle_maximize`, `minimize`, `show_menu`, `set_visible`, `set_input_region`, `set_background_blur`, `set_size`, `set_min_size`, `set_max_size`, `set_fullscreen`, `set_position`, `set_level`, `set_taskbar`, `set_resizable`, `request_attention`, `close` and `quit` do nothing, because the page owns the canvas, and `commands::maximized()` stays `false`. `commands::position()` returns `None`. The attributes `position`, `maximized`, `fullscreen`, `decorations`, `resizable` and `app_id` have no effect, and `min_size` and `max_size` become the limits of the canvas's size.
- `with_window_handles` returns an error, since there is no native window to parent a dialog to.
- Copy, cut and paste transfer plain text when the canvas has focus, and [images](/guide/text-and-input#images-on-the-clipboard) with the `image` feature. An image is written through the asynchronous clipboard API, which needs a secure page. They use the browser's clipboard events. With clipboard listeners active, a cut removes text only after the event accepts the selected text synchronously. If the transfer is unavailable or refused, the selection and undo history stay intact. Acceptance does not confirm that the browser saved the data to the system clipboard. If the listeners cannot be installed, copy, cut and paste use an in-memory clipboard local to the app. A copy outside those events, such as from a button press, writes through the browser's asynchronous clipboard API, which the browser allows during a user gesture on a secure page. That write is reported as done once it is requested, so a rejection does not reach the app. Password fields can paste, but cannot copy or cut their contents while they hide them.
- Apps follow the browser's `prefers-color-scheme` from their first frame. An app override set with `App::set_color_scheme` takes precedence. Clear it with `None`.
- There is no screen reader support yet. See [Known limits](/reference/limits).

## Build

Add the target once, and install the `wasm-bindgen` command line tool:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <the version in your Cargo.lock>
```

The tool's version must match the `wasm-bindgen` crate in your `Cargo.lock`. `cargo tree -i wasm-bindgen --target wasm32-unknown-unknown` shows which one that is.

Build the application and generate the JavaScript glue:

```sh
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir web/pkg \
    target/wasm32-unknown-unknown/release/my-app.wasm
```

For a release, make the module smaller with `wasm-opt` from [Binaryen](https://github.com/WebAssembly/binaryen), version 115 or later:

```sh
wasm-opt -Oz --reorder-functions-by-name web/pkg/my-app_bg.wasm -o web/pkg/my-app_bg.wasm
```

`--reorder-functions-by-name` puts similar functions next to each other, which compresses better and changes nothing else. It reads the names from the module, so build without `strip = true`, as [Shipping a small binary](./small-binary#webassembly) describes. `wasm-opt` leaves the names out of the module it writes.

## The page

`web/index.html` loads the generated module, which runs your `main`. This one sizes the canvas to the whole viewport:

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>My app</title>
    <style>
      html, body { margin: 0; height: 100%; background: #101115; }
      canvas { display: block; width: 100vw !important; height: 100vh !important; }
      canvas:focus { outline: none; }
    </style>
  </head>
  <body>
    <script type="module">
      import init from "./pkg/my-app.js";
      init();
    </script>
  </body>
</html>
```

The `!important` matters: the window sets an inline size on its canvas, and the page's rule overrides it.

Serve the `web` directory with any static file server and open it. Browsers do not load ES modules from `file:` URLs, so opening the file directly does not work.

## Draw into the page's canvas

A page that lays out its own `<canvas>`, for example inside a column of other content, hands it to the window by its id instead of letting the window append one to the body:

```html
<canvas id="app" style="width: 640px; height: 400px"></canvas>
```

```rust
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    run(
        WindowOptions {
            window: WindowAttributes::new().title("My app"),
            web_canvas: Some(String::from("app")),
            ..WindowOptions::default()
        },
        || label("Drawn into the page's canvas"),
    )
}
```

The window keeps the size and style the page gives the canvas, ignores `WindowAttributes::size`, and follows the canvas when the page resizes it. When no element has the id, or the element is not a `<canvas>`, `run` returns `PlatformError::WebCanvas` before the event loop starts. On the desktop the option is ignored.

## Try the example

The repository has a complete web example, a grid of boxes where one box changes per frame and a caption reports what each present copied:

```sh
cargo build --release --target wasm32-unknown-unknown --example web_boxes -p smudge-platform
wasm-bindgen --target web --out-dir crates/smudge-platform/examples/web/pkg \
    target/wasm32-unknown-unknown/release/examples/web_boxes.wasm
cd crates/smudge-platform/examples/web
python3 -m http.server 8000
```

To try editing and the clipboard, build the `form` example and start the local server as shown below. Then open `http://localhost:8000/form.html` in your browser.

```sh
cargo build --release --target wasm32-unknown-unknown --example form -p smudge
wasm-bindgen --target web --out-dir crates/smudge-platform/examples/web/pkg \
    target/wasm32-unknown-unknown/release/examples/form.wasm
cd crates/smudge-platform/examples/web
python3 -m http.server 8000
```

## Browser smoke tests

On pushes to `main` and pull requests targeting it, a CI job runs seven tests in headless Firefox and in headless Chromium:

| Test | What it checks |
|---|---|
| `form` | The form's button draws, typing updates the field and repaints its text, and synthetic copy, cut and paste events transfer plain text. |
| `theme` | A canvas that follows the color scheme starts in dark mode, and repaints with the light theme and clear color when the simulated preference changes. |
| `files` | A synthetic file dropped on a canvas zone arrives with its bytes, and a drop outside a zone does not open the file in the page. |
| `exchange` | An image goes through a synthetic copy and a paste with its pixels, half an image pastes nothing, and dropped text and links reach the app. |
| `cascade` | A stylesheet styles the first frame, and a change to it repaints the canvas. |
| `language` | The app starts in the languages of the browser and mirrors when they change. |
| `locale` | Numbers, amounts, dates and times in 16 languages are the ones that the browser writes. |

The browser tests are separate from the workspace gates, which never build them or start a browser. `tests/gates.sh` checks that the crates and this guide's samples compile for the web. With `--changed`, it does so only when the change reaches one of those crates or the documentation, or needs every gate. To run the tests locally, follow the [browser test instructions](https://github.com/QaidVoid/smudge/tree/main/tests/web#browser-smoke-tests), which have the driver setup and the command.

The tests do not use the system clipboard. To check that by hand, copy between the form and a text field in another tab in both browsers.

## Size

The `complex-scripts` feature adds about 2.4 MB gzipped, measured on the optimized `web_boxes` example, so leave it off for the web unless the application shows Thai, Lao, Khmer or Burmese.

The Chromium CI job also builds the release `web_boxes` example, generates its bindings, optimizes `web_boxes_bg.wasm` with `wasm-opt --all-features -Oz --reorder-functions-by-name`, and measures that Wasm file with `gzip -n -9`. CI fails when the result is larger than 2,480,000 bytes, and a file of exactly that size passes. The [workflow](https://github.com/QaidVoid/smudge/blob/main/.github/workflows/ci.yml) holds the commands and the limit. This budget is for the optimized Wasm alone, not the JavaScript or other page assets.
