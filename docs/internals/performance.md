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
| S15 | A coding-agent transcript: a keyed list of 5,000 replies, code replies, tool cards and diffs follows its end. Twenty bytes append to the newest reply per frame, and a new reply starts every 120 frames. |
| S16 | Exactly 50 of 500 seeded, nonoverlapping 20 by 20 boxes scattered across the surface change color, cycling through ten groups. |
| S21 | One text of 2,000 lines that scrolls by a line in every frame. |
| S22 | 20,000 mounted rows in a scroll view that scrolls in every other frame, and a marker beside it that changes color in every frame. |
| S23 | A form of 24 cards of wrapped text gets 3 pixels wider for 100 frames and narrower for the next 100, as in a live resize. |
| S24 | All 300 labels change text, and 30 of them show each of ten values. |
| S25 | One canvas draws a grid, 64 bars, a line and a crosshair that moves. Everything but the crosshair stays the same. |
| S26 | One value in a dashboard of 40 panels of a fixed size gets another width. |
| S30 | The caret of an empty text field shows or hides. |
| S31 | One letter typed into or taken from one line of a text area of ten lines. |
| S32 | A spinner turns in a corner beside 600 static boxes. |
| S33 | A text of 1,000 lines scrolls by one line. 33 of them show. |
| S34 | A grid of 200 photos of 1600 by 1200 pixels, drawn at 60 by 45, loads again from its files. A frame lasts until the whole grid shows. It needs the bench's `images` feature. |

The benchmark offers two modes. **Damage** is the default: repaint only what changed. **Full** repaints the whole surface every frame, which is what a renderer without damage tracking does. Each run is 30 warm-up frames and 300 measured frames, repeated three times, and the tables give the median frame time and, where noted, the 95th percentile (p95). These measurements track performance trends. CI does not use them as pass or fail thresholds.

## Tile damage, headless

This comparison measures pairwise rectangle merging against the [tile grid](/internals/frame) used in the damage stage. Both release builds ran headless in CPU damage mode, pinned to logical CPU 6 on a Ryzen 7 7700 with Linux 7.2.13_1 and Rust 1.100.1. All runs used scale 1. S1 and S9 ran at 1280 by 800, S2 and S16 at 1920 by 1080, and S13 at 640 by 2000. Frame totals sum the timed phases through raster, excluding scene input and window presentation. These are not measurements of window or GPU performance. The other measurements on this page are historical and separate from this comparison.

Each build ran three repeats per scene, with 30 warm-up and 300 measured frames per repeat. For each scene, the table uses the first complete pair in which `other_busy_share` was at most 25 percent in all six repeats. This is the share of total machine CPU time spent busy outside the benchmark process. The selection is by load, not by frame time. Each result pools all 900 measured frames per build, dropping none, and uses nearest-rank percentiles.

| S16 metric | Pairwise merger | Tile grid |
|---|---:|---:|
| Maximum damaged area in any measured frame | 470,678 pixels (22.699%) | 27,603 pixels (1.331%) |
| Damage phase, median / p95 | 40.019 / 43.040 µs | 2.250 / 2.420 µs |
| Raster, median / p95 | 76.870 / 86.750 µs | 46.819 / 51.279 µs |
| Frame total, median / p95 | 132.069 / 143.489 µs | 62.900 / 67.950 µs |

Damaged area is the sum of the areas of the output rectangles. Percentages use the full 2,073,600-pixel surface. In the selected S16 pair, the grid kept every measured frame below 20 percent damaged area and the median damage phase below 0.1 ms. None of the four controls exceeded a 5 percent increase in median frame time.

| Control scene | Pairwise frame median | Tile grid frame median | Change |
|---|---:|---:|---:|
| S1 | 3,953.950 µs | 3,890.820 µs | −1.597% |
| S2 | 37.160 µs | 36.580 µs | −1.561% |
| S9 | 67.919 µs | 68.010 µs | +0.134% |
| S13 | 49.320 µs | 47.600 µs | −3.487% |

S16, S2 and S9 qualified on the first capture. S1 qualified on the second capture, which ran the tile grid first, and S13 qualified on the third. The first S13 pair showed a **+44.2%** median change, with other busy share between 64.9 and 77.1 percent across its six repeats. The first qualifying S13 pair showed **−3.49%** instead. The contrast shows that the observed median difference depends on the capture. It does not establish the cause of the difference or prove a speedup in the settings form.

