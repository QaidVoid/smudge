# Known limits

<p class="lead">What Smudge does not do yet, so you can decide before you build on it.</p>

## Widgets

- **Selections start from the scope's own presses.** A row inside a selection scope that takes presses itself, with a press or hover handler or a hover style, keeps them, so a selection cannot start on it. A press on a link inside a scope takes the keyboard focus, so copying needs a press on the scope's text again.
- **Rich text is read-only and per paragraph.** `rich_text` shows mixed bold, italic, monospace, colored and link runs in one paragraph, and a selection scope selects and copies it with the pointer and the keyboard. A selection end the keyboard moves into a block a virtual list has not mounted, as Ctrl+End does, is not scrolled into view. Its links are not reachable with the keyboard, `text_area` edits plain text only, and spans share one font size.
- **Markdown leaves some of itself as text.** An HTML block shows its source. A resolver can show standalone images in paragraphs and list items. Images mixed into prose, headings, links and table cells show their descriptions. Lists and quotes nested more than 32 deep show what they hold at the 32nd level. Math, footnotes and task lists are not recognized, so they read as the CommonMark they are: mostly plain text, though a footnote whose body is a single destination is a link definition. The parser limits how much text references may expand to, to the length of the text it reads or 100 KB, whichever is larger. A streamed document counts that limit for each block on its own, so where references expand to more than one of the two limits allows, a block can show links where the parse of the whole shows text, or text where it shows links.
- **A screen reader cannot move the caret.** A reader follows the caret and the selection of a text field, but a request from it to set them is ignored, so the caret moves by the keyboard and the pointer alone.
- **Toasts carry text alone.** A toast shows a message and closes on a press or after its time. It holds no button, such as an undo, and the keyboard cannot reach it.
- **Undo lives in each input.** Every text input keeps its own undo history, cleared when the application replaces the text. There is no application-wide undo.
- **Dock close controls do not add keyboard stops.** Tab strips have one roving keyboard stop for selecting panels. Their close buttons accept pointer and accessibility activation, but are not independently keyboard-focusable. Use Ctrl+W or the tab menu to close a panel by keyboard. Scrolling a newly active tab into view can take a following frame while its geometry is measured.
- **Dock panels stay in their original window.** A floating panel is drawn inside that window. Panels cannot move into another window or become desktop windows of their own. See [Docking](/guide/docking).

## Layout

