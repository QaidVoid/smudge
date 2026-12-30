# Anatomy of a frame

<p class="lead">Every frame, windowed or headless, runs the same pipeline. Each stage does work only for what changed, and the output is a display list plus rectangles covering the pixels that may have changed since the last frame.</p>

```text
 messages ─► flush ─► layout ─► paint ─► display list ─► damage ─► raster ─► present
 timers      and      only if   only     replays          old vs    only the   only the
 tick        apply    a size    marked   cached ops       new       damaged    damaged
                      changed   nodes                     bounds    rects      region
```

## 1. Messages, timers and the tick

The frame first delivers the values other threads sent through the app's channels. Each channel's handler runs inside the owner that created the channel, and delivers at most what the queue held when the frame reached it. The timers that are due on the app's clock fire next. Last, if the app installed a tick with `App::set_tick` and is active, it runs with the frame's time. Animations write signals here, and so can the handlers and timers before it. Tasks are not polled in a frame. The driver polls them once per turn with `App::run_tasks`, so that several windows do not run them several times.

## 2. Flush and apply

Signal writes since the last frame have marked the bindings that read them. The flush runs those bindings in the order they were woken. A binding does not touch the tree directly: it queues an update, such as "set this label's text" or "set this panel's background".

The frame then applies the queued updates to the tree. Each update marks its node with what it invalidates: a text or size change marks layout, a color change marks paint only. Applying can wake more bindings, so flush and apply repeat until nothing is left.

## 3. Layout

If any node was marked for layout, the tree is laid out with flexbox and block rules. Nodes whose size inputs did not change keep their cached measurements, so a text change in one label measures that label and the containers around it.

