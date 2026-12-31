# Better auto-arrange: analysis and proposal

Status: phases 1 to 3 are built, and of phase 4 the simpler card below 60%, tighter fit margins the offer of the better-fitting direction, the folding of long chains, the "back to X" tags and arranging only the selection (December 2026). "How it works today" and the measurements describe
the code before phase 1.

Phase 3 as built differs from the proposal below: lanes did not help every graph, so auto-layout tries six arrangements
and keeps the one whose routed lines are tidiest. This picks among orders and lanes by crossings, turns and length, not
by aspect ratio, and layering is not repeated. On 17 sample workflows in both directions, against phase 2: crossings 33
to 27, turns 372 to 362, total line length and fitted size about the same.

Goal: after **Auto-layout**, as many blocks and connecting lines as possible are visible and easy to follow.

## Summary

The main problem is not where the blocks go. It is that **connecting lines and branch labels are drawn without
looking at the blocks**, and are painted underneath them. A line that passes behind a card looks as if it starts or
ends there.

Recommended order:

1. Small fixes to labels, port order, loop spacing and hover highlighting.
2. Route lines around cards.
3. Give long and returning edges their own lane in the layout.
4. Make a large graph readable when fitted to the window.

A throwaway prototype of most of 1 to 3 removed 25 of 27 "line behind a card" cases on the sample graphs.

## How it works today

`layout.rs` is a layered (Sugiyama) layout: DFS to find back edges, longest-path layers, six barycentre sweeps,
then each layer is placed by the mean of its parents or children. `canvas.rs` then draws each edge on its own:
`elbow` for a forward edge (one horizontal run halfway between the ports), `back_edge` for a returning one (down,
round the right side, into the top).

| Cause | Where | Effect |
| --- | --- | --- |
| No placeholder ("dummy") nodes for an edge spanning several layers | `layout.rs`, layering | The line runs straight through the cards in between |
| Ordering ignores which port an edge leaves from | `layout.rs`, barycentre sweeps | Router branches cross each other just under the router |
| A layer is shifted by the average of all wishes | `layout.rs`, `place` | Chains that could be straight get jogs |
| Every horizontal run between two layers is at the same height | `canvas.rs`, `elbow` | Separate branches merge into one line |
| All returning edges share one height at source and target | `canvas.rs`, `back_edge` | Loops into one node merge; which worker returns cannot be traced |
| Label sits at 56% of the horizontal run | `canvas.rs`, `forward_edge` | A label lands on a neighbouring branch's line |
| Labels and lines are painted before cards | `canvas.rs`, `canvas_ui` | A label under a card disappears |
| Only real edges are used | `layout.rs` | A node reached only by a handoff or "asks" line has no parent and is put in the top layer |
| Fit-to-view shrinks text with the graph, down to 25% | `canvas.rs`, `fit_to_view`, `draw_node` | A tall or wide graph fits but cannot be read |

The handoff row and the port-order effect come from reading the code; the others also show in the measurements or
in rendered pictures.

## Measurements

Method: a copy of the project, the real `auto_layout` and the real routing functions, at 100% zoom, top to bottom.
"Behind a card" counts a line crossing a card that is neither its source nor its target. "Merged" is the length in
pixels where two unrelated lines lie on top of each other. Fit zoom assumes a canvas of about 886 x 730 (1440 x 920
window with both side panels open). Label width is estimated, not measured by egui. `supervisor` (one router, four
workers returning) and `review_loop` (nested retry loops) were written for this test; they are not in `fixtures/`.

Current layout -> prototype:

| Graph | Behind a card | Crossings | Merged px | Labels under a card | Fit zoom |
| --- | --- | --- | --- | --- | --- |
| dev_pipeline (13 nodes) | 10 -> 0 | 5 -> 6 | 42 -> 0 | 2/7 -> 0 | 37% -> 36% |
| workflow_object | 5 -> 0 | 2 -> 3 | 40 -> 0 | 0 -> 0 | 45% -> 46% |
| supervisor | 4 -> 2 | 8 -> 11 | 0 -> 0 | 1/5 -> 0 | 74% -> 65% |
| review_loop | 3 -> 0 | 3 -> 4 | 56 -> 0 | 1/7 -> 0 | 52% -> 47% |
| command_authoring | 2 -> 0 | 1 -> 1 | 0 -> 0 | none | 77% -> 76% |
| react_agent | 1 -> 0 | 0 -> 0 | 16 -> 0 | 1/2 -> 0 | 90% -> 100% |
| all sample graphs | 27 -> 2 | 21 -> 28 | 260 -> 0 | 5 -> 0 | |

What the prototype does not prove:

* **Crossings went up.** Giving every line its own path probably exposes crossings that were hidden by merging. A
  finished version needs better ordering, and `supervisor` shows loops are the hard case.
* It leaves small jogs in long lines, and label-to-label collisions remain (2 in `workflow_object`, 2 in
  `review_loop`).
* It covers top to bottom only, was not run inside the app, and routes lines from the layout's own lanes, not from
  card positions as proposed below.

## Research