## Parallel CPU raster, headless

A release comparison on the same desktop measured the serial renderer against native banded raster on four distinct physical cores, with both processes restricted to the same four logical CPUs. All runs used CPU damage mode at scale 1, 1280 by 800 for S1 and S4, 1920 by 1080 for S2, and 640 by 2000 for S13, and three repeats of 30 warm-up and 300 measured frames. The table pools every measured frame in the first pair per scene with at most 25 percent other host busy time in each repeat. Host load does not establish how busy the selected cores were. These are headless results, not window timings.

| Scene | Raster median / p95, serial | Raster median / p95, banded | Frame median, serial to banded |
|---|---:|---:|---:|
| S1 | 3,764.308 / 4,016.407 µs | 1,130.814 / 1,591.590 µs | 3,899.567 to 1,271.843 µs |
| S2 | 27.360 / 31.600 µs | 27.970 / 35.279 µs | 36.729 to 35.920 µs |
| S4 | 1,196.893 / 1,294.153 µs | 858.075 / 1,141.174 µs | 3,631.089 to 3,404.830 µs |
| S13 | 11.820 / 32.720 µs | 11.740 / 32.000 µs | 48.160 to 47.440 µs |

S1 median raster was 3.33 times as fast, and process peak RSS went from 14,068 to 14,264 KiB. S2 and S13 stayed below the 500,000-pixel dispatch threshold during measurement. The frame totals include all timed phases through raster and exclude scene input and presentation.

## A grid of photos, headless

S34 loads its photos twice: with `load_image_display`, and with `load_image_preview` as `s34-preview`. Both ran in turn four times, 12 loads each, on a Ryzen 7 7700 that was busy with other work, so only the difference between the times means something.

| Loader | Pixels held | Peak memory of the process | Time until the grid shows, median of each run |
|---|---|---|---|
| `load_image_preview` | 1,465 MiB | 1.5 to 2.0 GB | 1,481 to 2,154 ms |
| `load_image_display` | 2.9 MiB | 51 to 52 MB | 692 to 1,328 ms |

## Less work for each pixel, headless

These comparisons ran on a Ryzen 7 7700 in CPU damage mode at scale 1, with one raster thread pinned to one logical CPU. The builds took turns in short runs on a shared machine, and the tables give the median over the runs of each run's median raster time.

A frame starts from the clear color. When the first operation is an opaque, square fill that covers all of a damaged rectangle, nothing of that color can show, so the rectangle is not cleared. A fill inside a clip, an offset or a group does not count.

| Scene | Always cleared | Cleared only where it shows |
|---|---:|---:|
| S3 | 118.5 µs | 69.0 µs |

In the other scenes the clear shows or is a small part of the work. In builds that start every function on a boundary of 64 bytes, none of their raster medians grew by more than 1.3 percent on a quiet machine. Without that boundary, the place that the linker gives a function can change S2, S31 and S32 by 10 to 30 percent on its own. In S2 a branch in the walk over the display list is then predicted worse, although the number of instructions stays the same.

A shape works out what its rows share once, and what the pixels of a row share once for that row. In a row that crosses a round corner, the pixels that the curve leaves whole join the run that is filled at once, so only the pixels at the edge are worked out one by one. The distance to the center of a corner comes from a square root in `f64`, which every platform rounds the same way.

| Scene | Every pixel of a corner's box | Only the pixels at the edge |
|---|---:|---:|
| S1 | 3,927.9 µs | 2,361.9 µs |
| S2 | 10.7 µs | 7.3 µs |
| S13 | 13.3 µs | 11.7 µs |
| S4 | 1,305.3 µs | 1,299.4 µs |
| S10 | 1,362.5 µs | 1,377.8 µs |

Both changes are in the right column. S4 and S10 are mostly text and run the same number of instructions as before. Keeping the coverage of one straight row for the next one brought nothing beyond the noise, neither in the scenes nor on cards of 400 by 370 pixels, so every row works out its own.

The mask of a glyph and the edges of shapes blend two channels at a time in one 32-bit number, without a division. Every byte stays the same, and it needs no vector instructions, so the web uses the same code. These builds start every function on a boundary of 64 bytes.

