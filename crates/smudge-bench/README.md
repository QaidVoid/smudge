# smudge-bench

Measurement binary for the frame pipeline. One invocation runs one scene in
one repaint mode on one backend and writes one JSON Lines report: an
environment header, one line per measured frame, a percentile summary per
repeat, and one summary across repeats. The frame and summary lines carry the
phase timings in microseconds, damage rectangles and pixels, allocation
counts, and on the window backend the present's statistics.

## Scenes

| Key | Scene | Viewport | What it exercises |
|---|---|---|---|
| `s1` | 600 rounded, bordered boxes in a 30 by 20 grid, every box changes color every frame | 1280 by 800 | The raster-heavy case, with damage that covers the whole surface |
| `s2` | The same 600 boxes, static, plus one 80 by 24 box that changes color every frame | 1920 by 1080 | The best case for damage: one small rectangle per frame |
| `s3` | The root background changes every frame and covers everything | 1280 by 800 | The worst case for damage: a full-surface repaint either way |
| `s4` | 300 labels in a wrapped grid, every label's text changes every frame | 1280 by 800 | Text layout for every label. During the default run only equal-width digits change, so the grid does not reflow |
| `s5` | 1,000 rows of a box and a label in a scroll view, scrolled by scripted wheel events | 1280 by 800 | Scroll without layout: the content moves and the display list rebuilds |
| `s6` | A 100,000-row virtual list, scrolled one row height per frame | 1280 by 800 | The mounted window of a fixed-height list moving through a long list |
| `s7` | A 100,000-row keyed list of heights between 20 and 200 pixels, started from a 110-pixel estimate, scrolled one average row height per frame for 150 frames down and 150 up, then following its end while one row is appended per frame for 150 frames | 1280 by 800 | The keyed list measuring rows and re-aiming its anchor while its mounted window moves, then taking appends while it follows. Run it with `--frames 420`, which with the default warmup covers all three phases |
| `s8` | A markdown transcript of seeded paragraphs, lists and code fences, 300 blocks long, grown to 1,000 blocks at frame 150 and to 3,000 at frame 300, with 20 bytes streamed into its last paragraph every frame and a new paragraph every tenth | 1280 by 800 | Whether a streamed token costs the same at every transcript length: only the open block parses and lays out, and the view follows its end. Its `latency_us` runs from the push, so it covers the parse as well as the frame. Run it with `--frames 420`, which with the default warmup covers all three lengths |
| `s9` | One text field, emptied and focused by a scripted click at the start of each repeat, given one keystroke per frame | 1280 by 800 | Input latency: from the first event dispatch through rendering or window submission |
| `s10` | The label grid with changing text of alternating widths, in the same font | 1280 by 800 | Text layout and reflow as every label changes width |
| `s11` | The label grid with fixed text and alternating text colors | 1280 by 800 | Repainting glyphs without text layout |
| `s12` | The label grid with just the first label alternating widths | 1280 by 800 | Reflow and the cost of laying out unchanged siblings after one edit |
| `s13` | A 50-row settings form containing checkboxes, switches, sliders, radio groups, number fields and progress bars | 640 by 2000 | The first slider changes every frame, and scripted hover advances one row every ten frames |
| `s14` | One open fenced code block, streamed as 2,000 identical ASCII lines of exactly 20 bytes including the newline, one push per frame | 1280 by 800 | End-to-end append latency while following the end. `latency_us` starts immediately before each line push and ends after rasterization. Run with `--warmup 30 --frames 1970 --repeats 3` to compare measured lines 31 to 130 with lines 1901 to 2000. Each repeat resets the document and following state. Steps past line 2,000 do not append or report an injection |
| `s15` | A keyed list of 5,000 seeded entries that follows its end, rotating through a three-paragraph prose reply, a reply with a 40-line fenced code block, a tool card with a header row and an open section of ten monospace output labels, and a diff of 30 rows each holding one truncated monospace label on a colored panel. A new prose reply starts every 120 frames, and every frame appends 20 bytes to the newest reply | 1280 by 800 | A coding-agent transcript: each reply renders its own source with `markdown_blocks` inside one row. `latency_us` starts immediately before each push. Frame 0 of each repeat restores the initial entries and the last initial reply |
| `s16` | 500 seeded, nonoverlapping 20 by 20 boxes scattered across the surface | 1920 by 1080 | Scattered damage. Each frame changes the color of exactly 50 boxes, cycling through ten groups |
| `s17` | A static, nonvirtualized tree with 100,000 mounted nodes, including one label that changes ink every frame | 1280 by 800 | Paint-only display list updates. Every tenth measured frame adds or removes one shadow at the front of the list, shifting the label and 99,997 visible box fills |
| `s18` | A live chart, full with ten seconds of a pulse wave, that gets one of 60 samples a second in every frame | 360 by 160 | A new path of 600 points over the whole surface in every frame. Run it with `--scale 3`. Paint and raster took 2.1 ms at the median on a Ryzen 7 7700 that was busy with other work |
| `s21` | One text of 2,000 lines in a scroll view, scrolled by one line in every frame | 1280 by 800 | What a scroll of a long text draws, which is one line where the renderer moves the pixels of the others |
| `s22` | 20,000 mounted rows of a box and a label in a scroll view, scrolled in every other frame, and a marker that changes color in every frame | 1280 by 800 | What rows outside the view cost, at rest and while they scroll |
| `s23` | A form of 24 settings in cards, each with a name, an explanation that wraps and a control, whose width grows by 3 pixels in each of 100 frames and shrinks again in the next 100 | 1280 by 800 | A live resize of a page of text. Run it with `--frames 400` |
| `s24` | 300 labels that show ten values, 30 labels each, where every label gets the next value in each frame | 1280 by 800 | Labels that share one text layout |
| `s26` | A dashboard of 40 panels of a fixed size with 14 elements in each, where the live value of one panel gets another width, the next panel in each frame | 1280 by 800 | The layout of one box of a fixed size without the rest of the tree |
| `s25` | One canvas with a grid, 64 bars, a line across them and a crosshair, which moves in every frame | 1280 by 800 | Damage inside a node: only the crosshair's old and new lines differ, 47,104 of 1,024,000 pixels at the median. The CPU renderer still builds the mask of the whole line for each damaged area, which is most of what is left |
| `s30` | One focused, empty text field whose caret shows and hides in turn | 1280 by 800 | The smallest change a window makes: the thin rectangle of a caret |
| `s31` | A text area of ten lines, given 60 letters at the end of one line and then 60 backspaces | 1280 by 800 | Typing into longer text. One line changes, and the damage covers the ink of the whole text, because the area is one widget |
| `s32` | The 600 static boxes of `s2` beside a spinner of 32 by 32 pixels in the corner | 1280 by 800 | Motion in a corner of a busy window |
| `s33` | One label of 1,000 lines in a scroll view, scrolled by one line per frame | 1280 by 800 | A long text of which 33 lines show |
| `s34` | 200 photos of 1600 by 1200 pixels, drawn at 60 by 45 and loaded again in every step with `load_image_display` | 1280 by 800 | Decoding at the drawn size. `latency_us` runs from the start of the load until the whole grid shows. Needs the `images` build feature. Run it with `--warmup 1 --frames 12 --repeats 1`, and compare the peak memory of the process |
| `s34-preview` | The same grid with `load_image_preview` | 1280 by 800 | The baseline of `s34` |

