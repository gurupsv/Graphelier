//! Layered auto-layout for graphs that have no coordinates (imported code).
//!
//! 1. Cycles are broken by ignoring DFS *back edges* (so agent <-> tools loops lay out as a
//!    clean top-to-bottom flow; the back edge is drawn as a loop on the canvas).
//! 2. Nodes are assigned to layers by longest path from the roots; `End` sinks to the bottom.
//! 3. An edge that skips layers (or loops back over them) gets a placeholder in each, which keeps a lane free for it.
//! 4. Order within layers: barycentre sweeps and swaps of neighbours, keeping the order with the fewest crossings.
//! 5. Positions across a layer are the least-squares fit to the neighbours that keeps that order, favouring straight
//!    lanes. A gap between layers grows with the number of lines that turn in it.
//!
//! Lanes help some graphs and hurt others, so steps 3 to 5 are done in a few ways, the lines of each are routed, and
//! the arrangement with the tidiest lines (few crossings, then few turns, then short) is kept.
//!
//! Every card ends with its centre on the canvas grid. `align` puts cards that stand elsewhere on it.

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Pos2, Rect, Vec2};

use crate::model::{snapped, Graph, Kind, NodeId, GRID, HALF_GRID};

const H_GAP: f32 = 56.0;
const V_GAP: f32 = 56.0;
/// Extra room under a layer containing a conditional (for its edge labels).
const COND_EXTRA: f32 = 40.0;
const TOP: f32 = 100.0;
const CENTER_X: f32 = 443.0;
/// Left to right: room between layers (for edge labels) and between the nodes of one layer.
const LR_LAYER_GAP: f32 = 90.0;
const LR_NODE_GAP: f32 = 36.0;
const LR_LEFT: f32 = 40.0;
const LR_CENTER_Y: f32 = 300.0;
/// The room a lane takes in a layer, and the space between two lanes side by side.
const LANE: f32 = 8.0;
const LANE_GAP: f32 = 16.0;
/// Room a gap between layers needs for each line that turns in it, beside what its ends take.
const TRACK: f32 = 8.0;
const TRACK_ENDS: f32 = 40.0;

/// A straight chain of more blocks than this is folded into columns (rows, left to right) of at most this many. A fixed
/// length on purpose: the shape of the whole drawing is never searched for.
const COLUMN: usize = 8;
/// The room between those columns, where the line from the foot of one runs up to the head of the next.
const FOLD_GAP: f32 = 120.0;

/// Lays the graph out in the direction its settings say. Left to right is the same algorithm with the two axes swapped:
/// "width" runs down a layer and "height" along the flow.
pub fn auto_layout(g: &mut Graph) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }
    let idx: HashMap<NodeId, usize> = g.nodes.iter().enumerate().map(|(i, nd)| (nd.id, i)).collect();
    let lr = g.settings.left_to_right;
    let w: Vec<f32> = g.nodes.iter().map(|nd| if lr { nd.kind.size().y } else { nd.kind.size().x }).collect();
    let h: Vec<f32> = g.nodes.iter().map(|nd| if lr { nd.kind.size().x } else { nd.kind.size().y }).collect();

    let mut out: Vec<Vec<usize>> = vec![vec![]; n];
    let mut has_in = vec![false; n];
    // Where on its source each link leaves: -0.5 (first port) to 0.5 (last). Targets are visited and ordered by it, so
    // a router's branches keep the order of their ports and do not cross under the card.
    let mut port_at: HashMap<(usize, usize), f32> = HashMap::new();
    let mut links: Vec<&crate::model::Edge> = g.edges.iter().collect();
    links.sort_by_key(|e| e.port);
    for e in links {
        if let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to)) {
            if a != b && !out[a].contains(&b) {
                let count = g.output_count(&g.nodes[a]).max(1) as f32;
                port_at.insert((a, b), (e.port as f32 + 0.5) / count - 0.5);
                out[a].push(b);
                has_in[b] = true;
            }
        }
    }
    // Handoff and "asks" links are not edges, but a node reached only through one belongs below its agent, not at the top.
    let by_edge = has_in.clone();
    for (a, node) in g.nodes.iter().enumerate() {
        if node.kind != Kind::Agent || g.is_imported(node.id) {
            continue;
        }
        let asked = node.cfg.subagents.iter().map(|s| (s, true));
        for (name, asks) in node.cfg.handoffs.iter().map(|s| (s, false)).chain(asked) {
            let found = g.nodes.iter().position(|m| m.ident == name.trim() && (!asks || m.kind == Kind::Agent));
            if let Some(b) = found.filter(|&b| b != a && !by_edge[b] && !out[a].contains(&b)) {
                out[a].push(b);
                has_in[b] = true;
            }
        }
    }

    // ---- roots, then DFS to find back edges ----
    let mut roots: Vec<usize> = vec![];
    if let Some(s) = g.nodes.iter().position(|nd| nd.kind == Kind::Start) {
        roots.push(s);
    }
    for (i, &hi) in has_in.iter().enumerate() {
        if !hi && !roots.contains(&i) {
            roots.push(i);
        }
    }
    for i in 0..n {
        if !roots.contains(&i) {
            roots.push(i);
        }
    }
    let mut state = vec![0u8; n];
    let mut back: HashSet<(usize, usize)> = HashSet::new();
    for &r in &roots {
        if state[r] != 0 {
            continue;
        }
        state[r] = 1;
        let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
        while let Some(&(v, k)) = stack.last() {
            if k < out[v].len() {
                stack.last_mut().unwrap().1 += 1;
                let nx = out[v][k];
                match state[nx] {
                    0 => {
                        state[nx] = 1;
                        stack.push((nx, 0));
                    }
                    1 => {
                        back.insert((v, nx));
                    }
                    _ => {}
                }
            } else {
                state[v] = 2;
                stack.pop();
            }
        }
    }

    // forward adjacency
    let mut par: Vec<Vec<usize>> = vec![vec![]; n];
    let mut chd: Vec<Vec<usize>> = vec![vec![]; n];
    for (a, outs) in out.iter().enumerate() {
        for &b in outs {
            if !back.contains(&(a, b)) {
                chd[a].push(b);
                par[b].push(a);
            }
        }
    }

    // ---- layering (longest path, Kahn) ----
    let mut indeg: Vec<usize> = par.iter().map(|p| p.len()).collect();
    let mut layer = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut head = 0;
    while head < queue.len() {
        let v = queue[head];
        head += 1;
        for &c in &chd[v] {
            layer[c] = layer[c].max(layer[v] + 1);
            indeg[c] -= 1;
            if indeg[c] == 0 {
                queue.push(c);
            }
        }
    }
    let end = g.nodes.iter().position(|nd| nd.kind == Kind::End);
    if let Some(e) = end {
        let max_other = (0..n).filter(|&i| i != e).map(|i| layer[i]).max().unwrap_or(0);
        if chd[e].is_empty() {
            layer[e] = layer[e].max(max_other + usize::from(max_other >= layer[e]));
        }
    }
    let n_layers = layer.iter().copied().max().unwrap_or(0) + 1;
    let mut layers: Vec<Vec<usize>> = vec![vec![]; n_layers];
    for i in 0..n {
        layers[layer[i]].push(i);
    }

    let mut drawn: HashSet<(usize, usize)> = HashSet::new();
    for e in &g.edges {
        if let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to)) {
            drawn.insert((a, b));
        }
    }
    let ranked = Ranked { out, back, drawn, port_at, layer, layers, w, h };
    let mut best: Option<(u32, Vec<Pos2>)> = None;
    for long in [true, false] {
        for loops in [Loops::Anywhere, Loops::Last, Loops::Without] {
            ranked.arrange(g, long, loops);
            let score = untidiness(g);
            if best.as_ref().is_none_or(|b| score < b.0) {
                best = Some((score, g.nodes.iter().map(|nd| nd.pos).collect()));
            }
        }
    }
    for (node, pos) in g.nodes.iter_mut().zip(best.map(|b| b.1).unwrap_or_default()) {
        node.pos = pos;
    }
}