| Scene | One channel at a time | Two channels at a time |
|---|---:|---:|
| S4 | 1,353.0 µs | 1,045.7 µs |
| S11 | 1,326.3 µs | 1,035.5 µs |
| S12 | 1,401.5 µs | 1,041.0 µs |
| S1 | 2,385.0 µs | 2,329.2 µs |

Chunks of four pixels take a third off S4 on x86-64, but in a web build without vector instructions they take 29 to 102 percent longer than one channel at a time on masks of 6 to 12 pixels. Two channels at a time take 12 to 37 percent less there.

## On a desktop, CPU renderer

These historical runs used a Ryzen 7 7700 on Linux and one raster thread. Headless frames are 1280 by 800 (S2: 1920 by 1080) and include everything up to finished pixels. Window frames add the copy to the window buffer and were drawn in a tiled window of 1270 by 1388.

| Scene | Damage, headless | Full, headless | Damage, window | Full, window |
|---|---|---|---|---|
| S1 | 3.80 ms | 3.75 ms | 4.23 ms | 4.61 ms |
| S2 | **24 µs** | 3.73 ms | **49 µs** | 4.46 ms |
| S3 | 101 µs | 101 µs | 1.16 ms | 1.10 ms |
| S4 | 3.50 ms | 3.44 ms | 4.32 ms | 4.55 ms |
| S5 | 310 µs | 283 µs | 509 µs | 1.37 ms |
| S6 | 125 µs | 155 µs | 294 µs | 1.24 ms |
| S9 | **37 µs** | 87 µs | **75 µs** | 1.06 ms |

In these runs, where little changes, damage tracking turns milliseconds into microseconds: S2 is 150 times cheaper than a full repaint headless and 90 times cheaper in a window. Where everything changes (S1, S3), damage costs about the same as a full repaint, though collecting and merging rectangles still takes time.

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

The lines of a text stay as they are at every width between that of its widest line and the one they were broken at. In S4 this takes the line breaks of a changed label from 5 to 2, and in S23 it takes the median time a frame spends in text layout from 33 to 13 microseconds.

Labels with the same short text and the same text style share one layout from the second time the text shows up. In S24 this halves the median frame time, from 2.92 to 1.43 milliseconds.

In this earlier settings form run, a slider-only frame damaged 932 of 1,280,000 pixels. Hover changes covered more of the form and contributed to the p95 in damage mode.

### Long documents in a text area, headless

The `edit` benchmark of `smudge-text` types at the end of a focused 1280 by 800 text area and times each keystroke from the key event through the next frame's layout and paint. It does not rasterize or present. The documents hold about 1 KiB, 1 MiB and 10 MiB of prose. Each cell pools three processes of 30 warm-up and 300 measured operations, pinned to logical CPU 6 on a Ryzen 7 7700 with Rust 1.100.1 on Linux 7.2.13_1. The two editors ran in alternating order within each repeat, with no competing build, and background work took between 1.1 and 12.5 percent of the machine's CPU time.

The previous editor kept its text in one `String` and its undo history as copies of it. The current editor keeps a rope, records undo as edits, and finds paragraphs through a tree of prefix sums. `text_area_document` binds a `TextDocument`, which shares the rope. `text_area` binds a `String`, so every edit still copies the whole text into the signal.

| Size | Operation | `String` editor | `text_area_document` | `text_area` |
|---|---|---:|---:|---:|
| 1 KiB | Keystroke in a word | 26.1 / 28.7 µs | 26.5 / 29.9 µs | 26.8 / 29.6 µs |
| 1 KiB | Keystroke opening an undo step | 20.6 / 24.4 µs | 21.3 / 24.6 µs | 21.2 / 23.5 µs |
| 1 KiB | Undo of a word | 20.6 / 21.4 µs | 21.5 / 22.3 µs | 21.4 / 23.1 µs |
| 1 MiB | Keystroke in a word | 314 / 348 µs | 26.0 / 28.1 µs | 82.9 / 90.1 µs |
| 1 MiB | Keystroke opening an undo step | 331 / 370 µs | 27.6 / 30.2 µs | 81.4 / 91.2 µs |
| 1 MiB | Undo of a word | 1.20 / 1.27 ms | 29.9 / 31.5 µs | 84.2 / 94.5 µs |
| 10 MiB | Keystroke in a word | 11.2 / 14.3 ms | 26.4 / 40.4 µs | 1.28 / 1.85 ms |
| 10 MiB | Keystroke opening an undo step | 12.2 / 14.7 ms | 37.5 / 65.6 µs | 1.42 / 1.91 ms |
| 10 MiB | Undo of a word | 21.3 / 23.1 ms | 40.3 / 48.6 µs | 1.37 / 1.81 ms |

