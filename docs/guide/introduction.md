# Introduction

<p class="lead">Smudge is a native Rust GUI library. You describe the interface once as a tree of widgets, keep application state in signals, and the library redraws exactly the pixels a change touched.</p>

## Three ideas

**A retained widget tree.** The closure you hand to `run` builds the interface once. The widgets it returns stay mounted, keep their layout, and keep the paint operations they produced last time. Nothing is rebuilt from scratch on every frame.

**Fine-grained signals.** State lives in signals such as `RwSignal`. When you pass a closure instead of a plain value to a widget property, for example `label(move || format!("{}", count.get()))`, that one property of that one widget binds to the signals the closure reads. A write to `count` reruns that closure and nothing else.

**Damage-tracked repainting.** At the next frame, the updated widgets regenerate their paint operations and the library compares them with what was there before. The difference is the frame's damage: the rectangles of physical pixels that really changed. The renderer repaints those rectangles onto the previous frame's pixels and the window presents only them.

```text
  write a signal ──► bound closures rerun ──► layout (if a size changed)
        │
        ▼
  changed widgets repaint ──► damage = what differs ──► raster and present the damage
```

A frame that changes one small box rasterizes and presents one small box, and an animation frame where nothing changed skips the present.

## Built for machines without a GPU

Many machines that run desktop software have no usable GPU: virtual machines, remote desktops, thin clients and older laptops. There, a renderer that redraws the whole window every frame spends its time drawing pixels that did not change. Smudge's CPU renderer keeps the last frame and only touches the damage, so a typical interaction costs microseconds instead of milliseconds.

The optional GPU renderer is faster when large parts of the window change at once. An app that asks for `RendererChoice::Auto` gets it where a real GPU is present. When the only adapter is a software rasterizer, Smudge stays on the CPU renderer. [Renderers](./rendering) covers the choice.

## What is in it

- Containers (`row`, `column`, `stack`, `spacer`), a button, a label that can end in an ellipsis, an image, a single-line text input, a multi-line text area, a scroll view that scrolls up and down, sideways or both ways and can follow its end, and virtual lists for very long lists, with fixed or varying row heights.
- Form controls, menus, dialogs and tooltips, a [combobox and a command palette](./widgets#comboboxes-and-the-command-palette), [date and time fields](./widgets#dates-and-times), [trees, tables and charts](./data-views), and a [terminal](./widgets#terminals) behind a feature.
- Flexbox, block and grid layout, with lengths in pixels or percent, children that stay in view while the rest scrolls, and [styles that follow the size](./styling#responsive-layouts) of the window or of a part of it.
- Styling with colors, borders, corner radii, theme tokens, and hover, focus, pressed and disabled variants. [Gradients](./styling#gradients), [transforms](./styling#transforms), [blur and color filters](./styling#blur-and-filters), and springs that move between two looks.
- Keyboard focus with autofocus and focus traps, app-wide key handlers, pointer and wheel input, input methods for composing languages, and the system clipboard with text and, on Linux and the web, [images](./text-and-input#images-on-the-clipboard).
- [Async work](./signals#async-work) and [loading states](./signals#loading-data) that end with the view, messages from other threads, timers, and window commands and cursors for a custom title bar.
- A CPU renderer, and a GPU renderer behind the `gpu` feature.
- Screen reader support on the desktop and on Android.
- [Texts in several languages](./localization), and numbers and dates in the way of each, behind the `locale` feature.
- [Several windows](./windows) on the desktop, with menus that reach past their edge, and the surfaces of [desktop shells](./shells) and [kiosks](./shells#kiosks) on Linux.
- [Files, text and links](./drag-and-drop) that drop into the app or drag out of it.
- A web build that runs the CPU renderer in a browser canvas.
- Apps for [Android](./android), and apps [inside another program](./embedding).

Smudge is young. The API will change between minor versions while it settles, and [Known limits](/reference/limits) lists what it does not do yet.

## Where to go next

- [Quick start](./quick-start) builds and runs a first window.
- [Signals](./signals) explains how state reaches the screen.
- [Windows](./windows) opens, moves and closes them, and [Desktop shells](./shells) puts a bar at the edge of the screen.
- [Anatomy of a frame](/internals/frame) follows one frame from a signal write to the present.