- **Writing direction does not mirror named edges or placement specified in physical coordinates.** Padding, margin, border widths, and absolute insets do not have logical start and end variants. Popup placement and dock split and drop sides also stay physical. See [Right-to-left interfaces](/guide/layout#right-to-left-interfaces).

## Drawing

- **Rectangular clips.** A panel with rounded corners that clips its children clips them to a rectangle, whether one radius rounds every corner or `corner_radii` gives each its own.
- **Clip edges are whole pixels.** At a fractional clip edge, a child may draw into a pixel the edge only partly covers.
- **No color emoji on the CPU renderer.** A glyph from a color font draws as its plain outline, which for most emoji is nothing. The GPU renderer draws color glyphs.
- **Static faces imitate the styles they lack, and a slant axis is not used.** A variable font draws at the weight the text asks for through its weight axis, and draws its italic through an italic axis. One whose slant comes from a slant axis alone draws its italic upright. A family of static faces draws an italic that none of its faces has by slanting the closest face, and a weight more than 200 above the closest face's by widening it, which comes close to a bold but leaves a medium or a semibold at the regular weight.
- **The GPU renderer draws images from a size-matched copy.** It packs the images of a frame into one atlas of at most 8192 by 8192 pixels, and the device's largest texture can lower that. So each image is handed over at the size it is drawn at, rounded up to a power of two and capped at that limit, and images outside the window or their clips are left out. An image larger than that size is downscaled to fit, keeping its aspect ratio, so it can look slightly different from the CPU renderer's drawing of the full image. The copy is made again when the image comes back after a few frames out of view. An image drawn bigger than 8192 pixels on a side is softer on the GPU, and visible images whose drawn sizes add up to more than the atlas holds can still leave one out.
- **The GPU renderer redraws the whole frame.** Damage tracking still decides whether a frame is needed at all, but a GPU frame draws everything.

## Text

- **Scripts without spaces need a feature.** Thai, Lao, Khmer and Burmese wrap only at spaces unless `complex-scripts` is on. See [Text and input](/guide/text-and-input#scripts-without-spaces).
- **Right-to-left paragraphs truncate without an ellipsis.** A label with `max_lines` keeps the line cap but does not shorten its last visible line with an ellipsis when the paragraph base is right to left. This applies to Latin labels in a right-to-left subtree too.
- **A field resize can delay its caret by one frame.** The text and placeholder use the new content box on the resize frame. The caret can still draw at its old position until the following frame.
- **Fonts of the application's own are registered by hand.** A build whose only font source is `app-fonts` draws no text until the application registers a font, and nothing reports a forgotten registration. Register fonts before the window opens. See [Shipping a small binary](/guide/small-binary#app-fonts).
- **The ellipsis needs a font that maps it.** Truncation uses the horizontal ellipsis of the cut run's font, or three full stops when that font lacks the ellipsis but maps a full stop. When the run's font maps neither, it uses the ellipsis of the label's own font. When that font maps neither either, the label still keeps its cap and cuts its last line, but ends it without an ellipsis.

## Platforms

- **Tested on Linux.** The window layer supports Windows and macOS, but Smudge is built and tested on Linux under Wayland.
- **No window icon on Wayland.** The window system takes no icon from the window there. The desktop shows the icon of the `.desktop` file that the window's `app_id` names, so `WindowOptions::icon` and `set_icon` have no effect.
- **Password fields keep the input method on macOS.** The window cannot tell the input method that a field is a password there, and turning it off would stop accents typed with dead keys. An input method that composes text, such as one for Chinese or Japanese, may show what it composes in a window of its own. The field itself and screen readers only ever get bullets. See [Text and input](/guide/text-and-input#passwords).
- **The image loader caps input and output size.** It accepts at most 64 MiB of encoded data and 64 MiB of decoded RGBA pixels, with neither side longer than 16,384 pixels. For GIF, the pixel budget covers all composited frames and the loader accepts at most 16,384 frames. Zero delays play as 10 ms. GIF frame disposal to the background clears the affected rectangle to transparent. Animated PNG displays only the first image.
- **SVG file loading is for vector artwork on native targets.** The SVG loader skips text and image references. It accepts uncompressed UTF-8 with no XML document type and limits the input to 4 MiB, 100,000 XML nodes and 64 levels of SVG nesting. The RGBA cap limits the final raster, not rendering intermediates.
- **The image cache does not watch files.** Loading a path checks its size and modification time on a worker, including on a cache hit. An edit that preserves both can reuse old pixels. The 64 MiB default cache budget does not limit pixels held by active sources or renderers.
- **Image paths are for regular files.** If a path is replaced with a named pipe after the loader checks it but before the worker opens it, that worker can block without blocking the UI. On the web, pass encoded bytes rather than a filesystem path.
- **Browser file drops are unsupported.** The file drop API delivers filesystem paths on the desktop. See [Drag and drop](/guide/drag-and-drop#drops-from-the-desktop).
- **X11, Windows and macOS use the last reported cursor position.** These backends provide file events without coordinates. On X11, motion during a file drag can go unreported, so the last position may be where the pointer entered the window. A window that has received no cursor position uses its origin.
- **Wayland reports one hover at entry.** `FileHovered` carries an empty path list. Moving across zones within the window leaves the entry hover in place. The drop uses the last position reported by the compositor during the drag and carries the local paths in `FileDropped`.
- **A drop outside every enabled drop zone can leave the previous zone highlighted.** A drop clears the hover when it reaches a handler.
- **Web clipboard access is limited to plain text.** Copy, cut and paste use browser clipboard events while the canvas has focus. The app cannot read or write the clipboard in the background. See [On the web](/guide/web).
- **No screen readers on the web.** Smudge does not expose the canvas widgets to the browser's accessibility tree.
- **Window geometry is best effort.** Wayland leaves placement to the compositor, and a tiling compositor can override the requested size. The web reports the canvas size without a desktop position or maximized state. See [Remembering state between runs](/guide/rendering#remembering-state-between-runs).
- **Maximize under X11 depends on the window manager.** `WindowOptions::maximized` and `toggle_maximize` use the standard X11 maximize request, and `commands::maximized()` reads the reported state. A window manager that does not implement them, as some X11 bridges inside Wayland compositors do not, ignores the request, and `maximized` stays `false`. Running natively on Wayland avoids this.
- **Wayland clipboard needs data-control or Xwayland.** On a compositor with neither, copy and paste stay inside the application.
- **The color scheme follows the desktop on Linux, macOS and Windows.** An app that follows the system's light or dark preference reads the desktop's `color-scheme` setting through the settings portal on the session bus on Linux, and the theme the window system reports on macOS and Windows. A desktop that serves no portal, and the web, report nothing: the app keeps the light side it starts on until a report says otherwise.
- **Reduced motion follows Windows and macOS at focus.** The window reads the reduced-motion setting from the settings portal on Linux, which xdg-desktop-portal serves from version 1.21, and from the `prefers-reduced-motion` media query on the web, and follows their changes at once. Windows and macOS announce no change to the window, so there it reads the setting when it starts and again whenever it regains the focus, and a change made while the app stays in front takes effect at the next focus.

## Hot reload

- **x86-64 Linux only.** `cargo smudge dev` patches a running app on x86-64 Linux. Elsewhere `cargo smudge new` and `cargo smudge init` work, and `dev` refuses.
- **The build directory must be the target directory.** A cargo configuration that moves the build directory away from the target directory, through `build.build-dir` or `CARGO_BUILD_BUILD_DIR`, keeps patches from finding the workspace's libraries.
- **Statics of the patched app crate start fresh.** The patched code reaches a static of the app crate, `pub` or not, by a short distance from itself, and the patch is loaded too far from the running app to reach the app's copy, so a writable one starts over at its initial value in the patched code. `cargo smudge dev` names such statics once per session. Keep state that must survive a patch in the state passed to `run_view`, in signals, or in a `pub static` of a library crate: a patch shares those with the running app, as long as the static's type keeps its layout. An edited immutable static, such as a table or a string, shows its new value.
- **Some library statics ask for a restart.** An edit of a library crate whose writable statics a patch cannot share, because they are private, their type changed, or the debug information does not describe them, asks for a restart.
- **Closures that trade places can run each other's bodies.** A closure the app keeps outside the tree, such as one a configure step, a timer or a worker holds, runs the patched body of the closure that now has its place when two closures of a function swap, or when one is removed and another added so their count stays the same. When the count of a function's closures and async blocks changes, the change is detected, and those closures keep their old bodies until a restart.

## Stability

Smudge follows semantic versioning, and before 1.0 a minor version may change the API. Breaking changes are listed in the changelog of each release.