/// The room kept between a re-arranged selection and the blocks that were left alone.
const CLEAR: f32 = 32.0;

/// Lays out the blocks in `ids` among themselves, by the links between them, around the middle of where they were.
/// No other block moves: where the result would cover one, it goes to the nearest place that is clear.
pub fn arrange_selection(g: &mut Graph, ids: &[NodeId]) {
    let chosen = |id: NodeId| ids.contains(&id);
    let mut part = g.clone_for_run();
    part.nodes.retain(|n| chosen(n.id));
    part.edges.retain(|e| chosen(e.from) && chosen(e.to));
    if part.nodes.len() < 2 {
        return;
    }
    let card = |n: &crate::model::Node| Rect::from_min_size(n.pos, n.kind.size());
    let bounds = |nodes: &[crate::model::Node]| nodes.iter().fold(Rect::NOTHING, |bb, n| bb.union(card(n)));
    let before = bounds(&part.nodes).center();
    auto_layout(&mut part);
    let back = before - bounds(&part.nodes).center();
    let cards: Vec<Rect> = part.nodes.iter().map(|n| card(n).translate(back)).collect();
    let others: Vec<Rect> = g.nodes.iter().filter(|n| !chosen(n.id)).map(|n| card(n).expand(CLEAR)).collect();
    // by whole grid steps, so that the cards stay on the grid; `CLEAR` leaves room for the rounding
    let shift = back + clear_shift(&cards, &others);
    let shift = vec2(snapped(shift.x, GRID), snapped(shift.y, GRID));
    for n in &part.nodes {
        if let Some(node) = g.node_mut(n.id) {
            node.pos = n.pos + shift;
        }
    }
}

/// Whether the centres of the cards in `ids` are on the grid.
pub fn aligned(g: &Graph, ids: &[NodeId]) -> bool {
    g.nodes.iter().filter(|n| ids.contains(&n.id)).all(|n| (n.kind.on_grid(n.pos) - n.pos).length() < 0.01)
}