A text that changes often can keep its size, such as a clock or a counter with digits of one width. The frame first measures such a text again for every size the last layout asked it for. When all the answers are the same, the layout of the nodes around it still holds, so the text only repaints and no layout runs. This holds for labels and rich text, and for a widget that [says so of itself](/guide/recipes/custom-drawing#a-reusable-widget). A change of a style that the layout reads always lays the tree out.

A flex or grid box with a width and a height in pixels that neither grows nor shrinks, such as a panel of a dashboard, has the same size whatever is in it. When everything that changed lies in such boxes, the frame lays out these boxes alone, each from its own size, and also leaves the nodes outside of them out of the steps below. A box with limits on its size, one that hides or is absolutely positioned, and one around the rows of a virtual list or around a container are laid out with the whole tree.

After layout, the frame computes each node's rectangle in window coordinates. A node whose rectangle moved is marked for paint; a node that stayed put is not.

A scroll is special. Widgets paint in coordinates that leave out their ancestors' scroll offsets, so a scrolled node's paint does not change when it moves. Only its window rectangle changes, and the scroll container wraps its content in an offset. Scrolling a thousand rows therefore repaints none of them.

A row of a virtual list is special in the same way. The rows above it come and go while the list scrolls, which moves it in the layout, so it paints from its own top, and the layout keeps the place of that top beside it. Only the place changes when a row above enters or leaves. Rows also keep their fraction of a pixel, so none becomes a pixel taller or shorter because of the others.

## 4. Paint

Each node marked for paint asks its widget to paint again, which produces a short list of operations: fill this rounded rectangle, stroke this border, draw these glyphs. Every other node keeps the operations it produced last time. In a typical interaction, one to a few nodes paint per frame.

## 5. Display list

The frame walks the tree and concatenates the nodes' cached operations, in paint order, into the display list, with clip, offset and place items around the subtrees that clip, scroll or are rows of a virtual list. A renderer adds the places and offsets around an operation to its coordinates. The places and offsets of far rows cancel each other out, so the sum is taken in double precision. The damage, the CPU renderer and the Android encoder ask `Shift` in `smudge-core` for it, and the GPU renderer keeps the same sum in its transform. The display list is the whole frame, described once, for any renderer.

A node with a transform adds a transform item around its subtree. Its own coordinates and those of everything in it stay the ones it would have without it, so a node that only turns repaints and lays out nothing. Such a node lies on a plane of its own, and each node keeps the number of its plane. The damage, the pointer, the accessibility tree and what hangs on the node go through the planes to the window or back, and a node outside of every transform is on plane zero, which costs one comparison. What lies in a turned node is never left out, is no piece and is not moved as pixels by a scroll.

A subtree that lies outside its clip, such as a row that is scrolled away, is left out of the list. For that, each node keeps one rectangle around everything that its subtree draws and every box in it that can take the pointer. A node that clips keeps only what it draws itself, because its children cannot reach out of it. The rectangle is in the node's own coordinates, so a scroll leaves it alone, and only the way up from a node that was laid out or painted differently is found again. The pointer uses the same rectangles to find what it is over, and the focus and the accessibility tree do not use them. A list with pieces leaves nothing out, because a piece stays the same while it scrolls.

A renderer that keeps what it made of a part of the picture asks for pieces with `App::mark_pieces`. The list then also names the subtrees whose drawing is the same as in the list before, each with the id of its node and a version, and stays complete otherwise. The number of a list becomes the version of every node that paints anew in it and of the nodes around it, up to the root or to the top of its overlay. A scroll changes only the scroll container and what is around it, so the rows in it stay the same pieces. A subtree is not one piece while something in it can scroll, draws external content or lies outside its clip, where it has not painted yet. Neither is one whose descendants draw a lot, so the list looks for pieces among its children instead. Without that call a list names none, and nothing is counted.

## 6. Damage

Each node that painted again reports two rectangles: where it drew last frame and where it draws now. A node that moved without repainting, such as a scrolled row, reports its old and new positions, unless its clip hides them. Together these are the frame's damage, in logical pixels. A node whose transform changed reports the upright rectangles around everything in it, before and after.

### Damage under a filter

A node with a `filter` or a `backdrop_filter` draws pixels that depend on others around them. Such a node adds the damage that reaches it, grown by the reach of its blur and cut to where the node draws. The nodes with filters are visited in paint order, so one that shows another through its glass sees what that one added. The renderers never read the finished picture for what lies behind a node, because it also holds what was drawn above. They draw the items before the node again into a buffer beside it, only as far as the blur reaches.

### Damage inside a node

A node that painted again can draw much of what it drew before, such as a canvas with a crosshair over a plot. When its clip, its place on the screen and the number of its operations are the same, the pass compares the operations one by one and reports only the old and the new bounds of those that differ. Text and paths are equal when their glyphs or segments are, and an image when it is the same one at the same size. External content always counts as changed, because every paint registers it anew. A node that adds or removes an operation reports its whole bounds as before, and so does one with another opacity or other rounded corners to clip to. So a drawing repaints least when it keeps the number and the order of its shapes.

Paint bounds and each clip, including nested clips, are scaled and rounded outward to physical pixels separately. They are clamped to the surface before being intersected, so a pixel partly covered by a clip is not missed. An empty result needs no repaint, and a single surviving rectangle passes through unchanged. An explicit full repaint returns the whole surface without converting or merging the collected rectangles.

With multiple rectangles, each rectangle marks the 32 by 32 physical pixel tiles it touches. Each occupied tile keeps the bounding rectangle of the pieces inside it, not the whole tile. The accumulator sorts the occupied tiles in row order, makes a run out of each stretch of adjacent occupied tiles in a row, and combines runs in consecutive rows only when their start and end columns match. Each result is the bounding rectangle of the damage bounds in its run or combined runs. The results do not overlap, but can include unchanged pixels. The buffers are reused across frames, and only occupied tiles need to be cleared.

If any one input rectangle exceeds 60 percent of the surface, the merge returns one full-surface rectangle without building the grid. Otherwise the grid uses the same cutoff on the sum of the bounding areas inside the tiles, before combining runs. If the surface would need more than 262,144 tiles, the accumulator instead splits at the rectangles' top and bottom edges and merges overlapping or touching horizontal spans in each slab. The cutoff then applies to the exact union area. A large rectangle count alone never forces a full repaint.

The output is still a list of rectangles for the renderer and presenter. See [the headless tile damage comparison](/internals/performance#tile-damage-headless) for the measured effect on scattered changes.

A window that draws every changed frame as a whole only needs to know whether anything changed. It turns the areas off with `App::set_damage_areas`, and the damage is then the whole surface as soon as one rectangle touches a pixel of it. The window on Android does so, except while the devtools show, because their overlay marks the areas.

When an app animates with a tick and a frame comes out with no damage, the window skips the present, because the screen already shows that picture. A frame the window system asked for, for example after the window was uncovered, presents in full to restore it.

## 7. Raster

The CPU renderer keeps last frame's pixels. For each damaged rectangle, it clips the display list to that rectangle, skips every operation that does not intersect it, and draws the rest. Pixels outside the damage are never touched, so the result is identical to drawing the whole frame, at the cost of the damaged area. Glyphs are rasterized once into a cache and reused.

On native targets, a large repaint can split the destination into horizontal bands at 32-physical-pixel tile row boundaries. The caller draws one band and can launch up to three more, depending on available parallelism and the rows the damage reaches. They share the display list and a prepared replay plan, with separate destination slices and scratch space. The calling thread prepares glyph masks before dispatch. A damaged area under 500,000 pixels, or a frame whose glyph masks cannot all be kept resident, stays on the caller. When the damage list does not cheaply establish enough distinct pixels, it also stays serial. The web renderer always uses one thread.

External content stays in a separate table on the calling thread. The CPU renderer draws eligible external fallback images after the bands join, with their original clips and offsets. If drawing them last would change paint order within the damage, or if they are inside an opacity group, the frame stays serial.

The GPU renderer draws the whole display list every frame. Damage still decides whether a frame happens at all.

## 8. Present

On the desktop, the window asks the platform which of its buffers it is about to reuse and how old that buffer's contents are. When the platform reports the age, the window copies only the damaged rectangles into the buffer and tells the compositor which region changed. When it cannot, the whole surface is copied.

## What a small change costs

A press on the counter's button, from the [quick start](/guide/quick-start):

| Stage | Work |
|---|---|
| Flush | The label's text closure runs once. |
| Layout | The label measures its new text. The column around it checks whether its size changed. |
| Paint | The label and the button, whose pressed color changed. |
| Damage | Small rectangles around the label and button. |
| Raster and present | Those rectangles, typically a few thousand pixels with CPU rendering and partial presentation. |
