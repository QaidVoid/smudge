# Renderers

<p class="lead">Two renderers draw the same display list: a CPU renderer that repaints only the damage, which is the default, and a GPU renderer for real graphics adapters that an app asks for.</p>

## The two renderers

| | CPU renderer | GPU renderer |
|---|---|---|
| Available | Always, on the desktop and the web | With the `gpu` feature, on the desktop |
| Draws | Only the damaged rectangles, onto the previous frame | The whole frame, every frame |
| Strong at | Small updates: typing, hovering, a ticking counter, scrolling | Frames where most of the window changes, large windows at high scale factors |
| Presents | Only the damaged region, when the platform supports it | The whole surface |

Both draw the same display list, and a parity test compares their pixels on the shapes, borders and text the library uses, at scale 1 and 2, so they stay visually the same.

On native targets, the CPU renderer can divide a repaint of at least 500,000 damaged physical pixels among up to four threads, including the calling thread. Smaller repaints and all web repaints stay on one thread. App-drawn views stay on the calling thread. When another operation draws over a view within the damaged area, or the view is inside an opacity group, the CPU renderer keeps the frame on one thread to preserve its drawing order.

The CPU renderer rasterizes a path into a buffer as large as the part of the path's bounds on the surface, and each thread that draws the path has its own. A buffer is kept for the next path, so a chart that redraws every frame reuses it. Every 32 paints it shrinks to the largest path drawn since the last time, so an app that stops drawing large paths gets their memory back within 64 paints. A window that paints nothing keeps what it holds until it paints again.

A path is always rasterized as a whole, however small the part of it that a frame repaints. So when a small part of a large path is drawn a second time, as under a crosshair that moves over the line of a chart, the renderer keeps the pixels of the path, and the frames after that take them from there. It keeps up to eight paths while they stay the same and at the same place, and all of them take no more memory than the window's own pixels. A path that 64 paints did not draw is gone. On the web the renderer keeps none, and rasterizes the path each time.

The mask of a blurred stroke is an image of its own. Masks that no longer show are kept until all of them take more than 8 MiB.

A rectangle with a zero, negative or NaN width or height is empty. Fills and inward borders paint nothing when their outer rectangle is empty, including when its corners are rounded. On a rectangle with positive dimensions, a border thick enough to leave no inner area fills the entire outer shape. An empty rectangular or rounded clip hides all drawing until its matching pop restores the enclosing clip. A rectangle with positive dimensions can cover part of a pixel even when it is less than one physical pixel wide or tall. In the CPU renderer, a straight edge that falls inside a pixel covers it by the area it reaches, and a square corner covers its pixel by the product of its two edges, so an opaque corner that reaches an eighth of a pixel each way has an alpha of 4 out of 255. This holds for fills and clips, and for a square corner beside rounded ones.

An opacity group draws its contents together, then applies opacity to the result. Overlapping opaque fills in a half-opacity group therefore have the same alpha in the overlap as in the rest of the group. Each enclosing clip contributes its own edge coverage in physical pixels after scaling and translation. For an opaque fill over a transparent backdrop, a half-covered pixel in a half-opacity group has an alpha of one quarter. Nesting a second clip with the same half-covered edge halves that alpha again. The clip and opacity scopes end at their respective pops.

Both renderers try a color glyph's COLRv1 paint, COLRv0 layers, then color and monochrome bitmap strikes before using its outline. They choose strikes at the physical text size and try the next strike when a decode fails. Both reuse cached results: the CPU blits a rasterized glyph from its mask cache, while the GPU replays a cached vector scene or image at the glyph's position. These caches have bounded generations, so unused glyphs and decoded strikes age out. The CPU caps both the glyph pixel bytes and the number of entries in each generation, including spaces. A single larger image may use a generation without other pixel data. A glyph in the older generation is reused in place if it cannot fit into the current one. Text opacity is applied when the whole glyph is drawn, so animating it reuses the cached picture. The GPU renderer also shares each font file it draws from, and lets go of a file once 64 frames in a row drew no text in it. The memory is freed when your app and the text system no longer hold the file either.