/// Moves the cards in `ids` to the nearest place on the grid, keeping the arrangement. Ports that are joined and
/// nearly in line come exactly in line. A card that would newly cover another goes to the nearest place that is free.
pub fn align(g: &mut Graph, ids: &[NodeId]) {
    let lr = g.settings.left_to_right;
    let across = |p: Pos2| if lr { p.y } else { p.x };
    let card = |n: &crate::model::Node, corner: Pos2| Rect::from_min_size(corner, n.kind.size());
    let chosen: Vec<usize> = (0..g.nodes.len()).filter(|&i| ids.contains(&g.nodes[i].id)).collect();
    let centres: Vec<Pos2> = g.nodes.iter().map(|n| card(n, n.pos).center()).collect();

    // ---- lines that are nearly straight: their cards are moved across the flow as one ----
    // Each card has a group and how far it is to stand from the group's line, a whole number of grid steps.
    let mut group: Vec<(usize, f32)> = (0..g.nodes.len()).map(|i| (i, 0.0)).collect();
    let mut nearly: Vec<(f32, usize, usize, f32)> = vec![];
    for e in &g.edges {
        let at = |id| chosen.iter().copied().find(|&i| g.nodes[i].id == id);
        let (Some(a), Some(b)) = (at(e.from), at(e.to)) else { continue };
        let (Some(out), Some(into)) = (g.out_port(e.from, e.port), g.in_port(e.to, e.to_port)) else { continue };
        // where the centre of `b` stands from that of `a` when the line is straight
        let apart = (across(out) - across(centres[a])) - (across(into) - across(centres[b]));
        let bend = (across(into) - across(out)).abs();
        if a != b && bend <= HALF_GRID && (apart - snapped(apart, GRID)).abs() < 0.01 {
            nearly.push((bend, a, b, apart));
        }
    }
    nearly.sort_by(|x, y| x.0.total_cmp(&y.0));
    for (_, a, b, apart) in nearly {
        let ((ga, from_a), (gb, from_b)) = (group[a], group[b]);
        if ga == gb {
            continue;
        }
        let by = from_a + apart - from_b;
        let joined: Vec<(usize, f32)> =
            chosen.iter().filter_map(|&i| if group[i].0 == ga { Some((i, group[i].1)) } else { (group[i].0 == gb).then(|| (i, group[i].1 + by)) }).collect();
        // a long row of small steps is a slant, not a line that is nearly straight
        let lines = || joined.iter().map(|&(i, from)| across(centres[i]) - from);
        if lines().fold(f32::MIN, f32::max) - lines().fold(f32::MAX, f32::min) <= HALF_GRID {
            for (i, from) in joined {
                group[i] = (ga, from);
            }
        }
    }

    // ---- the nearest places ----
    let before: Vec<Rect> = g.nodes.iter().map(|n| card(n, n.pos)).collect();
    let mut after = before.clone();
    for &i in &chosen {
        let line: Vec<f32> = chosen.iter().filter(|&&j| group[j].0 == group[i].0).map(|&j| across(centres[j]) - group[j].1).collect();
        let to = snapped(line.iter().sum::<f32>() / line.len() as f32, GRID) + group[i].1;
        let c = centres[i];
        let c = if lr { pos2(snapped(c.x, GRID), to) } else { pos2(to, snapped(c.y, GRID)) };
        after[i] = Rect::from_center_size(c, before[i].size());
    }

    // ---- cards that now cover one they did not cover ----
    let mut steps: Vec<Vec2> = (-20..=20).flat_map(|x| (-20..=20).map(move |y| vec2(x as f32, y as f32) * GRID)).collect();
    // the nearest first and, of two as near, the one along the flow: it keeps a line straight
    steps.sort_by(|a, b| a.length_sq().total_cmp(&b.length_sq()).then(across(a.to_pos2()).abs().total_cmp(&across(b.to_pos2()).abs())));
    let mut settled: Vec<usize> = (0..g.nodes.len()).filter(|i| !chosen.contains(i)).collect();
    for &i in &chosen {
        let free = |r: Rect| settled.iter().all(|&j| !r.intersects(after[j]) || before[i].intersects(before[j]));
        if let Some(by) = steps.iter().find(|&&by| free(after[i].translate(by))) {
            after[i] = after[i].translate(*by);
        }
        settled.push(i);
    }
    for i in chosen {
        g.nodes[i].pos = after[i].min;
    }
}

/// The shortest way to move `cards`, as one, so that none of them touches any of `others`. The places tried put the
/// group just past one side of one of them; past the outermost one is always clear.
fn clear_shift(cards: &[Rect], others: &[Rect]) -> Vec2 {
    let clear = |d: Vec2| cards.iter().all(|c| others.iter().all(|o| !o.intersects(c.translate(d))));
    if clear(Vec2::ZERO) {
        return Vec2::ZERO;
    }
    let bb = cards.iter().fold(Rect::NOTHING, |bb, c| bb.union(*c));
    let (mut dx, mut dy) = (vec![0.0], vec![0.0]);
    for o in others {
        // a pixel more, so that touching sides do not count and rounding cannot bring them together
        dx.extend([o.right() - bb.left() + 1.0, o.left() - bb.right() - 1.0]);
        dy.extend([o.bottom() - bb.top() + 1.0, o.top() - bb.bottom() - 1.0]);
    }
    let mut shifts: Vec<Vec2> = dx.iter().flat_map(|&x| dy.iter().map(move |&y| vec2(x, y))).collect();
    shifts.sort_by(|a, b| a.length_sq().total_cmp(&b.length_sq()));
    shifts.into_iter().find(|&d| clear(d)).unwrap_or(Vec2::ZERO)
}

/// What the routed lines of `g` cost the eye: crossings above all, then turns, then length.
fn untidiness(g: &Graph) -> u32 {
    let lines = crate::route::route(&crate::route::cards(g), &crate::route::links(g), g.settings.left_to_right);
    let mut crossings = 0;
    for (i, line) in lines.iter().enumerate() {
        for other in &lines[..i] {
            for a in line.windows(2) {
                crossings += other.windows(2).filter(|b| crate::route::crosses((a[0], a[1]), (b[0], b[1]))).count();
            }
        }
    }
    let turns: usize = lines.iter().map(|l| l.len().saturating_sub(2)).sum();
    let length: f32 = lines.iter().flat_map(|l| l.windows(2)).map(|s| (s[1] - s[0]).length()).sum();
    crossings as u32 * 200 + turns as u32 * 20 + (length / 20.0) as u32
}

/// Where the lanes of the loops go.
#[derive(Clone, Copy, PartialEq)]
enum Loops {
    /// Ordered like any other.
    Anywhere,
    /// At the far end of their layers, where a loop runs when nothing is in its way.
    Last,
    Without,
}

/// The graph after layering, indexed like `Graph::nodes`.
struct Ranked {
    out: Vec<Vec<usize>>,
    back: HashSet<(usize, usize)>,
    /// The pairs joined by an edge (the rest of `out` are handoff and "asks" links).
    drawn: HashSet<(usize, usize)>,
    port_at: HashMap<(usize, usize), f32>,
    layer: Vec<usize>,
    layers: Vec<Vec<usize>>,
    w: Vec<f32>,
    h: Vec<f32>,
}