Each cell is the median and the p95. With `text_area_document`, a keystroke and an undo cost about the same at every size. With `text_area`, the copy into the signal grows with the document.

Reproduce one cell by building the benchmark and running its executable directly:

```sh
cargo bench -p smudge-text --bench edit --no-run
SMUDGE_EDIT_MODE=widget SMUDGE_EDIT_SIZE=10MiB SMUDGE_EDIT_CASE=undo \
    SMUDGE_EDIT_BINDING=document taskset -c 6 <the executable cargo printed>
```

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
changes. A palette change that affects only colors repaints without layout.
Changing a spacing token can require layout. A remount builds fresh nodes.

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

Each code line reads its text from a signal of its own. The block keeps
one signal per line and, on an append, reads again only the line that was
last and the lines the append added, writing a signal only when its text
changed. A push therefore recomputes the text of those few lines rather
than of every line. The keyed loop still rebuilds its list of line keys
on each push, so the flush stays slightly linear in the number of lines.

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

### Agent transcript, headless

S15 is shaped like a coding agent's transcript. A keyed list of 5,000
seeded entries follows its end and rotates through four kinds: a prose
reply of three paragraphs, a reply with a 40-line fenced code block, a
tool card with a header row and an open section of ten monospace output
labels, and a diff of 30 rows, each a colored panel holding one truncated
monospace label. Each reply renders its own source in one row. Every frame
appends 20 bytes to the newest reply, and every 120 frames a new prose
reply starts.

The release build ran headless on the CPU renderer at 1280 by 800, scale
1, pinned to logical CPU 0 with `taskset`, on a Ryzen 7 7700 with Linux
7.2.13_1 and Rust 1.100.1. Each mode ran three repeats of 30 warm-up and
300 measured frames back to back, and the table pools the 900 measured
frames. Timings start at the source push and end at finished pixels. The
machine was shared with other builds during the run: other processes used
15.4 to 37.1 percent of the machine's CPU time in the damage repeats and
25.2 to 31.0 percent in the full repeats, so the tails are pessimistic.

| Mode | Median | p95 | p99 | Allocations per frame, median |
|---|---:|---:|---:|---:|
| Damage | 472 µs | 1.79 ms | 2.12 ms | 237 |
| Full | 1.58 ms | 2.78 ms | 3.82 ms | 237 |

| Phase, damage mode | Median | p95 | p99 |
|---|---:|---:|---:|
| Flush | 2.2 µs | 13.8 µs | 84.6 µs |
| Layout | 216 µs | 372 µs | 552 µs |
| Paint | 68.7 µs | 150 µs | 373 µs |
| Display list | 3.8 µs | 9.7 µs | 17.9 µs |
| Damage | 0.1 µs | 5.6 µs | 9.2 µs |
| Raster | 165 µs | 1.41 ms | 1.61 ms |

Mounting the scene costs 71 to 112 ms, from the build to the end of the
first frame that paints nothing. Rows first show in the second frame,
because the list mounts its rows in the flush after its first layout, and
the third frame paints nothing and ends the span. Three repeats, pinned the
same way, saw 44 to 49 percent other-process CPU use, which is why the
first repeat is slower.

| Mount phase | Repeat 1 | Repeat 2 | Repeat 3 |
|---|---:|---:|---:|
| Build, `App::new` | 92.7 ms | 56.0 ms | 60.3 ms |
| Flush | 2.09 ms | 0.86 ms | 0.70 ms |
| Layout | 11.6 ms | 9.46 ms | 7.46 ms |
| Paint | 0.96 ms | 1.23 ms | 0.81 ms |
| Raster | 4.64 ms | 4.15 ms | 2.11 ms |
| Total | 112 ms | 71.7 ms | 71.4 ms |
| Allocations | 22,712 | 22,268 | 22,268 |