Scene variation comes from an in-crate xorshift generator seeded per scene.
Repeats replay the same frame sequence. In a window run, `s16` carries the
boxes' colors into the next repeat so its first step still changes exactly
50 boxes. The groups change in the same order on every repeat. The scenes
that script input deliver every event through
`App::handle_event`, the path a real event takes. The `s5` wheel and `s9`
key or click start `latency_us` just before the first dispatch, after event
preparation and any repeat reset. The click includes pointer movement,
press and release. Streaming scenes still start their clock at the push.

In headless runs, the first `s17` measurement with a shadow toggle is frame
9 in the report's zero-based numbering. Warmup steps follow the same cadence
leading into measurement. Headless repeats remount with the shadow off. A window repeat
carries both switches forward without remounting, so the first label repaint
still changes the ink and no extra shadow toggle is needed at the boundary.

## Flags

```sh
smudge-bench --scene s1|s2|s3|s4|s5|s6|s7|s8|s9|s10|s11|s12|s13|s14|s15|s16|s17|s18|s21|s22|s23|s24|s25|s26|s30|s31|s32|s33|s34|s34-preview [--mode damage|full] [--backend headless|window]
             [--renderer cpu|gpu]
             [--warmup 30] [--frames 300] [--repeats 3] [--scale 1.0]
             [--label <text>] [--out <path>]
```

Defaults are shown in the list above, with `--renderer cpu`. `--out` defaults
to `<scene>-<mode>-<backend>.jsonl`. The headless backend drives an `App` and
a renderer with no window: the CPU renderer draws into a pixmap, and, with
the crate's `gpu` build feature and `--renderer gpu`, the GPU renderer draws
into an offscreen texture that nothing shows. The window backend draws its
initial layout without recording a sample. It then runs `--warmup + --frames`
scripted steps for every repeat in that one window and closes itself.
Each step must produce a present.

`--renderer gpu` needs the `gpu` build feature and an adapter. It never falls
back to the CPU renderer: without an adapter the run fails. A headless GPU
frame waits for the GPU to finish, so its `raster_us` covers the GPU's work.
A window GPU frame does not wait, so its `raster_us` is the CPU side of the
draw and its submission.

The window backend uses the window's own scale factor and rejects `--scale`.
The window system decides the window's final size, so the surface can differ
from the scene's viewport. Float the window or run headless when a fixed
surface matters. The header records the surface the first measured frame
rendered, and the bench warns when the surface changes size during a run.