impl Ranked {
    /// Set the positions of `g`'s nodes. `long` gives lanes to edges that skip layers.
    fn arrange(&self, g: &mut Graph, long: bool, loops: Loops) {
        let Ranked { out, back, drawn, port_at, layer, layers, w, h } = self;
        let n = g.nodes.len();
        let lr = g.settings.left_to_right;
        let n_layers = layers.len();
        let (node_gap, layer_gap, top, centre) = if lr { (LR_NODE_GAP, LR_LAYER_GAP, LR_LEFT, LR_CENTER_Y) } else { (H_GAP, V_GAP, TOP, CENTER_X) };

        // ---- lanes: a placeholder in every layer an edge passes ----
        let mut graph = Layered { up: vec![vec![]; n], down: vec![vec![]; n], layers: layers.clone(), last: vec![false; n] };
        let mut width = w.clone();
        for (a, outs) in out.iter().enumerate() {
            for &b in outs {
                // a loop is laid out as the edge turned round, so its way back up has a lane too
                let looped = back.contains(&(a, b));
                let (from, to) = if looped { (b, a) } else { (a, b) };
                // handoff and "asks" links are straight lines: they need no lane
                let lane = drawn.contains(&(a, b)) && if looped { loops != Loops::Without } else { long };
                if layer[from] >= layer[to] || (looped && !lane) || (!lane && layer[to] > layer[from] + 1) {
                    continue;
                }
                let mut last = from;
                let mut off = if looped { 0.0 } else { port_at.get(&(a, b)).copied().unwrap_or(0.0) };
                for li in layer[from] + 1..layer[to] {
                    let v = width.len();
                    width.push(LANE);
                    graph.up.push(vec![]);
                    graph.down.push(vec![]);
                    graph.last.push(looped && loops == Loops::Last);
                    graph.layers[li].push(v);
                    graph.link(last, v, off);
                    (last, off) = (v, 0.0);
                }
                graph.link(last, to, off);
            }
        }
        graph.order();
        let cx = graph.place(&width, n, node_gap);
        let layers = graph.layers;
        let lane = |v: usize| v >= n;

    // ---- y ----
    let layer_h: Vec<f32> = layers.iter().map(|l| l.iter().filter(|&&v| !lane(v)).map(|&v| h[v]).fold(0.0, f32::max)).collect();
    let mut cy = vec![0.0f32; n_layers];
    let mut y = top + layer_h[0] / 2.0;
    for li in 0..n_layers {
        if li > 0 {
            let above = || layers[li - 1].iter().copied().filter(|&v| !lane(v));
            let extra = if !lr && above().any(|v| g.nodes[v].kind == Kind::Conditional) { COND_EXTRA } else { 0.0 };
            // left to right a branch label lies along the flow, so the gap after a router must be longer than its names
            let longest = above().flat_map(|v| &g.nodes[v].rules).map(|r| r.name.chars().count()).max();
            let room = longest.filter(|_| lr).map_or(0.0, |c| (c.min(30) + 10) as f32 * 6.5 + 24.0);
            // every line that moves sideways here needs a track of its own to turn on
            let mut turns = 0;
            for &u in &layers[li - 1] {
                turns += graph.down[u].iter().filter(|&&(v, _)| (cx[v] - cx[u]).abs() > 1.0).count();
            }
            let tracks = turns as f32 * TRACK + TRACK_ENDS;
            y += layer_h[li - 1] / 2.0 + layer_gap.max(room).max(tracks) + extra + layer_h[li] / 2.0;
        }
        cy[li] = y;
    }

    // ---- fold long chains ----
    let mut cx = cx;
    for (first, len) in self.chains() {
        let per = len.div_ceil(len.div_ceil(COLUMN));
        let columns = len.div_ceil(per);
        let nodes: Vec<usize> = (first..first + len).map(|li| layers[li].iter().copied().find(|&v| !lane(v)).unwrap_or(0)).collect();
        let step = nodes.iter().map(|&v| w[v]).fold(0.0, f32::max) + FOLD_GAP;
        let (old, axis) = (cy.clone(), cx[nodes[0]]);
        let mut foot = old[first];
        for (k, &v) in nodes.iter().enumerate() {
            let column = k / per;
            cy[first + k] = old[first] + old[first + k] - old[first + column * per];
            foot = foot.max(cy[first + k]);
            cx[v] = axis + (column as f32 - (columns - 1) as f32 / 2.0) * step;
        }
        // what comes after the chain moves up to its longest column
        let saved = old[first + len - 1] - foot;
        for y in &mut cy[first + len..] {
            *y -= saved;
        }
    }

    // ---- centre horizontally and write back ----
    let min_x = (0..n).map(|i| cx[i] - w[i] / 2.0).fold(f32::INFINITY, f32::min);
    let max_x = (0..n).map(|i| cx[i] + w[i] / 2.0).fold(f32::NEG_INFINITY, f32::max);
    let shift = centre - (min_x + max_x) / 2.0;
    for i in 0..n {
        let (across, along) = (snapped(cx[i] + shift, GRID) - w[i] / 2.0, snapped(cy[layer[i]], GRID) - h[i] / 2.0);
        g.nodes[i].pos = if lr { pos2(along, across) } else { pos2(across, along) };
    }
}

    /// The straight chains longer than `COLUMN`, as (first layer, number of layers): one block per layer, each joined to
    /// the next by the only link either has on that side, and no loop or longer link running past.
    fn chains(&self) -> Vec<(usize, usize)> {
        let n = self.layer.len();
        let links: Vec<(usize, usize)> = self.out.iter().enumerate().flat_map(|(a, outs)| outs.iter().map(move |&b| (a, b))).collect();
        let joined = |upper: usize| {
            let ([a], [b]) = (&self.layers[upper][..], &self.layers[upper + 1][..]) else { return false };
            let (a, b) = (*a, *b);
            let passes = |&(u, v): &(usize, usize)| {
                let (lo, hi) = (self.layer[u].min(self.layer[v]), self.layer[u].max(self.layer[v]));
                let looped = self.back.contains(&(u, v));
                (looped && lo <= upper + 1 && hi >= upper) || (!looped && lo <= upper && hi > upper && (u, v) != (a, b))
            };
            a < n && b < n && links.contains(&(a, b)) && !links.iter().any(passes)
        };
        let mut chains = vec![];
        let mut first = 0;
        for li in 0..self.layers.len() {
            if li + 1 < self.layers.len() && joined(li) {
                continue;
            }
            let len = li + 1 - first;
            if len > COLUMN {
                chains.push((first, len));
            }
            first = li + 1;
        }
        chains
    }
}