Peak resident memory was 34.8 MB after the first repeat's mount, and 36.1
MB after that repeat's measured frames. Every frame stays far below the 16.7 ms of a
60 Hz frame. The tail in damage mode is raster: when the streamed
reply wraps to a new line the list scrolls to follow it, and the whole
viewport repaints. That happened in 96 of the 900 measured frames.

```sh
taskset -c 0 target/release/smudge-bench \
    --scene s15 --backend headless --renderer cpu --mode damage --scale 1 \
    --warmup 30 --frames 300 --repeats 3 --out agent-transcript.jsonl
```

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

## Memory of the GPU renderer

The windows and `GpuRenderer::headless` ask wgpu with `MemoryHints::MemoryUsage` to reserve little more than it uses. With its default it reserves blocks of 64 to 256 MiB. These headless runs drew S1 at 1280 by 800 on a Ryzen 7 7700 and count the memory that the kernel's driver holds for the process, or on the GTX 1060 what the whole card holds.

| | Default | `MemoryUsage` |
|---|---|---|
| Integrated Radeon, after the first frame | 456 MiB | 195 MiB |
| Integrated Radeon, after a minute at 60 frames a second | 456 MiB | 196 MiB |
| GTX 1060 | 461 MiB | 202 MiB |
| Integrated Radeon, first frame with cold caches, median of twelve starts | 248 ms | 196 ms |
| Integrated Radeon, first frame with warm caches, median of twelve starts | 127 ms | 75 ms |

The process itself has 57 MiB beside that, or 102 MiB when the shaders had to be compiled. In S1, S2, S5, S9, S21 and S30 to S33 the median frame took about 1 percent less time than with the default.

Of the 171 MiB in use, 165 are work buffers of vello for lines, segments, tiles and commands. Their sizes are fixed in vello and depend neither on the scene nor on the window. The target of the window takes 4.5 MiB, everything else of vello and wgpu 1.1 MiB. The rest is 17 MiB of blocks that are not full and 7 MiB of the driver.

## Where a GPU frame spends its time

These headless runs drew every frame in damage mode at scale 1 and waited for the GPU to finish it, so they hold no window, no copy to one and no wait for the display. The machine is a Ryzen 7 7700 with a GTX 1060 (driver 580.196.11) and the processor's integrated Radeon GPU (Mesa 26.2.8), both through Vulkan. The bench reports the stages in the `gpu_` columns of its output. Each entry is the median and the 95th percentile of 300 frames, in microseconds, from the fastest of three runs. Preparing the views of other GPU code took at most 2 µs at the median in these scenes, which have none. The device offers no time of its own here, so the wait is the only measure of its work. The machine was busy with other work, so read the shares rather than the totals. The medians of the steps need not add up to the median of the frame.

| GTX 1060 | S1 | S2 | S9 | S30 | S31 | S32 | S33 |
|---|---|---|---|---|---|---|---|
| Update, layout, paint, damage | 456 / 806 | 39 / 73 | 66 / 104 | 12 / 22 | 50 / 60 | 30 / 46 | 28 / 36 |
| Convert the display list | 612 / 755 | 721 / 1,209 | 3 / 3 | 1 / 2 | 5 / 7 | 689 / 774 | 21 / 25 |
| Prepare, upload and submit | 232 / 402 | 300 / 487 | 213 / 243 | 181 / 507 | 255 / 296 | 271 / 350 | 413 / 465 |
| Wait for the GPU | 615 / 657 | 831 / 1,490 | 437 / 452 | 445 / 562 | 471 / 497 | 628 / 653 | 539 / 566 |
| **Whole frame** | **1,897** / 2,656 | **1,897** / 3,526 | **715** / 794 | **645** / 1,037 | **784** / 853 | **1,635** / 1,798 | **1,007** / 1,138 |

| Integrated Radeon | S1 | S2 | S9 | S30 | S31 | S32 | S33 |
|---|---|---|---|---|---|---|---|
| Update, layout, paint, damage | 629 / 1,338 | 54 / 90 | 70 / 111 | 13 / 19 | 60 / 82 | 37 / 110 | 43 / 67 |
| Convert the display list | 633 / 746 | 706 / 779 | 3 / 3 | 1 / 2 | 7 / 9 | 675 / 737 | 26 / 35 |
| Prepare, upload and submit | 425 / 747 | 461 / 655 | 255 / 297 | 231 / 396 | 343 / 462 | 373 / 753 | 548 / 772 |
| Wait for the GPU | 1,941 / 2,750 | 2,242 / 2,644 | 592 / 733 | 554 / 730 | 847 / 950 | 1,842 / 2,836 | 1,518 / 2,758 |
| **Whole frame** | **3,668** / 5,684 | **3,460** / 4,016 | **927** / 1,118 | **803** / 1,124 | **1,257** / 1,470 | **2,935** / 4,097 | **2,138** / 3,534 |