## Saving a report

A report needs every requested repeat and all its measured frames in order.
Closing a window early or failing to present a scripted step fails the run.
A failed run leaves the previous report intact and a missing report absent.

Use a writable directory and an output path that is absent or a writable
regular file. The bench refuses symbolic links, directories and special files.
It reserves names of the form `.smudge-bench-<pid>-<counter>.tmp` for work
in progress. Both numbers are decimal. This check ignores ASCII case and
trailing spaces or dots to cover filesystem aliases. Choose a different name
for `--out`.

The bench writes a temporary file beside the destination, flushes the buffer,
syncs the file data and renames the file into place. Concurrent runs publish
whole reports. The last successful rename wins. Existing readers and other
hard links keep the old data. The new file is private to the owner on Unix.
Use a directory you control. Replacement relies on the local filesystem
and does not guarantee durability across a crash.

## Report shape

Each line is one JSON object, and `type` says which:

- `env`: label, scene, mode, backend, the renderer that drew the frames
  (`cpu`, or `gpu` for a GPU run: on the window backend the presenter the
  window actually used, which is how a GPU run proves it did not fall back),
  scale (`null` on the window backend), the rendered surface size, CPU model,
  kernel, compiler version, the GPU adapter the frames were drawn on as
  `adapter_name`, `adapter_backend` and `adapter_type` (`null` for CPU
  runs), display-server presence, timestamp. It is written after the run,
  because the window backend only learns its surface size once it presents.
- `frame`: repeat, frame, `flush_us`, `layout_us`, `paint_us`, `list_us`,
  `damage_us`, `raster_us`, the parts of `raster_us` on the headless GPU
  renderer (`gpu_views_us` prepares the views that other GPU code draws,
  `gpu_encode_us` converts the display list, `gpu_submit_us` prepares, uploads
  and submits the scene, and `gpu_wait_us` waits for the GPU to finish),
  `acquire_us` (the wait for a free window
  buffer), `present_us` (the copy and submission after it),
  `frame_total_us` (the sum of the phases without `acquire_us`, so CPU work
  rather than waiting), `latency_us` (from a scripted injection to the end
  of headless rasterization or window submission, not physical scanout),
  damage rectangle and
  pixel counts before and after merging, `raster_pixels` (distinct physical
  pixels drawn, including buffer age repairs but not presentation copies or a
  development overlay), `bytes_copied`, `allocations` (from immediately before the scene's step to the end of the
  matching frame, excluding window startup and work between steps), `buffer_age`.
  Quantities a backend or scene does not produce are `null`.
- `mount`: headless only, one per repeat, before its frames. `build_us` is
  the time `App::new` takes to run the scene's build closure. The mount then
  draws frames until one paints no node, at most 60, because a virtual list
  mounts its rows in the flush after its first layout. `frames` counts them,
  the phase fields and `allocations` sum them, `mount_total_us` adds the
  build to the phases, and `peak_rss_kb` is sampled right after the last of
  them. Renderer creation is not included.
- `repeat_summary`: percentile objects (`median`, `p95`, `p99`, nearest-rank)
  for the total, each phase, and the latency when the scene measures it,
  plus the peak RSS and process CPU time just before the repeat's first
  scripted step and just after its last frame, read from `/proc` on Linux and
  `null` elsewhere. A headless repeat creates its renderer before the first
  sample, so a GPU renderer's pipeline compilation is not charged to the
  frames. A window repeat also excludes its initial layout. The same
  boundaries carry the machine's one-minute load average (`load1_start`,
  `load1_end`). Across
  the repeat, `busy_share` is the share of processor time the whole machine
  spent busy, and `other_busy_share` the share it spent busy on everything
  but this process, which is the one that shows a contaminated run. Both
  come from `/proc/stat` with busy counted as everything but idle and
  iowait, and all of them are `null` where `/proc` is missing.
- `package_energy_uj` and `energy_per_frame_uj` sit in the repeat summary
  too, read from the kernel's RAPL powercap zone for the whole processor
  package at the same two boundaries as the process samples. The energy is
  the whole package over the span the samples cover: the integrated GPU of
  the package and every other process included, so the machine's idle draw
  is in the number. A discrete GPU and the monitor are not. Attributing energy to the frames
  means subtracting the idle power times the span's wall time, and checking
  `other_busy_share` first. `energy_per_frame_uj` divides the span's energy
  by the frames it covers, including warmup, on either backend. The counter
  wraps at the range the kernel reports beside it, which the reader handles
  once; a wrap that crosses the range twice cannot be detected and would
  underreport. Both fields are `null` where the machine exposes no readable
  package counter.
- `summary`: the same percentiles pooled across all repeats.

Allocations are counted by a global counting allocator in this binary only.

## Example

```sh
cargo run --release -p smudge-bench -- --scene s2 --mode damage --backend headless \
    --label my-machine --out s2-damage-headless.jsonl
```