/// The graph cut into layers, placeholders included. `up` and `down` hold the neighbours one layer away, each with
/// where on the upper one the link leaves (-0.5 to 0.5).
struct Layered {
    up: Vec<Vec<(usize, f32)>>,
    down: Vec<Vec<(usize, f32)>>,
    layers: Vec<Vec<usize>>,
    /// Kept at the end of its layer.
    last: Vec<bool>,
}

impl Layered {
    fn link(&mut self, from: usize, to: usize, off: f32) {
        self.down[from].push((to, off));
        self.up[to].push((from, off));
    }

    fn positions(&self) -> Vec<f32> {
        let mut pos = vec![0.0; self.up.len()];
        for l in &self.layers {
            for (k, &v) in l.iter().enumerate() {
                pos[v] = k as f32;
            }
        }
        pos
    }

    /// Pairs of links between neighbouring layers that cross.
    fn crossings(&self) -> usize {
        let pos = self.positions();
        (0..self.layers.len()).map(|li| self.crossings_below(li, &pos)).sum()
    }

    /// Those of the gaps above and below layer `li`.
    fn crossings_around(&self, li: usize) -> usize {
        let pos = self.positions();
        self.crossings_below(li, &pos) + if li > 0 { self.crossings_below(li - 1, &pos) } else { 0 }
    }

    fn crossings_below(&self, li: usize, pos: &[f32]) -> usize {
        let mut ends: Vec<(f32, f32)> = self.layers[li]
            .iter()
            .flat_map(|&u| self.down[u].iter().map(move |&(v, off)| (pos[u] + off, pos[v])))
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        ends.iter().enumerate().map(|(i, a)| ends[i + 1..].iter().filter(|b| b.0 > a.0 && b.1 < a.1).count()).sum()
    }