- **A small change costs what an empty frame costs.** Hiding a caret takes 0.6 to 0.8 ms, nearly all of it in the fixed sequence of GPU passes and the pixels of the whole surface.
- **Converting shapes costs time on the processor.** The 1,200 fills and borders of S2 and S32 take about 0.7 ms in every frame, although at most one of them changes. Converting text costs little, because the renderer passes glyph numbers on and reuses their outlines.
- **What lies outside the window or its clip is left out.** The renderer compares the bounds of everything an operation draws, shadows, strokes and overhanging glyphs included, with the visible area before it converts the operation. One label of 1,000 lines (S33) went from 10.9 to 1.0 ms on the GTX 1060 and from 18.8 to 2.0 ms on the integrated GPU, and one of 2,000 lines that scrolls (S21) from 48.2 to 1.3 ms and from 53.9 to 2.7 ms. Where everything is visible, the comparison adds 1.8 percent to the processor's instructions on S2, and no difference in time stands out from the noise.

Without damage tracking, the medians of the whole frames were between 15 percent lower and 5 percent higher, with no pattern across the scenes, because the renderer draws the whole surface either way.

A build with timers inside the renderer gave the cost of single passes. The last pass on the GPU, which colors the pixels, grows with the surface. It took 260 µs of S30 on the GTX 1060 and 330 µs on the integrated GPU. Copying the finished picture to a second texture, as a window does for its surface, added about 0.1 ms and 0.25 ms at 1280 by 800.

## What the renderers do, and what was not worth it

These parts are in the renderers. The gains are medians from headless runs on the Ryzen 7 7700. The GPU rows name the adapter.

