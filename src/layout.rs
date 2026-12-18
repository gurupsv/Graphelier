//! Layered auto-layout for graphs that have no coordinates (imported code).
//!
//! 1. Cycles are broken by ignoring DFS *back edges* (so agent <-> tools loops lay out as a
//!    clean top-to-bottom flow; the back edge is drawn as a loop on the canvas).
//! 2. Nodes are assigned to layers by longest path from the roots; `End` sinks to the bottom.
//! 3. Order within layers is improved with a few barycenter sweeps to reduce crossings.
//! 4. Horizontal positions follow each node's parents, then overlaps are resolved.

use std::collections::{HashMap, HashSet};

use egui::pos2;

use crate::model::{Graph, Kind, NodeId};

const H_GAP: f32 = 56.0;
const V_GAP: f32 = 56.0;
/// Extra room under a layer containing a conditional (for its edge labels).
const COND_EXTRA: f32 = 40.0;
const TOP: f32 = 100.0;
const CENTER_X: f32 = 443.0;

pub fn auto_layout(g: &mut Graph) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }
    let idx: HashMap<NodeId, usize> = g.nodes.iter().enumerate().map(|(i, nd)| (nd.id, i)).collect();
    let w: Vec<f32> = g.nodes.iter().map(|nd| nd.kind.size().x).collect();
    let h: Vec<f32> = g.nodes.iter().map(|nd| nd.kind.size().y).collect();

    let mut out: Vec<Vec<usize>> = vec![vec![]; n];
    let mut has_in = vec![false; n];
    for e in &g.edges {
        if let (Some(&a), Some(&b)) = (idx.get(&e.from), idx.get(&e.to)) {
            if a != b && !out[a].contains(&b) {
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

    // ---- ordering: barycenter sweeps ----
    let mut pos = vec![0.0f32; n];
    let refresh = |layers: &Vec<Vec<usize>>, pos: &mut Vec<f32>| {
        for l in layers {
            for (k, &v) in l.iter().enumerate() {
                pos[v] = k as f32;
            }
        }
    };
    refresh(&layers, &mut pos);
    for sweep in 0..6 {
        let down = sweep % 2 == 0;
        let range: Vec<usize> = if down { (1..n_layers).collect() } else { (0..n_layers.saturating_sub(1)).rev().collect() };
        for li in range {
            let mut keyed: Vec<(f32, usize)> = layers[li]
                .iter()
                .map(|&v| {
                    let nb: Vec<f32> = if down {
                        par[v].iter().filter(|&&p| layer[p] == li - 1).map(|&p| pos[p]).collect()
                    } else {
                        chd[v].iter().filter(|&&c| layer[c] == li + 1).map(|&c| pos[c]).collect()
                    };
                    let b = if nb.is_empty() { pos[v] } else { nb.iter().sum::<f32>() / nb.len() as f32 };
                    (b, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            layers[li] = keyed.into_iter().map(|(_, v)| v).collect();
            refresh(&layers, &mut pos);
        }
    }

    // ---- x: pack each layer, then pull towards parents / children ----
    let mut cx = vec![0.0f32; n];
    for l in &layers {
        let total: f32 = l.iter().map(|&v| w[v]).sum::<f32>() + H_GAP * (l.len().saturating_sub(1)) as f32;
        let mut x = -total / 2.0;
        for &v in l {
            cx[v] = x + w[v] / 2.0;
            x += w[v] + H_GAP;
        }
    }
    let place = |l: &[usize], desired: &[f32], cx: &mut Vec<f32>| {
        let mut prev_right = f32::NEG_INFINITY;
        let mut placed = vec![];
        for (k, &v) in l.iter().enumerate() {
            let x = desired[k].max(prev_right + H_GAP + w[v] / 2.0);
            prev_right = x + w[v] / 2.0;
            placed.push(x);
        }
        if placed.is_empty() {
            return;
        }
        let shift = desired.iter().sum::<f32>() / desired.len() as f32 - placed.iter().sum::<f32>() / placed.len() as f32;
        for (k, &v) in l.iter().enumerate() {
            cx[v] = placed[k] + shift;
        }
    };
    for _ in 0..4 {
        for l in layers.iter().skip(1) {
            let desired: Vec<f32> = l
                .iter()
                .map(|&v| {
                    if par[v].is_empty() {
                        cx[v]
                    } else {
                        par[v].iter().map(|&p| cx[p]).sum::<f32>() / par[v].len() as f32
                    }
                })
                .collect();
            place(l, &desired, &mut cx);
        }
        for li in (0..n_layers.saturating_sub(1)).rev() {
            let l = layers[li].clone();
            let desired: Vec<f32> = l
                .iter()
                .map(|&v| {
                    if chd[v].is_empty() {
                        cx[v]
                    } else {
                        chd[v].iter().map(|&c| cx[c]).sum::<f32>() / chd[v].len() as f32
                    }
                })
                .collect();
            place(&l, &desired, &mut cx);
        }
    }

    // ---- y ----
    let layer_h: Vec<f32> = layers.iter().map(|l| l.iter().map(|&v| h[v]).fold(0.0, f32::max)).collect();
    let mut cy = vec![0.0f32; n_layers];
    let mut y = TOP + layer_h[0] / 2.0;
    for li in 0..n_layers {
        if li > 0 {
            let extra = if layers[li - 1].iter().any(|&v| g.nodes[v].kind == Kind::Conditional) { COND_EXTRA } else { 0.0 };
            y += layer_h[li - 1] / 2.0 + V_GAP + extra + layer_h[li] / 2.0;
        }
        cy[li] = y;
    }

    // ---- centre horizontally and write back ----
    let min_x = (0..n).map(|i| cx[i] - w[i] / 2.0).fold(f32::INFINITY, f32::min);
    let max_x = (0..n).map(|i| cx[i] + w[i] / 2.0).fold(f32::NEG_INFINITY, f32::max);
    let shift = CENTER_X - (min_x + max_x) / 2.0;
    for i in 0..n {
        g.nodes[i].pos = pos2((cx[i] + shift - w[i] / 2.0).round(), (cy[layer[i]] - h[i] / 2.0).round());
    }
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
    fn empty_and_single_node_graphs_are_fine() {
        let mut g = Graph::default();
        auto_layout(&mut g);
        g.push_node(Kind::Agent, "a".into(), "a".into(), vec![]);
        auto_layout(&mut g);
        assert_eq!(g.nodes.len(), 1);
    }
}
