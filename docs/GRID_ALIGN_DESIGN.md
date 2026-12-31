# Align to grid: analysis and proposal

Status: built with option A, box sizes unchanged (December 2026). "How it works today" and the measurements describe the
code before the change and the prototype.

As built it differs from the proposal in two ways:

* Router ports go on the 16 px grid where they stay at least 24 px apart, and on the 8 px one otherwise. Two ports are
  32 px either side of the middle and three are 80 px apart. At the 40 and 72 px proposed below, a box under a branch
  would always be 8 px out of line.
* *Align to grid* compares ports, not centres, when it looks for lines that are nearly straight, so a box nearly under
  a router's branch comes exactly under it.

Goal: every box and every connecting line sits on the canvas grid, and stays there after dragging, adding, pasting and
Auto-layout.

## Summary

Graphelier already has a 16 px dot grid and a *Snap on / off* switch in the status bar, but snap puts the **top-left corner**
of a box on the grid. Lines leave from the **middle** of a box, and boxes have different widths, so the lines miss the
grid and two snapped boxes often cannot be joined by a straight line.

Proposal:

1. Snap the **centre** of a box to the 16 px grid, everywhere a box is placed.
2. Put ports and lines on the 8 px half grid.
3. Add an **Align to grid** button that moves the boxes of an existing workflow onto the grid.

A throwaway prototype of 1 (in Auto-layout only) and 2 put every box centre and every line segment of 34 sample layouts
on the grid.

## How it works today

| Where | What happens | Effect |
| --- | --- | --- |
| `library::snap_pos` (add from the library, *Add node* tool) | Rounds the top-left corner | The port in the middle is off the grid by an amount that depends on the kind of box |
| `canvas.rs`, node drag | Rounds the **distance** moved, not the place | A box that starts off the grid never gets onto it |
| `select.rs`, `insert` (paste, duplicate) | Rounds each pasted box on its own | Boxes can shift up to 16 px against each other, so straight lines get a jog |
| `layout.rs`, `arrange` | Rounds to whole pixels | Auto-layout ignores the grid |
| `model::port_offsets` | Ports 72 px apart, or closer when there are many | The two ports of a two-way router are 36 px from the middle: off the grid |
| `route.rs` | Runs at half the distance between ports, or 14 px from a box | Lines ignore the grid |
| `App::snap` | Starts as on, never saved | Switching it off is forgotten at the next start |

With snap on, the closest two different boxes can get to being in line (0 means a straight line):

| Pair | Top to bottom | Left to right |
| --- | --- | --- |
| Start and Agent | 2 px | 6 px |
| Agent and Conditional | 1 px | 2 px |
| Conditional and End | 3 px | 8 px |

## What the user sees

* **Align to grid**, a button beside *Auto-layout*. It moves each box to the nearest grid place and keeps the
  arrangement and the view. With two or more boxes selected it moves only those. One undo step. Greyed out when
  everything is already aligned.
* **Snap on / off** stays in the status bar and is remembered between starts. On: dragged, added and pasted boxes land
  on the grid. Off: they go where they are dropped.
* **Auto-layout** and **Arrange selection** always give an aligned result.
* **Lines** always run on the half grid. There is no switch for this. The end stretch of a line follows its port, so it
  is on the grid once its box is.

Opening a workflow moves no box. Its lines can shift by a few pixels.

## Design

### Boxes: snap the centre

One helper replaces `snap_pos`: it takes the top-left corner and the kind, and rounds the centre to 16 px. All box sizes
are even numbers, so saved positions stay whole numbers.

The centre is right in both directions of flow: the ports are in the middle of the top and bottom edges, or of the left
and right edges.

* **Drag**: the centre of the dragged box snaps to the grid. The rest of the selection moves by the same distance.
* **Paste and duplicate**: snap one shift for the whole group, not each box.
* **Auto-layout**: snap when positions are written back in `Ranked::arrange`, before the six arrangements are scored,
  so the choice is made on what will be drawn.
* **Arrange selection**: round the group's shift to 16 px. The 32 px kept clear of other boxes covers the rounding.

### Ports and lines: the 8 px half grid

Lines need 8 px, not 16: the router keeps parallel lines 8 px apart (`TRACK`).

* **Ports**: round each offset in `port_offsets` to 8 px. Two ports move from 36 to 40 px either side of the middle;
  three stay at 72. Where rounding would put two ports on one spot, keep today's offsets. That happens only with 8
  branches flowing left to right.