| Part | Gain |
|---|---|
| The display list leaves out subtrees outside the view, for 16 bytes in each node | The list of S22 takes 354 instead of 4,296 µs while it scrolls |
| The CPU renderer scrolls by moving pixels, when the key of the frame proves what the buffer holds | Raster of S5 from 94 to 15 µs, of S6 from 87 to 10 µs and of S21 from 425 to 66 µs |
| The CPU renderer does [less work for each pixel](#less-work-for-each-pixel-headless) | Raster of S3 42 percent less, of S1 40 percent less and of S4 23 percent less |
| The GPU renderer leaves out what lies outside the window or its clip | S33 from 10.9 to 1.0 ms on the GTX 1060 and from 18.8 to 2.0 ms on the integrated GPU |
| wgpu is asked to [reserve little memory](#memory-of-the-gpu-renderer) | 195 instead of 456 MiB on the integrated GPU and 202 instead of 461 MiB on the GTX 1060 |

These were tried or worked out, and left out:

- **Drawing only the damage on the GPU.** It takes 19 to 29 percent off a caret and 10 to 18 percent off a letter in a text area, where 40 and 20 percent were the least that would pay for the second path. A caret took 5 to 17 percent more time on the processor, and scattered changes (S16) 39 to 96 percent more time in all. Text differed from a full redraw by up to 4 of 255. Every frame still copies and presents the whole picture, because wgpu 30 cannot present a part. [Renderers](/guide/rendering#choosing-one) has the numbers for each change.
- **Scrolling by moving pixels on the GPU.** It needs the partial drawing above.
- **Keeping the encoded parts of a GPU frame.** Encoding is less than 1 percent of a frame in which someone types.
- **Leaving out what lies under opaque content.** No scene of the bench hides anything completely, so there was nothing to gain.
- **A lighter GPU renderer.** A wgpu frame that draws a single pixel takes 257 µs with the steps of S5 and 107 µs with those of S9 on the integrated GPU. The CPU renderer draws the whole scenes in 198 and 52 µs. The probe did start in 35 instead of 141 ms and held 69 instead of 558 MB, before the memory setting above.

Drawing only the damage is worth another look when wgpu can present a part of a window, or when the fixed passes of vello get cheaper.

## Goals set before the measurement

Each of these changes had a goal that was written down before anything was measured, and a change that missed it was left out. The times are medians of a frame or of the stage that is named. Two rows were measured outside the scenes above, in a list that scrolls and in one that grows.

| Change | Scene | Goal | Measured | Result |
|---|---|---|---|---|
| A text that keeps its size skips the layout | S4 | No measured frame lays out, and the frame takes at least 5 percent less | No frame of 300 lays out, 8.6 percent less | Adopted |
| Line breaks are kept across widths | S4 | At most 3 line breaks for a changed label in place of 5, and the frame takes at least 4 percent less | 2 line breaks, 5 percent less | Adopted |
| Line breaks are kept across widths | S23 | At least 40 percent less time in text layout | 33 to 13 µs, 61 percent less | Adopted |
| Labels with the same text share a layout | S24 | The frame takes at least 50 percent less | 2.92 to 1.43 ms, 50.4 percent less over 150 pairs of runs | Adopted |
| Only the changed operations of a node are damaged | S25 | At least 80 percent fewer pixels to draw | 1,024,000 to 47,104 pixels, 95 percent fewer | Adopted |
| A box of a fixed size is laid out on its own | S26 | Layout at least 5 times as fast | 63.0 to 9.4 µs, 6.7 times as fast | Adopted |
| Photos are decoded at the size they are drawn | S34 | At least 50 percent less memory for pixels, and no higher peak | 1,465 to 2.9 MiB, with a peak of 52 MB in place of 1.5 to 2.0 GB | Adopted |
| Glyph runs are kept when the color changes | S11 | At least 70 percent less time in paint | 338 to 35 µs, 90 percent less | Adopted |
| Glyph runs are kept when a text moves | S12 | At least 70 percent less time in paint | 331 to 38 µs, 89 percent less | Adopted |
| A panel of 400 by 300 pixels blurs what is behind it, on the GPU | The page of the gallery | At most 2 ms more for the GPU, at scale 1 | 0.92 to 0.94 ms more on the integrated Radeon | Adopted |
| Colors blend with vector instructions on the CPU | S1, S3 | Raster takes at least 25 percent less | At most 3.6 percent less on S1 and 6.2 percent less on S3 | Missed |
| The rows of a large insert mount over several frames | 5,000 new rows in a scroll view | The first frame takes at least 60 percent less, and all rows are there after at most 110 percent of the time | The first frame took 49 to 94 percent less, and all rows were there after 163 to 780 percent of the time | Missed |
| A virtual list mounts more rows ahead of a fast scroll | A fling through 100,000 rows | No frame over 8.3 ms, where the fixed number of rows ahead has at least one | The fixed number has none. The slowest of 7,200 frames took 0.96 ms | Missed |

Some goals also named scenes that a change must not slow down. S10 and S12 stayed within 2 percent when texts began to skip the layout. S4 took 0.9 percent less time with shared layouts, although its labels share none. Damage inside a node costs S16 1.8 percent at the median, where 2 percent were allowed. Boxes that are laid out on their own cost 0.02 percent more instructions when 100,000 rows mount. S4 and S9 stayed within 1 percent with kept glyph runs.

Why the three were missed:

- **Vector instructions.** Blending is too small a part of the work. The numbers in the table are from a build without any blending arithmetic, so no faster arithmetic can save more. The renderer does [less work for each pixel](#less-work-for-each-pixel-headless) instead.
- **Rows over several frames.** The view fills faster at first and is complete far too late. For thousands of rows, a [virtual list](/guide/widgets#virtual-list) mounts only the ones near the view.
- **More rows ahead.** A row is so cheap to mount that the four rows ahead are enough, even at 30,000 pixels a second. There was no slow frame to remove.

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

Each report holds every frame's timings by phase (flush, layout, paint, display list, damage, raster, present), the process and machine CPU load during the run, and the adapter for GPU runs. Add `--renderer gpu` with the bench's `gpu` feature to measure the GPU renderer. Its headless reports split the raster time into the views of other GPU code (`gpu_views_us`), the conversion of the display list (`gpu_encode_us`), the upload and submission (`gpu_submit_us`) and the wait for the GPU (`gpu_wait_us`). `VK_DRIVER_FILES` picks the driver, and with it the adapter, on a machine with several.
