# Performance

<p class="lead">Smudge is measured with a fixed set of scenes, on a desktop and in a virtual machine without a GPU, with damage tracking on and off.</p>

## The scenes

| Scene | What changes every frame |
|---|---|
| S1 | 600 rounded, bordered boxes in a grid, every box changes color. The raster-heavy case. |
| S2 | The same 600 boxes, static, plus one small box that changes color. The best case for damage. |
| S3 | The root background, which covers everything. The worst case for damage. |
| S4 | All 300 labels change text. Only equal-width digits change in the default run, so the grid does not reflow. |
| S5 | A scroll through a thousand mixed rows, one wheel step per frame. |
| S6 | A scroll through a virtual list of a hundred thousand rows. |
| S9 | One keystroke per frame into a focused text field. |
| S10 | All 300 labels alternate between narrower and wider strings, reflowing the grid. |
| S11 | All 300 labels change ink color without changing their text or layout. |
| S12 | Only the first label changes width, reflowing nearby siblings. |
| S13 | One slider in a 50-row settings form changes value. Hover moves to the next row every ten frames. The 640 by 2000 headless viewport fits the whole form. |

Each scene runs in two modes. **Damage** is the default: repaint only what changed. **Full** repaints the whole surface every frame, which is what a renderer without damage tracking does. Each run is 30 warm-up frames and 300 measured frames, repeated three times, and the tables give the median frame time and, where noted, the 95th percentile (p95). These measurements track performance trends. CI does not use them as pass or fail thresholds.

## On a desktop, CPU renderer

A Ryzen 7 7700 on Linux, one thread doing the work. Headless frames are 1280 by 800 (S2: 1920 by 1080) and include everything up to finished pixels. Window frames add the copy to the window buffer and were drawn in a tiled window of 1270 by 1388.

| Scene | Damage, headless | Full, headless | Damage, window | Full, window |
|---|---|---|---|---|
| S1 | 3.80 ms | 3.75 ms | 4.23 ms | 4.61 ms |
| S2 | **24 µs** | 3.73 ms | **49 µs** | 4.46 ms |
| S3 | 101 µs | 101 µs | 1.16 ms | 1.10 ms |
| S4 | 3.50 ms | 3.44 ms | 4.32 ms | 4.55 ms |
| S5 | 310 µs | 283 µs | 509 µs | 1.37 ms |
| S6 | 125 µs | 155 µs | 294 µs | 1.24 ms |
| S9 | **37 µs** | 87 µs | **75 µs** | 1.06 ms |

Where little changes, damage tracking turns milliseconds into microseconds: S2 is 150 times cheaper than a full repaint headless and 90 times cheaper in a window. Where everything changes (S1, S3), damage costs about the same as a full repaint, though collecting and merging rectangles still takes time.

### Text and settings form, headless

A separate release build measured text edits and a settings form on the same CPU model, with Rust 1.100.1 on Linux 7.2.13_1. Each scene and mode ran on one pinned logical CPU at scale 1, with the same three repeats of 30 warm-up and 300 measured frames. The table pools the 900 measured frames per cell. Timings end at finished pixels and omit window presentation. The label scenes use 1280 by 800; the settings form uses 640 by 2000 so every row is visible.

Background activity can inflate the tail. Each scene and mode uses the first capture in which background work used at most 25 percent of total machine CPU time in every repeat. The counts are median allocation calls per frame, including the scene driver.

| Scene | Damage median / p95 | Full median / p95 | Allocations, damage / full |
|---|---:|---:|---:|
| S4 | 3.60 / 4.01 ms | 3.52 / 3.62 ms | 7,413 / 7,413 |
| S10 | 3.67 / 3.79 ms | 3.60 / 3.75 ms | 8,016 / 8,016 |
| S11 | 1.64 / 1.68 ms | 1.61 / 1.64 ms | 2,100 / 2,100 |
| S12 | 1.75 / 1.77 ms | 1.69 / 1.70 ms | 2,033 / 2,033 |
| S13 | 49 / 69 µs | 498 / 509 µs | 32 / 272 |

All four label scenes repaint the whole surface in these runs. In a separate before-and-after measurement, reusing label layout buffers cut allocation calls in S4 from 10,713 to 7,413 per frame.

In the settings form, a slider-only frame damages 932 of 1,280,000 pixels. Hover changes cover more of the form and contribute to the p95 in damage mode.

## On a desktop, GPU renderer

The same machine with the `gpu` feature. Headless frames drew on a GTX 1060, window frames on the processor's integrated GPU. The GPU renderer draws the whole frame either way.

| Scene | Headless | Window | CPU renderer, window, damage |
|---|---|---|---|
| S1 | 1.55 ms | **1.24 ms** | 4.23 ms |
| S2 | 1.56 ms | 1.09 ms | **49 µs** |
| S3 | 582 µs | **466 µs** | 1.16 ms |
| S4 | 4.41 ms | **4.10 ms** | 4.32 ms |
| S5 | 2.35 ms | 1.91 ms | **509 µs** |
| S6 | 686 µs | 518 µs | **294 µs** |
| S9 | 593 µs | 467 µs | **75 µs** |

On window frames, the GPU wins when most of the window changes (S1, S3) and loses when little does, because it redraws everything. Creating its device also costs most of an ordinary app's startup and memory, so windows start on the CPU renderer, and an app whose frames repaint most of a large window asks for the GPU with `RendererChoice::Auto`. Headless at scale 2 (2560 by 1600), S1 took 13.4 ms on the CPU renderer and 2.4 ms on the GPU, while a scroll stayed faster on the CPU renderer: 0.48 against 3.1 ms on S5, and 0.25 against 1.5 ms on S6.

## In a virtual machine without a GPU

A virtual machine with 4 virtual CPUs and no GPU passthrough, running a compositor that renders in software. This is where a CPU renderer matters. The GPU renderer here runs on a software rasterizer, which is what an application gets when it asks for a GPU on such a machine.

| Scene | CPU renderer, window, damage | Software GPU, window |
|---|---|---|
| S1 | 5.01 ms | 12.5 ms |
| S2 | **75 µs** | 15.8 ms |
| S3 | 801 µs | 7.74 ms |
| S4 | 4.89 ms | 24.1 ms |
| S5 | 808 µs | 16.1 ms |
| S6 | 448 µs | 7.25 ms |
| S9 | **105 µs** | 5.96 ms |

The CPU renderer is faster in every scene, between 2.5 and over 200 times, which is why `RendererChoice::Auto` never picks a software adapter.

## How to reproduce

The benchmark tool is the `smudge-bench` crate in the repository. One run:

```sh
cargo run --release -p smudge-bench -- \
    --scene s2 --mode damage --backend headless \
    --warmup 30 --frames 300 --repeats 3 --out s2.jsonl
```

Each report holds every frame's timings by phase (flush, layout, paint, display list, damage, raster, present), the process and machine CPU load during the run, and the adapter for GPU runs. Add `--renderer gpu` with the bench's `gpu` feature to measure the GPU renderer.