* **Plain lines**: round the middle run and the runs of a loop. If the gap is too small for the rounded run, keep
  today's place.
* **Lines round a box**: round the search lines in `route::Grid`, and lower the room kept round a box from 12 to 9 px
  to match. If no way is found, search again on today's lines, so no line gets worse than now.
* **Loops**: their heights (20, 14, 36, 42) become 24, 16, 40, 48. Rounding the current ones makes two loops share a
  height; the prototype hit this.

### The Align to grid button

`layout::align(g, ids)`, a pure function like `arrange_selection`:

1. Group linked boxes whose centres are within 8 px of each other across the flow, and round each group as one.
   Rounding them separately can push a nearly straight pair 16 px apart. Workflows built with today's snap, flowing left
   to right, hit exactly this.
2. Round everything else on its own.
3. If a box now covers one it did not cover before, move it to the nearest free grid place.

## Measurements

Method: a copy of the project, the real Auto-layout and router, every importable file in `fixtures/` in both directions
(34 layouts, 216 boxes, 234 lines).

| | Today | Boxes only | Boxes, ports and lines |
| --- | --- | --- | --- |
| Box centres on the 16 px grid | 0 of 216 | 216 of 216 | 216 of 216 |
| Line segments on the 8 px grid | 42 of 552 | 326 of 562 | **562 of 562** |
| Boxes overlapping, lines behind a box | 0, 0 | 0, 0 | 0, 0 |
| Crossings | 24 | 23 | 23 |
| Turns | 318 | 328 | 328 |
| Straight lines | 102 | 101 | 101 |
| Stretches under 8 px in bent lines | 5 | 5 | 1 |
| Total line length | 59,125 | 59,266 | 58,886 |
| Area of the drawings | | +0.1% | +0.1% |

The cost is about 3% more turns. "Boxes only" shows that snapping boxes is not enough.

The prototype did not cover the Align button, dragging, pasting, or how it looks in the running app.

## Decision needed: the edges of the boxes

With centres on the grid, the **edges** of a box are 1 to 5 px off the dots, because the sizes (218 × 74, 220 × 70,
220 × 66, 150 × 54) are not multiples of the grid.

| Option | For | Against |
| --- | --- | --- |
| **A. Keep the sizes** (recommended first step) | No change to the Figma sizes or to saved workflows | Box edges sit slightly off the dots |
| B. Resize to 224 × 80, 224 × 64 and 160 × 64 | Edges land on the grid or half grid too | Leaves the Figma sizes; saved positions are corners, so every saved workflow has to be shifted on opening or its straight lines get a 2 px jog |

Build A, look at it in the app, and do B only if the edges bother you. Nothing in A has to be redone for B.

## Steps

| Step | Where |
| --- | --- |
| 1. Snap centres: add, drag, paste, Auto-layout, Arrange selection | `library.rs`, `canvas.rs`, `select.rs`, `layout.rs` |
| 2. Ports and lines on the half grid | `model.rs`, `route.rs` |
| 3. Align to grid button; remember Snap | `layout.rs`, `canvas.rs`, `config.rs`, `chrome.rs` |
| 4. Documents | `docs/agents/ui.md`, `docs/guide/building-workflows.md`, `docs/USER_FEATURES.md` |

Steps 1 and 2 belong in one change: either alone leaves lines off the grid.

## Tests

* All sample workflows, both directions: every centre on 16 px, every line segment on 8 px, no overlap, no line behind a
  box.
* Each pair of box kinds, placed in line with snap on, is joined by a straight line.
* Dragging an off-grid box puts it on the grid; a dragged or pasted group keeps its shape.
* Align: running it twice changes nothing more, a nearly straight pair becomes straight, nothing new overlaps, one undo
  restores everything.
* Four existing tests failed in the prototype. `port_offsets_are_centred` and `a_line_with_nothing_in_its_way_keeps_the_plain_shape`
  hold exact positions and need new ones; `loops_run_at_different_heights` should pass with the new
  loop heights (not tried); `laid_out_workflows_stay_tidy`
  allows 215 turns and the prototype has 220. The other layout, routing, canvas, selection and window tests passed.

## Limits

* "Asks" and handoff lines are straight slanted lines that the router does not handle, so they stay off the grid (P20 in
  `PENDING_WORK.md`).
* The line being dragged from a port follows the pointer; it goes onto the grid when it is dropped.
* The grid stays at 16 px. A choice of size would break the port and line spacing above.
* Exported Python and the project format do not change. Aligning a shared workflow rewrites its `graphelier.layout.json`.