    /// Sweep down and up, moving each vertex to the barycentre of its neighbours and then swapping neighbours where
    /// that uncrosses links. The order with the fewest crossings stays.
    fn order(&mut self) {
        let mut best = (self.crossings(), self.layers.clone());
        for sweep in 0..12 {
            let down = sweep % 2 == 0;
            let count = self.layers.len();
            for step in 1..count {
                let li = if down { step } else { count - 1 - step };
                let pos = self.positions();
                let mut keyed: Vec<(f32, usize)> = self.layers[li]
                    .iter()
                    .map(|&v| {
                        let at: Vec<f32> = if down {
                            self.up[v].iter().map(|&(p, off)| pos[p] + off).collect()
                        } else {
                            self.down[v].iter().map(|&(c, off)| pos[c] - off).collect()
                        };
                        let b = if self.last[v] { f32::MAX } else if at.is_empty() { pos[v] } else { at.iter().sum::<f32>() / at.len() as f32 };
                        (b, v)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                self.layers[li] = keyed.into_iter().map(|(_, v)| v).collect();
            }
            self.swap_neighbours();
            let crossings = self.crossings();
            if crossings < best.0 {
                best = (crossings, self.layers.clone());
            }
        }
        self.layers = best.1;
    }

    fn swap_neighbours(&mut self) {
        for li in 0..self.layers.len() {
            let mut crossings = self.crossings_around(li);
            for k in 1..self.layers[li].len() {
                if crossings == 0 {
                    break;
                }
                if self.last[self.layers[li][k - 1]] != self.last[self.layers[li][k]] {
                    continue;
                }
                self.layers[li].swap(k - 1, k);
                let swapped = self.crossings_around(li);
                if swapped < crossings {
                    crossings = swapped;
                } else {
                    self.layers[li].swap(k - 1, k);
                }
            }
        }
    }

    /// The centre of every vertex across its layer. Vertices from `real` on are placeholders.
    fn place(&self, width: &[f32], real: usize, node_gap: f32) -> Vec<f32> {
        let gap = |a: usize, b: usize| match usize::from(a >= real) + usize::from(b >= real) {
            0 => node_gap,
            1 => node_gap / 2.0,
            _ => LANE_GAP,
        };
        let mut cx = vec![0.0f32; width.len()];
        for l in &self.layers {
            let mut x = 0.0;
            for (k, &v) in l.iter().enumerate() {
                if k > 0 {
                    x += (width[l[k - 1]] + width[v]) / 2.0 + gap(l[k - 1], v);
                }
                cx[v] = x;
            }
            for &v in l {
                cx[v] -= x / 2.0;
            }
        }
        // a link between two placeholders pulls hardest, so that a lane runs straight
        let pull = |a: usize, b: usize| match usize::from(a >= real) + usize::from(b >= real) {
            0 => 1.0,
            1 => 2.0,
            _ => 8.0,
        };
        for round in 0..12 {
            // down, up, and last both ways at once so that neither end is favoured
            let (from_up, from_down) = match round % 3 {
                0 => (true, false),
                1 => (false, true),
                _ => (true, true),
            };
            let count = self.layers.len();
            for step in 0..count {
                let l = &self.layers[if from_up { step } else { count - 1 - step }];
                let wanted: Vec<(f32, f32)> = l
                    .iter()
                    .map(|&v| {
                        let above = self.up[v].iter().filter(|_| from_up);
                        let below = self.down[v].iter().filter(|_| from_down);
                        let (sum, weight) = above.chain(below).fold((0.0, 0.0), |(s, t), &(u, _)| {
                            (s + cx[u] * pull(u, v), t + pull(u, v))
                        });
                        if weight > 0.0 { (sum / weight, weight) } else { (cx[v], 0.01) }
                    })
                    .collect();
                let apart: Vec<f32> = l.windows(2).map(|p| (width[p[0]] + width[p[1]]) / 2.0 + gap(p[0], p[1])).collect();
                for (&v, x) in l.iter().zip(fit_in_order(&wanted, &apart)) {
                    cx[v] = x;
                }
            }
        }
        cx
    }
}

/// The positions nearest to `wanted` (place, weight), in the least-squares sense, that keep their order with at least
/// `apart[k]` between the k-th and the next (pool adjacent violators).
fn fit_in_order(wanted: &[(f32, f32)], apart: &[f32]) -> Vec<f32> {
    let mut offset = 0.0;
    // taking the room each needs out of its position leaves "never decreasing" to satisfy
    let offsets: Vec<f32> = (0..wanted.len())
        .map(|k| {
            offset += if k > 0 { apart[k - 1] } else { 0.0 };
            offset
        })
        .collect();
    let mut blocks: Vec<(f32, f32, usize)> = vec![]; // mean, weight, length
    for (k, &(x, weight)) in wanted.iter().enumerate() {
        let mut block = (x - offsets[k], weight, 1);
        while let Some(&last) = blocks.last().filter(|b| b.0 >= block.0) {
            let total = last.1 + block.1;
            block = ((last.0 * last.1 + block.0 * block.1) / total, total, last.2 + block.2);
            blocks.pop();
        }
        blocks.push(block);
    }
    blocks.iter().flat_map(|b| std::iter::repeat_n(b.0, b.2)).zip(offsets).map(|(mean, offset)| mean + offset).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EdgeKind;

    fn rects_overlap(g: &Graph) -> bool {
        for (i, a) in g.nodes.iter().enumerate() {
            for b in g.nodes.iter().skip(i + 1) {
                let ra = egui::Rect::from_min_size(a.pos, a.kind.size());
                let rb = egui::Rect::from_min_size(b.pos, b.kind.size());
                if ra.intersects(rb) {
                    return true;
                }
            }
        }
        false
    }

    fn chain(kinds: &[Kind]) -> Graph {
        let mut g = Graph::default();
        let ids: Vec<NodeId> = kinds.iter().enumerate().map(|(i, k)| g.push_node(*k, format!("n{i}"), format!("n{i}"), vec![])).collect();
        for w in ids.windows(2) {
            g.edges.push(crate::model::Edge { from: w[0], port: 0, to: w[1], to_port: 0, kind: EdgeKind::Static });
        }
        g
    }

    #[test]
    fn chain_is_laid_out_top_to_bottom_without_overlap() {
        let mut g = chain(&[Kind::Start, Kind::Agent, Kind::Tool, Kind::End]);
        auto_layout(&mut g);
        let ys: Vec<f32> = g.nodes.iter().map(|n| n.pos.y).collect();
        assert!(ys.windows(2).all(|w| w[0] < w[1]));
        assert!(!rects_overlap(&g));
    }

    #[test]
    fn a_long_chain_is_folded_into_columns_and_what_follows_stays_below() {
        for lr in [false, true] {
            let mut kinds = vec![Kind::Agent; 17];
            kinds[0] = Kind::Start;
            let mut g = chain(&kinds);
            g.settings.left_to_right = lr;
            // the chain ends in a fork, which is not part of it
            let last = g.nodes[16].id;
            for name in ["x", "y"] {
                let id = g.push_node(Kind::Agent, name.into(), name.into(), vec![]);
                g.edges.push(crate::model::Edge { from: last, port: 0, to: id, to_port: 0, kind: EdgeKind::Static });
            }
            auto_layout(&mut g);
            assert!(!rects_overlap(&g));
            let along = |i: usize| if lr { g.nodes[i].pos.x } else { g.nodes[i].pos.y };
            let across = |i: usize| if lr { g.nodes[i].pos.y + g.nodes[i].kind.size().y / 2.0 } else { g.nodes[i].pos.x + g.nodes[i].kind.size().x / 2.0 };
            // 17 blocks: columns of six, six and five
            let columns: HashSet<i32> = (0..17).map(|i| across(i).round() as i32).collect();
            assert_eq!(columns.len(), 3, "lr {lr}: {columns:?}");
            assert!(across(6) > across(5) && (along(6) - along(0)).abs() < 40.0, "lr {lr}: the next column starts at the top");
            let foot = (0..17).map(along).fold(0.0, f32::max);
            assert!((17..19).all(|i| along(i) > foot && along(i) - foot < 500.0), "lr {lr}: no hole where the chain was");
        }
        // eight in a row stay in a row
        let mut g = chain(&[Kind::Agent; 8]);
        auto_layout(&mut g);
        assert!(g.nodes.iter().all(|n| (n.pos.x + n.kind.size().x / 2.0 - g.nodes[0].pos.x - g.nodes[0].kind.size().x / 2.0).abs() <= 1.0));
    }

    #[test]
    fn arranging_a_selection_moves_only_it_and_keeps_it_off_the_other_blocks() {
        let mut g = chain(&[Kind::Agent, Kind::Tool, Kind::Agent, Kind::Tool, Kind::Agent, Kind::Tool]);
        auto_layout(&mut g);
        let ids: Vec<NodeId> = g.nodes.iter().map(|n| n.id).collect();
        let chosen = [ids[2], ids[3], ids[4]];
        // the three in a heap, on top of one that is not selected
        let heap = g.nodes[0].pos + vec2(600.0, 0.0);
        g.nodes[5].pos = heap;
        for (i, &id) in chosen.iter().enumerate() {
            g.node_mut(id).unwrap().pos = heap + vec2(i as f32 * 10.0, 30.0 - i as f32 * 20.0);
        }
        let others = |g: &Graph| g.nodes.iter().filter(|n| !chosen.contains(&n.id)).map(|n| n.pos).collect::<Vec<_>>();
        let before = others(&g);
        arrange_selection(&mut g, &chosen);
        assert_eq!(others(&g), before);
        assert!(aligned(&g, &chosen));
        assert!(!rects_overlap(&g));
        let y = |id| g.node(id).unwrap().pos.y;
        assert!(y(chosen[0]) < y(chosen[1]) && y(chosen[1]) < y(chosen[2]));

        // one block alone stays where it is
        let at = g.nodes[2].pos;
        arrange_selection(&mut g, &[ids[2]]);
        assert_eq!(g.nodes[2].pos, at);
    }

    fn all(g: &Graph) -> Vec<NodeId> {
        g.nodes.iter().map(|n| n.id).collect()
    }

    /// How far each edge is from being a straight line.
    fn bends(g: &Graph) -> Vec<f32> {
        let bend = |e: &crate::model::Edge| {
            let d = g.in_port(e.to, e.to_port).unwrap() - g.out_port(e.from, e.port).unwrap();
            if g.settings.left_to_right { d.y.abs() } else { d.x.abs() }
        };
        g.edges.iter().map(bend).collect()
    }

    #[test]
    fn aligning_straightens_what_was_built_with_corners_on_the_grid() {
        for lr in [false, true] {
            let mut g = chain(&[Kind::Start, Kind::Agent, Kind::Conditional, Kind::Merge, Kind::Tool, Kind::End]);
            g.settings.left_to_right = lr;
            let rule = |n: &str| crate::model::Rule { name: n.into(), expr: None };
            g.nodes[2].rules = vec![rule("a")];
            g.edges.remove(2);
            g.edges.remove(2); // the merge has two ports, neither in its middle: it stands alone
            for (i, n) in g.nodes.iter_mut().enumerate() {
                // as near in line as whole steps of the corner allow
                let middle = if lr { n.kind.size().y } else { n.kind.size().x } / 2.0;
                let (along, across) = (i as f32 * 320.0, snapped(200.0 - middle, GRID));
                n.pos = if lr { pos2(along, across) } else { pos2(across, along) };
            }
            let before: Vec<Pos2> = g.nodes.iter().map(|n| n.pos).collect();
            assert!(bends(&g).iter().any(|b| *b > 0.5) && !aligned(&g, &all(&g)));
            let ids = all(&g);
            align(&mut g, &ids);
            assert!(aligned(&g, &ids));
            assert_eq!(bends(&g), [0.0; 3], "lr {lr}");
            assert!(g.nodes.iter().zip(&before).all(|(n, b)| (n.pos - *b).length() <= GRID * 1.5), "nothing went far");
            let once: Vec<Pos2> = g.nodes.iter().map(|n| n.pos).collect();
            align(&mut g, &ids);
            assert_eq!(once, g.nodes.iter().map(|n| n.pos).collect::<Vec<_>>(), "twice is once");
        }
    }

    #[test]
    fn a_card_nearly_under_a_branch_comes_straight_under_its_port() {
        let mut g = Graph::default();
        let rule = |n: &str| crate::model::Rule { name: n.into(), expr: None };
        let r = g.push_node(Kind::Conditional, "r".into(), "r".into(), vec![rule("a"), rule("b")]);
        let a = g.push_node(Kind::Agent, "a".into(), "a".into(), vec![]);
        g.connect(r, 1, a, 0);
        g.node_mut(r).unwrap().pos = pos2(3.0, 0.0);
        let port = g.out_port(r, 1).unwrap().x;
        g.node_mut(a).unwrap().pos = pos2(port - 109.0 + 7.0, 203.0);
        align(&mut g, &[r, a]);
        assert_eq!(bends(&g), [0.0]);
        assert!(aligned(&g, &[r, a]));
    }

    #[test]
    fn aligning_a_slant_does_not_flatten_it() {
        let mut g = chain(&[Kind::Agent; 8]);
        for (i, n) in g.nodes.iter_mut().enumerate() {
            n.pos = pos2(i as f32 * 7.0, i as f32 * 150.0);
        }
        let before: Vec<Pos2> = g.nodes.iter().map(|n| n.pos).collect();
        let ids = all(&g);
        align(&mut g, &ids);
        assert!(g.nodes.iter().zip(before).all(|(n, b)| (n.pos.x - b.x).abs() <= HALF_GRID * 1.5));
    }

    #[test]
    fn aligning_covers_no_card_and_moves_only_the_chosen() {
        // cards a pixel or two apart, packed so that rounding alone would push some onto each other
        let mut g = Graph::default();
        for i in 0..16 {
            let id = g.push_node(Kind::Agent, format!("a{i}"), format!("a{i}"), vec![]);
            g.node_mut(id).unwrap().pos = pos2((i % 4) as f32 * 220.0, (i / 4) as f32 * 76.0);
        }
        assert!(!rects_overlap(&g));
        let still = g.nodes[5].id;
        let ids: Vec<NodeId> = all(&g).into_iter().filter(|&id| id != still).collect();
        let at = g.nodes[5].pos;
        align(&mut g, &ids);
        assert!(!rects_overlap(&g) && aligned(&g, &ids));
        assert_eq!(g.nodes[5].pos, at);
        // cards that lay on each other already are left so
        let mut g = chain(&[Kind::Agent, Kind::Tool]);
        g.nodes[1].pos = pos2(30.0, 30.0);
        let ids = all(&g);
        align(&mut g, &ids);
        assert!((g.nodes[1].pos - pos2(30.0, 30.0)).length() < GRID && aligned(&g, &ids));
        align(&mut Graph::default(), &[]);
    }

    #[test]
    fn cycles_do_not_hang_or_overlap() {
        let mut g = chain(&[Kind::Start, Kind::Agent, Kind::Tool]);
        let (a, t) = (g.nodes[1].id, g.nodes[2].id);
        g.edges.push(crate::model::Edge { from: t, port: 0, to: a, to_port: 0, kind: EdgeKind::Static });
        auto_layout(&mut g);
        assert!(g.nodes[1].pos.y < g.nodes[2].pos.y);
        assert!(!rects_overlap(&g));
    }

    #[test]
    fn wide_fanout_has_no_overlap() {
        let mut g = Graph::default();
        let s = g.push_node(Kind::Start, "s".into(), "s".into(), vec![]);
        let e = g.push_node(Kind::End, "e".into(), "e".into(), vec![]);
        for i in 0..9 {
            let id = g.push_node(Kind::Agent, format!("a{i}"), format!("a{i}"), vec![]);
            g.edges.push(crate::model::Edge { from: s, port: 0, to: id, to_port: 0, kind: EdgeKind::Static });
            g.edges.push(crate::model::Edge { from: id, port: 0, to: e, to_port: 0, kind: EdgeKind::Static });
        }
        auto_layout(&mut g);
        assert!(!rects_overlap(&g));
        let end = g.nodes.iter().find(|n| n.kind == Kind::End).unwrap();
        assert!(g.nodes.iter().all(|n| n.pos.y <= end.pos.y));
    }

    #[test]
    fn left_to_right_flows_along_x_without_overlap() {
        let mut g = chain(&[Kind::Start, Kind::Agent, Kind::Tool, Kind::End]);
        g.settings.left_to_right = true;
        auto_layout(&mut g);
        let xs: Vec<f32> = g.nodes.iter().map(|n| n.pos.x).collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
        assert!(!rects_overlap(&g));
        let (a, b) = (g.nodes[0].id, g.nodes[1].id);
        assert!(g.out_port(a, 0).unwrap().x < g.in_port(b, 0).unwrap().x, "ports are on the facing sides");
    }

    #[test]
    fn router_targets_are_ordered_like_their_ports() {
        let mut g = Graph::default();
        let s = g.push_node(Kind::Start, "s".into(), "s".into(), vec![]);
        let rule = |n: &str| crate::model::Rule { name: n.into(), expr: None };
        let r = g.push_node(Kind::Conditional, "r".into(), "r".into(), vec![rule("a"), rule("b"), rule("c")]);
        // the targets are created, and their edges added, in the opposite order to the ports
        let ids: Vec<NodeId> = ["c", "b", "a"].iter().map(|n| g.push_node(Kind::Agent, n.to_string(), n.to_string(), vec![])).collect();
        g.edges.push(crate::model::Edge { from: s, port: 0, to: r, to_port: 0, kind: EdgeKind::Static });
        for (port, to) in [(2, ids[0]), (1, ids[1]), (0, ids[2])] {
            g.edges.push(crate::model::Edge { from: r, port, to, to_port: 0, kind: EdgeKind::Static });
        }
        auto_layout(&mut g);
        let x = |id| g.node(id).unwrap().pos.x;
        assert!(x(ids[2]) < x(ids[1]) && x(ids[1]) < x(ids[0]));
    }

    #[test]
    fn a_node_reached_only_by_a_handoff_or_asks_link_is_below_its_agent() {
        let mut g = chain(&[Kind::Start, Kind::Agent, Kind::End]);
        let lead = g.nodes[1].id;
        let helper = g.push_node(Kind::Agent, "helper".into(), "helper".into(), vec![]);
        let asked = g.push_node(Kind::Agent, "asked".into(), "asked".into(), vec![]);
        g.node_mut(lead).unwrap().cfg.handoffs = vec!["helper".into()];
        g.node_mut(lead).unwrap().cfg.subagents = vec!["asked".into()];
        auto_layout(&mut g);
        let y = |id| g.node(id).unwrap().pos.y;
        assert!(y(helper) > y(lead) && y(asked) > y(lead));
        assert!(!rects_overlap(&g));
    }

    #[test]
    fn empty_and_single_node_graphs_are_fine() {
        let mut g = Graph::default();
        auto_layout(&mut g);
        g.push_node(Kind::Agent, "a".into(), "a".into(), vec![]);
        auto_layout(&mut g);
        assert_eq!(g.nodes.len(), 1);
    }

    #[test]
    fn neighbours_keep_their_order_and_room_as_near_their_wishes_as_that_allows() {
        assert_eq!(fit_in_order(&[(0.0, 1.0), (100.0, 1.0)], &[10.0]), [0.0, 100.0]);
        // the second wants to be left of the first: they meet half way, the room kept between them
        assert_eq!(fit_in_order(&[(20.0, 1.0), (10.0, 1.0)], &[10.0]), [10.0, 20.0]);
        // a heavier one gives way less
        assert_eq!(fit_in_order(&[(20.0, 3.0), (10.0, 1.0)], &[10.0]), [15.0, 25.0]);
        assert!(fit_in_order(&[], &[]).is_empty());
    }

    #[test]
    fn laid_out_workflows_stay_tidy() {
        let sources = [
            include_str!("../fixtures/literal_router.py"),
            include_str!("../fixtures/react_agent.py"),
            include_str!("../fixtures/map_reduce.py"),
            include_str!("../fixtures/workflow_object.py"),
            include_str!("../fixtures/support_ticket_triage.py"),
            include_str!("../fixtures/retry_loops.py"),
            include_str!("../fixtures/supervisor_team.py"),
        ];
        let (mut crossings, mut turns) = (0, 0);
        for src in sources {
            for lr in [false, true] {
                let mut g = crate::importer::import_python(src, None).unwrap().graph;
                g.settings.left_to_right = lr;
                auto_layout(&mut g);
                assert!(!rects_overlap(&g));
                assert!(aligned(&g, &all(&g)));
                let lines = crate::route::route(&crate::route::cards(&g), &crate::route::links(&g), lr);
                turns += lines.iter().map(|l| l.len().saturating_sub(2)).sum::<usize>();
                for (i, line) in lines.iter().enumerate() {
                    for other in &lines[..i] {
                        for a in line.windows(2) {
                            crossings += other.windows(2).filter(|b| crate::route::crosses((a[0], a[1]), (b[0], b[1]))).count();
                        }
                    }
                }
                // the same graph is always arranged the same way
                let first: Vec<_> = g.nodes.iter().map(|n| n.pos).collect();
                auto_layout(&mut g);
                assert_eq!(first, g.nodes.iter().map(|n| n.pos).collect::<Vec<_>>());
            }
        }
        // ceilings, so that a change cannot quietly tangle the lines more
        assert!(crossings <= 24 && turns <= 222, "{crossings} crossings, {turns} turns");
    }
}