On Android neither of them draws to the screen. Smudge hands each frame to the system's own canvas, whose render thread draws it on the phone's GPU. Glyphs and shadows still come from the CPU renderer's code, so text has the same pixels there. The other shapes match the CPU renderer up to small differences at their edges, which [Known limits](/reference/limits#drawing) lists. The fields `renderer` and `show_damage` have no effect there.

### Choosing one

`RendererChoice` picks the renderer:

- `RendererChoice::Cpu` always uses the CPU renderer. It is the default, with or without the `gpu` feature.
- `RendererChoice::Auto` uses the GPU renderer when the window's adapter is a real GPU. It stays on the CPU renderer when the only adapter is a software rasterizer, when there is no Vulkan, Metal or DX12 adapter, when the window cannot present GPU frames, while `show_damage` is on, or in a build without the `gpu` feature. On Windows and macOS a [transparent window](/guide/windows#transparent-windows) stays on it too.
- `RendererChoice::Gpu` always uses the GPU renderer, and fails the run instead of falling back. The one exception is a window on Linux that shows what is behind it, or whose [frame has round corners](./styling#round-corners-and-the-shadow). It draws on the CPU where the adapter cannot blend it.

The GPU renderer ignores the damage of a frame. It hands the whole display list to the GPU, copies the finished picture to the window and presents all of it, because the graphics interface it uses has no way to present a part. A trial that drew only the damaged tiles and copied them into the last picture was not worth its cost. Against a full redraw, in headless runs at 1280 by 800 on a GTX 1060 and on the integrated GPU of a Ryzen 7 7700, with the copy to the window's texture included:

| What changes | Time of a frame |
|---|---|
| A caret that blinks | 19 to 29 percent less |
| A letter in a text area of ten lines | 10 to 18 percent less |
| A spinner beside 600 boxes | 58 to 68 percent less |

A caret and a letter are the usual small changes, and most of their frame is work that does not shrink with the area: the fixed passes on the GPU and the copy. The processor even worked longer on them. [Performance](/internals/performance#where-a-gpu-frame-spends-its-time) lists where the time goes.

Ask for the GPU when most of a large window changes every frame with many shapes, such as an animated chart or canvas. There the CPU renderer's frame grows with the pixels: 600 changing boxes took 3.8 ms at 1280 by 800 and 13.4 ms at 2560 by 1600, against 1.5 and 2.4 ms on the GPU. Most interfaces change a small part of the window per frame, and the CPU renderer draws those faster: a scroll at 2560 by 1600 took 0.5 ms on the CPU renderer and 3.1 ms on the GPU.

```rust
let options = WindowOptions {
    renderer: RendererChoice::Auto,
    ..WindowOptions::default()
};
```

A GPU surface can run out of textures for a moment, for example while the compositor holds them or right after a resize. The window then keeps the frame it owes and tries again on its own, first after a sixtieth of a second and then less often, up to about once a second, so a still window needs no input to show its latest content. While the window is covered or has no pixels, your app keeps running, but the window stops trying. It shows the latest content in full once it is visible again, gains the focus or is resized. A frame counts toward `frame_limit` and reaches `on_frame` only once it is presented. A lost surface or device ends the run with an error when it is that of the first window, and closes any other window as failed.

The GPU costs startup time and memory. On a desktop with a GTX 1060, a log viewer reached its first frame after 10 to 20 ms of CPU and peaked at 28 MB on the CPU renderer. On the GPU renderer it took 720 to 1,010 ms and 192 to 195 MB. Most of that memory is the graphics driver, which loads as soon as a device exists. The device takes about 200 MiB more, which the memory of the process does not count. The 165 MiB of work buffers of vello, whose size does not depend on the window, are most of it, and all windows of an app share them. An app whose windows are all hidden gives them back.

The `SMUDGE_RENDERER` environment variable, set to `cpu`, `gpu` or `auto`, overrides the choice when the window opens, so a user can switch renderer without a rebuild:

```sh
SMUDGE_RENDERER=auto ./my-app
```

### Backends

The GPU renderer is built with the Vulkan, Metal and DX12 backends only. It needs compute shaders, which OpenGL serves poorly, and leaving OpenGL out saves 670 KB of a stripped binary. On a machine whose only GPU driver is OpenGL, `Auto` uses the CPU renderer and `Gpu` fails the run.

### Drawing into your own device

The window creates its GPU device itself. A program that renders through `smudge::gpu` on a device of its own, with `GpuRenderer::new` or `GpuSurface::new`, should create it the same way:

- `smudge::gpu::instance()` returns the wgpu instance to request the adapter from. It enables the primary backends only (Vulkan, Metal and DX12), and the `WGPU_BACKEND` environment variable still picks the backends when it is set.
- `smudge::gpu::device_limits(&adapter)` returns the limits to request the device with. They raise the storage binding and buffer size limits to what the adapter offers. A device created with the default limits fails validation on a large scene, which wgpu reports as a panic.
- `smudge::gpu::device_features(&adapter)` returns the features to request the device with. On a Vulkan adapter they enable the application pipeline cache, and the renderer then loads vello's compiled pipelines from one file per adapter in your cache directory instead of compiling them on every start. An adapter without cache support gets no features, and the renderer compiles its pipelines on every start.
- `memory_hints: wgpu::MemoryHints::MemoryUsage` in the `DeviceDescriptor` lets wgpu reserve little more memory than it uses. With the default it reserves blocks of 64 to 256 MiB.

`GpuRenderer::new` and `GpuSurface::new` return `GpuError::ZeroExtent` if either target dimension is zero, or `GpuError::SurfaceTooLarge` if a dimension exceeds the device limit. `GpuRenderer::read_pixels` also returns a `GpuError` if the readback fails.

`GpuRenderer::headless` sets up the device and creates an offscreen renderer. It returns `None` if it cannot set up the device or create the renderer for the requested size. On Windows the pipeline cache uses `%LOCALAPPDATA%` and ignores `XDG_CACHE_HOME`.

### Presenting through your own buffers

An app that takes the frames of an `App` itself and draws them into buffers of its own often wants to draw only what changed. That is right only for a buffer that holds the frame before. `FrameOutput::key` returns a `FrameKey` for that, which names the frame among all that the process draws:

```rust
use smudge::core::app::{App, AppConfig, FrameOutput, RepaintMode};

fn keys_follow_each_other() {
    let width = RwSignal::new(10.0);
    let grown = width.clone();
    let config = AppConfig {
        viewport: Size::new(200.0, 100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || {
        let bar = panel().background(Color::BLACK).height(px(10.0));
        panel().child(bar.width(move || px(grown.get())))
    });

    let first = app.frame().key().expect("the app made this frame");
    width.set(20.0);
    let frame = app.frame();
    let second = frame.key().expect("the app made this frame");
    assert!(second.follows(first));

    let recolored = FrameOutput {
        clear_color: Color::BLACK,
        ..frame
    };
    assert_eq!(recolored.key(), None);
}
```

Keep the key of the frame that each buffer holds, next to the damage of the last few frames. When the keys of the frames since then follow each other without a gap, up to the new one, their damage together is all that the buffer misses. Otherwise draw the whole frame. A key counts only once the frame is on the screen, so leave out a frame that you did not draw or whose present failed. A new size or scale starts another epoch, and no key follows one of an earlier epoch.

An output loses its key when you change one of its fields, such as the clear color, because it no longer draws the frame of the app. Only the damage may cover more than that of the frame. A frame that changed no pixel has no key and needs no drawing.

### Scrolling by moving pixels

When a view scrolls, most of its pixels are already on the screen, a little higher or lower. The CPU renderer then copies them to their new place and draws only the strip that came into view, and what the copy got wrong, such as a header or a scroll bar that stays where it is. The picture is the same as that of a full repaint. Windows do this on their own.

A view moves this way when its content shifts by whole physical pixels and nothing around it changes the pixels of the view as a whole. A view in a container with `opacity` below 1, or in one that clips it to rounded corners, draws all of its damage instead, because a copy of a blended pixel is not the pixel that belongs there. Translucent content over the view does not stop the move, but the area under it is drawn again unless one even color covers the whole view. When more than half of the view would have to be drawn anyway, all of its damage is drawn. Frames on the web never move pixels, and neither does the GPU renderer.

The copy also needs a buffer whose frame is known. Where a window has two buffers that take turns, the next one holds the frame before the last. It then makes the copies of both frames in turn, and draws what either of them drew. With more buffers than that, or when the system does not tell what a buffer holds, the window draws the damage of all the frames that the buffer missed.

If you draw frames yourself, `CpuRenderer::render_moved` does the same for the surface that it keeps. It checks the key of each frame, and draws everything when it missed one, while `CpuRenderer::render` draws only the damage it is given and trusts you to pass every frame. For buffers of your own, pass the key of the frame that the buffer holds to `XrgbRenderer::render_into_moved`, or `None` when you are not certain. A renderer of your own reads the copies, and what to draw after them, from `DisplayList::moves`.

### Drawing with wgpu inside the interface

A 3D view, or anything else an app renders with wgpu itself, goes in a `smudge::gpu::gpu_view`. Its closure draws with the GPU renderer's own device and queue into a texture as large as the view in physical pixels, and the renderer then composites that texture where the view is, under its clips, opacity and rounded corners, between the widgets around it:

```rust
use smudge::gpu::{GpuViewExt, gpu_view};

let camera = RwSignal::new(0.0_f32);
let shown = camera.clone();
let view = gpu_view(move |frame| {
    let mut encoder = frame.device.create_command_encoder(&Default::default());
    // Record the scene's passes into `frame.target` here.
    frame.queue.submit([encoder.finish()]);
})
.redraw_when(move || shown.get())
.width(px(640.0))
.height(px(480.0));
```

The closure runs when the view first shows, when its size changes, and when the value `redraw_when` reads changes, so the app draws at the rate it chooses, from a timer or an animation tick, and the texture keeps the last drawing in between. The texture is `smudge::gpu::VIEW_FORMAT`, eight-bit RGBA with straight alpha. The CPU renderer has no GPU, so there the view shows the image `fallback` gives, which the app draws on the CPU, or nothing without one. That path is slow, and Smudge makes no GPU device of its own for it.

::: tip Why software GPUs are avoided
A software rasterizer pretending to be a GPU redraws the whole window on the CPU every frame. On a virtual machine without GPU passthrough, the GPU renderer on such an adapter was between 2.5 and over 200 times slower than the CPU renderer on every measured scene. `Auto` therefore never picks one.
:::

## Seeing the damage

`show_damage: true` blends a translucent red over the pixels each frame repainted. The overlay lives only in the window's buffer, never in the renderer's pixels, so the next frame starts clean. Turn it on when a change repaints more than you expected.

With the `devtools` feature, the devtools panel has a run-time form of the same tint: its **Damage tint** switch draws the same red over the pixels the last frame repainted, matching `show_damage` pixel for pixel on the CPU renderer, and it works on the GPU renderer too, because the devtools draw it over the frame. Its **Paint flashing** switch flashes green over what each frame repainted and fades each flash out over half a second, so a burst of changes stays visible after it ends. Its **Layout bounds** switch outlines the rectangle of every node, in a color that follows how deep the node sits in the tree, and the outlines follow the nodes as layout and scrolling move them. A node that a scroll view or a clip hides is outlined too, where layout put it, so outlines past the edge of a scroll view are its hidden rows rather than a layout bug. Its **Full repaint** switch makes the application repaint the whole window on every frame, as `RepaintMode::Full` does, so you can compare the two while the application runs.

## Reading present statistics

```rust
let stats = PresentStatsHandle::new();
let reader = stats.clone();
// Pass `stats: Some(stats)` in WindowOptions, then from anywhere on the main thread:
let latest = reader.get();
println!("copied {} bytes, damage only: {}", latest.bytes_copied, latest.with_damage);
```

`PresentStats` reports the buffer age, whether the present carried only the damage, how many bytes it copied, the surface size, and how long the raster and the buffer wait took.