* The layered method is the right family for workflow graphs, and is what dagre and ELK use. ELK splits it into
  cycle breaking, layering, crossing minimisation, node placement and edge routing
  ([ELK overview](https://eclipse.dev/elk/blog/posts/2025/25-08-21-layered.html)). Graphelier has the first three in basic
  form, a weak fourth and no fifth.
* Reducing crossings matters most for understanding; fewer bends and symmetry matter less
  ([Purchase 1997](https://link.springer.com/content/pdf/10.1007/3-540-63938-1_67.pdf)).
* For straight, compact placement the usual method is Brandes-Köpf; use it with the
  [published erratum](https://arxiv.org/pdf/2008.01252). A simpler least-squares placement that keeps the order (used
  in the prototype) is a reasonable first step.
* ELK can keep the order written in the source where that costs no crossings
  ([model order](https://eclipse.dev/elk/reference/options/org-eclipse-elk-layered-considerModelOrder-strategy.html)).
  Branch order in a router is worth keeping the same way.
* Routing lines around boxes in an editor where boxes move: build a grid from the box edges, search it, then push
  overlapping segments apart (Wybrow, Marriott, Stuckey, as in
  [libavoid](https://github.com/boxabirds/libavoid-rust), LGPL).

### Use a library instead?

| Option | Verdict |
| --- | --- |
| [elkjs / ELK](https://eclipse.dev/elk/reference/algorithms/org-eclipse-elk-layered.html) | Best quality, but JavaScript / Java: not for a Rust binary |
| [rust-sugiyama](https://lib.rs/crates/rust-sugiyama), [dagre port](https://docs.rs/dagre) | Would replace the part that is mostly fine; brings dependencies; routing still has to fit Graphelier's ports and dragging |
| [graphlay](https://docs.rs/graphlay/latest/graphlay/) | Says it has layering and orthogonal routing; not evaluated |
| Extend `layout.rs` and add a router | **Recommended.** Keeps the app dependency-light (AGENTS.md); graphs are small |
| Force-directed layout | No: loses the direction of flow |

## Proposal

### Phase 1: small fixes

* Put a branch label on a piece of line that only that branch uses (the last drop into the target), and draw labels
  after cards.
* Visit and order a router's targets by port, so branch order and left-to-right order agree.
* Give each returning edge its own heights as well as its own side offset.
* Hovering or selecting a node draws its lines on top, highlighted, and dims the rest. This helps every graph,
  including hand-arranged ones, and needs no layout change.
* Count handoff and "asks" links when choosing layers (not for drawing).

### Phase 2: a router (`src/route.rs`)

One pure function, cards and edges in, polylines and label positions out, used for painting, hit testing, the
minimap and the drag preview. It works from **card positions**, so it also serves dragged and saved graphs, and no
project format changes.

* A straight or single-bend path when nothing is in the way (today's look).
* Otherwise the cheapest orthogonal path around the cards, penalising length, bends and crossings.
* Separate tracks for runs that would overlap; edges from the same port may share a trunk.
* Cache the result until a card moves.

Storing routes from the layout instead is simpler but goes stale on the first drag, so it is not recommended.

### Phase 3: layout

* Dummy nodes for long and returning edges, so the layout reserves a lane for them.
* Port-aware barycentre plus swapping neighbours, keeping the best of several passes.
* Least-squares or Brandes-Köpf placement, favouring straight long edges.
* Gap between layers grows with the number of tracks in it.

### Phase 4: seeing the whole graph

Better routing does not make a 13-node chain fit: `dev_pipeline` fits at about 36% today and after.

* Below about 60% zoom draw a simpler card (icon and a larger name) so text stays readable.
* Auto-layout picks the direction with the larger fit zoom, or offers it. Today left to right is usually worse for
  long chains (`dev_pipeline`: 25%).
* Fold long straight chains into columns (ELK calls this wrapping).
* Tighten the fit margins, and offer a fit that hides the side panels.
* Optional: show a return to a much earlier node as a small "back to X" tag, shown as a line on hover. This is the
  most effective answer for supervisor-style graphs.
* **Arrange selection**, leaving other cards where they are.

## Patents and licences

Checked December 2026 with a short web search. This is **not legal advice** and not a freedom-to-operate search.

**Techniques used here.** All were published long ago: layered layout and barycentre ordering (Sugiyama et al.,
1981), least-squares placement keeping an order (pool adjacent violators, 1950s), A* (1968), network simplex layering
(Gansner et al., 1993), Brandes-Köpf (2001), orthogonal routing over a visibility graph (Wybrow et al., 2009). No
patent on any of them turned up, which does not prove that none exists.

**Patents found nearby:**

| Patent | What it claims | Status shown by Google Patents | Rule for Graphelier |
| --- | --- | --- | --- |
| [US 12,013,896](https://patents.google.com/patent/US12013896) (MagnaView) | Ranking nodes from a set of weighted paths | Active, to 2039 | Rank from the graph's edges only. Do not order nodes by run paths or their frequency |
| [US 7,932,907](https://patents.google.com/patent/US7932907B2/en) (Microsoft) | Layering repeated until a wanted aspect ratio is met | Shown as lapsed in 2015 for unpaid fees | Avoid anyway: fold chains by a fixed length, with no aspect-ratio search |
| [US 12,526,253](https://patents.google.com/patent/US12526253B1/en) (Wishpond, now Salescloser) | Editing a conversation graph from natural-language prompts, with layout | Active, to 2045 | Not what this proposal does. Check it before adding natural-language graph editing |

**Attribution.** Using a published algorithm creates no duty to say so. Licences attach to code: copy none. In
particular libavoid is [LGPL 2.1](https://www.adaptagrams.org/); do not port or translate it. Write `route.rs` as a
plain A* over lines taken from the card edges. The references in this document are for readers, not an obligation.

## Tests

Turn the measurements into unit tests over `fixtures/`: no line behind a card, no merged unrelated lines, no label
under a card, plus a ceiling on crossings so a change cannot quietly make it worse. Add the supervisor and retry-loop
graphs as fixtures. Keep the existing no-overlap and no-hang tests.

## Constraints

* Only positions and drawing change. Exported Python, and the byte-identical rule for untouched imports, are not
  affected.
* Saved positions stay as they are until **Auto-layout** is clicked. Opening a project lays out only nodes without a
  position (`projectdir.rs`), which can still overlap hand-placed ones.
* Left to right must be handled by the same code with swapped axes, as now.
* Update `docs/agents/ui.md`, `import-export.md`, `gaps.md`, `README.md` and `docs/USER_FEATURES.md` with the code.
  Waypoint dragging (P21 in `PENDING_WORK.md`) stays a separate item and would sit on top of the router.
