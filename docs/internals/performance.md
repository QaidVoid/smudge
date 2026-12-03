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
| S14 | Twenty bytes append to one open fenced code block per frame, growing to 2,000 lines. |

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

### Streaming code, headless

S14 streams 2,000 lines of `let value = 123456;` into one open fenced code
block, twenty bytes per frame including the newline. The document follows
its end. The release build runs headless on the CPU renderer in damage
mode at 1280 by 800, scale 1, pinned to logical CPU 0 with `taskset`. The
machine is a Ryzen 7 7700 on Linux 7.2.13_1 with Rust 1.100.1.

Each of three repeats has 30 warm-up frames and 1,970 measured frames.
The start window is lines 31 through 130 and the end window is lines
1,901 through 2,000, pooling 300 samples per window. Nearest-rank
percentiles include the synchronous source push through finished pixels,
not just the frame phases. There is no window presentation.

| Implementation | Start median / p95 | End median / p95 | End/start median / p95 |
|---|---:|---:|---:|
| Whole-block text | 741.296 / 1,049.883 µs | 9,915.646 / 11,035.667 µs | 13.376 / 10.511 |
| Per-line text and appendable selection keys | 560.217 / 700.136 µs | 7,843.732 / 10,446.776 µs | 14.001 / 14.921 |

The per-line implementation **does not meet the two-times end/start
latency target**. It avoids whole-block text painting and document-wide
selection-key reconstruction, but existing lines still participate in
reactivity and layout. Other-process CPU use ranged from 10.7 to 13.4
percent in the baseline repeats and 2.7 to 11.7 percent in the final
repeats. The different background loads limit direct speedup comparisons.
An earlier integrated capture also failed the target, at 22.215 times the
start median with 15.5 to 18.2 percent other-process CPU use.

| Final frame phase | Start median | End median |
|---|---:|---:|
| Flush | 26.520 µs | 983.714 µs |
| Layout | 253.699 µs | 6,259.382 µs |
| Paint | 3.720 µs | 30.370 µs |
| Display list | 1.520 µs | 63.850 µs |
| Damage | 5.490 µs | 101.349 µs |
| Raster | 264.249 µs | 344.837 µs |

A separate whole-run Callgrind profile of the integrated implementation
attributes 78.88 percent of guest instructions inclusively to the layout
pass, including 32.74 percent in rich-text measurement. Reactive flush
accounts for 8.80 percent and CPU rendering for 6.63 percent. Inclusive
figures overlap and must not be added. The largest exclusive functions
are text line breaking at 13.92 percent, flexbox layout at 12.55 percent
and reactive source cleanup at 6.62 percent. These are instruction shares
across the entire run, not end-window wall-time shares. Native sampling
with `perf` was unavailable because the host denied performance-event
access. No core reconciliation or layout changes were made.

#### What the layout pass measures again

A layout pass asks a widget for its size only when the node was marked for
layout since it last answered, or when the pass offers it an input it has
not answered yet. Each node keeps the sizes its widget answered, keyed on
the whole measure input: the fixed sizes, the space offered on each axis
and the scale. It keeps at most 16 answers and replaces the oldest first,
and it allocates nothing until the layout engine first measures it. The
answers are cleared when the node is marked for layout, which is how a
widget reports that its content changed, and when the scale factor
changes. A theme switch only repaints, and a remount builds fresh nodes.

The layout engine has a cache of its own, but it keys a leaf's final
layout on the parent's size, which a growing column changes on every
append, and it holds fewer entries than a leaf inside several nested flex
containers is asked for in one pass. Before the kept answers, every line of
S14 was measured about twelve times per append. Now an append measures the
new line and the line whose text changed.

What a pass still redoes is the container work. A container whose child
changed is laid out again for every distinct query its ancestors make, and
each of those visits all of its children, then the walk that turns the
engine's output into rectangles visits every node.

A code block's lines sit in a block container rather than a flex column.
The document scroll, the block's panel and its sideways scroll each ask
the line column for its size under their own constraints. A flex column
whose child changed answered each of those questions by sizing every line
again, about fourteen questions per line per append in S14. A block asks
an unchanged line the same question every time, and the layout engine
answers it from what it kept, so an append asks each line one question.
`FrameStats::measure_queries` counts these questions for a frame. The
block still visits every line on each pass, and the walk over the
rectangles still visits every node, so the layout pass stays linear in
the number of lines.

Reproduce the native measurement after building `smudge-bench` in release
mode, choosing a logical CPU allowed by the process's affinity:

```sh
taskset -c 0 target/release/smudge-bench \
    --scene s14 --backend headless --renderer cpu --mode damage --scale 1 \
    --warmup 30 --frames 1970 --repeats 3 --out code-stream.jsonl
```

A keyed loop, `for_each` and the keyed column built on it, keeps the key
list it showed last. When the new list is longer and starts with that list,
compared key by key in order without hashing, and no row is fading out,
the loop mounts only the new keys' rows and adds them after the others.
It hashes only the new keys, keeps every existing row and its place, and
leaves the slot's children in their order without setting them again.
Appending one item to 2,000 went from 12,006 key hashes, 6,097 key
comparisons and 4,003 key clones to 4 hashes, about 2,000 comparisons and
2 clones, with hot reload on. Any other change, or an appended key that is
already shown, takes the full path, which hashes every key and diffs the
whole list.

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
