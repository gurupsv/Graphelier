//! Edge routing: orthogonal lines that go around the cards.
//!
//! Works from card positions in world coordinates, so it serves laid out, dragged and saved graphs alike. Each line
//! keeps the plain shape (one step between the ports, or a loop round the far side) when that hits no card, and is
//! otherwise the cheapest path on a grid of lines taken from the card edges (A*, penalising length, bends, crossings
//! and running along an unrelated line). Unrelated lines that still lie on each other are then moved apart.
//!
//! Lines run on the half grid, all but the stretches that end at a port that is off it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use egui::{pos2, Pos2, Rect};

use crate::model::{snapped, Graph, NodeId, HALF_GRID};

/// Distance a routed line keeps from a card, and the straight stretch it leaves a port with.
/// Room between two cards that a line going back up takes rather than passing right of both.
const WIDE_LANE: f32 = 100.0;
const MARGIN: f32 = 14.0;
/// Extra cost of a turn, of crossing a line and, per unit of length, of running along an unrelated line.
const BEND: f32 = 30.0;
const CROSS: f32 = 25.0;
const SHARE: f32 = 4.0;
/// Space between two lines that would otherwise lie on each other.
const TRACK: f32 = 8.0;

/// One edge to route, from an output port to an input port.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub a: Pos2,
    pub b: Pos2,
    /// Lines from the same port, or into the same port, may run together.
    pub from: (NodeId, usize),
    pub to: (NodeId, usize),
}

impl Link {
    fn related(&self, other: &Link) -> bool {
        self.from == other.from || self.to == other.to
    }
}

/// The boxes of `g`'s nodes.
pub fn cards(g: &Graph) -> Vec<Rect> {
    g.nodes.iter().map(|n| Rect::from_min_size(n.pos, n.kind.size())).collect()
}

/// A link for every edge of `g`, in order (none for an edge with a missing port).
pub fn links(g: &Graph) -> Vec<Option<Link>> {
    g.edges
        .iter()
        .map(|e| {
            let (a, b) = (g.out_port(e.from, e.port)?, g.in_port(e.to, e.to_port)?);
            Some(Link { a, b, from: (e.from, e.port), to: (e.to, e.to_port) })
        })
        .collect()
}

/// Whether a horizontal and a vertical segment cross.
pub fn crosses(a: (Pos2, Pos2), b: (Pos2, Pos2)) -> bool {
    let inside = |v: f32, p: f32, q: f32| v > p.min(q) + 0.5 && v < p.max(q) - 0.5;
    let one = |h: (Pos2, Pos2), v: (Pos2, Pos2)| {
        (h.0.y - h.1.y).abs() < 0.5 && (v.0.x - v.1.x).abs() < 0.5 && inside(v.0.x, h.0.x, h.1.x) && inside(h.0.y, v.0.y, v.1.y)
    };
    one(a, b) || one(b, a)
}

/// Whether the segment `a`-`b` passes through `r`.
pub fn segment_meets(a: Pos2, b: Pos2, r: Rect) -> bool {
    // Liang-Barsky: narrow the part of the segment that is inside `r`, one side at a time.
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [(-d.x, a.x - r.left()), (d.x, r.right() - a.x), (-d.y, a.y - r.top()), (d.y, r.bottom() - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 <= t1
}

/// `v` on the half grid, where lines run.
fn half(v: f32) -> f32 {
    snapped(v, HALF_GRID)
}

fn swap(p: Pos2) -> Pos2 {
    pos2(p.y, p.x)
}

/// The corner points of every link's line, in the order of `links` (none for a missing link). `lr` flows sideways.
pub fn route(cards: &[Rect], links: &[Option<Link>], lr: bool) -> Vec<Vec<Pos2>> {
    if !lr {
        return route_down(cards, links);
    }
    // left to right is top to bottom seen with the axes swapped
    let cards: Vec<Rect> = cards.iter().map(|r| Rect::from_min_max(swap(r.min), swap(r.max))).collect();
    let links: Vec<Option<Link>> = links.iter().map(|l| l.map(|l| Link { a: swap(l.a), b: swap(l.b), ..l })).collect();
    route_down(&cards, &links).into_iter().map(|line| line.into_iter().map(swap).collect()).collect()
}

/// The shape a line has when nothing is in the way. `nth` counts the loops before this one.
fn plain(cards: &[Rect], link: &Link, nth: &mut usize) -> Vec<Pos2> {
    let (a, b) = (link.a, link.b);
    if b.y < a.y - 4.0 {
        // With a wide lane between the two cards (the next column of a folded chain) the line runs up that lane.
        let side = |p: Pos2| cards.iter().find(|c| c.expand(1.0).contains(p));
        if let (Some(from), Some(to)) = (side(a), side(b)) {
            if to.left() - from.right() >= WIDE_LANE {
                let x = half((from.right() + to.left()) / 2.0);
                let (down, up) = (half(a.y + 20.0), half(b.y - 20.0));
                return vec![a, pos2(a.x, down), pos2(x, down), pos2(x, up), pos2(b.x, up), b];
            }
        }
        // A loop leaves downwards, runs up past the right of both cards and enters from above. The n-th one takes
        // its own heights, clear of the middle of the gap where forward lines run.
        let d = [24.0, 16.0, 40.0, 48.0][*nth % 4];
        let right = cards
            .iter()
            .filter(|c| c.expand(1.0).contains(a) || c.expand(1.0).contains(b))
            .map(|c| c.right())
            .fold(a.x.max(b.x), f32::max)
            + 34.0
            + 16.0 * *nth as f32;
        *nth += 1;
        let (right, down, up) = (half(right), half(a.y + d), half(b.y - d));
        return vec![a, pos2(a.x, down), pos2(right, down), pos2(right, up), pos2(b.x, up), b];
    }
    if (b.x - a.x).abs() < 0.5 {
        return vec![a, b];
    }
    let mid = a.y + (b.y - a.y) * 0.5;
    // between ports that are very close there may be no room for the rounding
    let mid = Some(half(mid)).filter(|m| *m > a.y + 4.0 && *m < b.y - 4.0).unwrap_or(mid);
    vec![a, pos2(a.x, mid), pos2(b.x, mid), b]
}

fn clear(line: &[Pos2], cards: &[Rect]) -> bool {
    line.windows(2).all(|s| cards.iter().all(|c| !segment_meets(s[0], s[1], c.shrink(1.0))))
}

/// How far two axis-parallel segments on the same track run beside each other (0 when they do not).
pub fn shared(a: (Pos2, Pos2), b: (Pos2, Pos2), near: f32) -> f32 {
    let span = |p: f32, q: f32, r: f32, s: f32| (p.max(q).min(r.max(s)) - p.min(q).max(r.min(s))).max(0.0);
    let flat = |s: (Pos2, Pos2)| (s.0.y - s.1.y).abs() < 0.5;
    let upright = |s: (Pos2, Pos2)| (s.0.x - s.1.x).abs() < 0.5;
    if flat(a) && flat(b) && (a.0.y - b.0.y).abs() < near {
        span(a.0.x, a.1.x, b.0.x, b.1.x)
    } else if upright(a) && upright(b) && (a.0.x - b.0.x).abs() < near {
        span(a.0.y, a.1.y, b.0.y, b.1.y)
    } else {
        0.0
    }
}

fn route_down(cards: &[Rect], links: &[Option<Link>]) -> Vec<Vec<Pos2>> {
    let mut loops = 0;
    let mut lines: Vec<Vec<Pos2>> =
        links.iter().map(|l| l.as_ref().map_or(vec![], |l| plain(cards, l, &mut loops))).collect();
    let mut blocked: Vec<usize> = (0..lines.len()).filter(|&i| !clear(&lines[i], cards)).collect();
    if !blocked.is_empty() {
        // short ones first: they have the fewest ways round
        blocked.sort_by_key(|&i| links[i].map_or(0, |l| (l.b - l.a).length() as u32));
        let grid = Grid::new(cards, links, true);
        let mut fine = None;
        let mut done: Vec<bool> = (0..lines.len()).map(|i| !blocked.contains(&i)).collect();
        for &i in &blocked {
            let Some(link) = links[i] else { continue };
            let others: Vec<(Pos2, Pos2)> = (0..lines.len())
                .filter(|&j| j != i && done[j] && links[j].is_some_and(|l| !l.related(&link)))
                .flat_map(|j| lines[j].windows(2).map(|s| (s[0], s[1])))
                .collect();
            // with no way round (cards on top of each other) the plain shape stays
            // where the half grid has no way through a narrow gap, one off it may
            let found = grid.path(&link, &others).or_else(|| fine.get_or_insert_with(|| Grid::new(cards, links, false)).path(&link, &others));
            if let Some(found) = found {
                lines[i] = found;
            }
            done[i] = true;
        }
    }
    separate(cards, links, &mut lines);
    lines
}

/// The lines a routed edge may run on. A step is the stretch of a grid line between two neighbouring crossings:
/// `flat` steps go from `xs[x]` to `xs[x + 1]`, `upright` ones from `ys[y]` to `ys[y + 1]`, both at `y * nx + x`.
struct Grid<'a> {
    cards: &'a [Rect],
    xs: Vec<f32>,
    ys: Vec<f32>,
    /// How many cards each step passes through.
    walls: Steps<u16>,
    /// The lines are on the half grid.
    halves: bool,
}

#[derive(Clone)]
struct Steps<T> {
    flat: Vec<T>,
    upright: Vec<T>,
}

/// The values of `v` (sorted) from `lo` to `hi`, as indexes.
fn within(v: &[f32], lo: f32, hi: f32) -> std::ops::Range<usize> {
    let from = v.partition_point(|&x| x < lo);
    from..v.partition_point(|&x| x <= hi).max(from)
}

/// The steps along `v` that reach into `lo..=hi`.
fn reaching(v: &[f32], lo: f32, hi: f32) -> std::ops::Range<usize> {
    let from = v.partition_point(|&x| x < lo).saturating_sub(1);
    from..v.partition_point(|&x| x <= hi).min(v.len().saturating_sub(1)).max(from)
}

fn sorted(mut v: Vec<f32>) -> Vec<f32> {
    v.sort_by(f32::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    v
}

fn index(v: &[f32], value: f32) -> usize {
    let at = v.partition_point(|&x| x < value - 0.5);
    at.min(v.len() - 1)
}

impl<'a> Grid<'a> {
    fn new(cards: &'a [Rect], links: &[Option<Link>], halves: bool) -> Self {
        let half = |v: f32| if halves { half(v) } else { v };
        let mut xs: Vec<f32> = cards.iter().flat_map(|c| [half(c.left() - MARGIN), half(c.right() + MARGIN)]).collect();
        let mut ys: Vec<f32> = cards.iter().flat_map(|c| [half(c.top() - MARGIN), half(c.bottom() + MARGIN)]).collect();
        for l in links.iter().flatten() {
            xs.extend([l.a.x, l.b.x]);
            ys.extend([half(l.a.y + MARGIN), half(l.b.y - MARGIN)]);
        }
        let (xs, ys) = (sorted(xs), sorted(ys));
        let empty = vec![0; xs.len() * ys.len()];
        let mut grid = Grid { cards, xs, ys, walls: Steps { flat: empty.clone(), upright: empty }, halves };
        let mut walls = grid.walls.clone();
        for card in cards {
            grid.wall(&mut walls, *card, |n| *n += 1);
        }
        grid.walls = walls;
        grid
    }

    /// A card and the room kept around it. That is a little less than the distance of the lines taken from its edges,
    /// which rounding can bring half a step nearer.
    fn kept(&self, card: Rect) -> Rect {
        card.expand(MARGIN - if self.halves { 1.0 + HALF_GRID / 2.0 } else { 2.0 })
    }

    /// Apply `change` to every step that passes through the card and the room kept around it.
    fn wall(&self, steps: &mut Steps<u16>, card: Rect, change: impl Fn(&mut u16)) {
        let w = self.kept(card);
        let nx = self.xs.len();
        for y in within(&self.ys, w.top(), w.bottom()) {
            for x in reaching(&self.xs, w.left(), w.right()) {
                change(&mut steps.flat[y * nx + x]);
            }
        }
        for x in within(&self.xs, w.left(), w.right()) {
            for y in reaching(&self.ys, w.top(), w.bottom()) {
                change(&mut steps.upright[y * nx + x]);
            }
        }
    }

    /// The extra cost of each step: crossing a line of `others`, or running along one.
    fn penalties(&self, others: &[(Pos2, Pos2)]) -> Steps<f32> {
        let (nx, ny) = (self.xs.len(), self.ys.len());
        let mut cost = Steps { flat: vec![0.0; nx * ny], upright: vec![0.0; nx * ny] };
        for &(p, q) in others {
            let flat = (p.y - q.y).abs() < 0.5;
            // seen along the segment: `u` runs with it, `v` across it
            let (us, vs) = if flat { (&self.xs, &self.ys) } else { (&self.ys, &self.xs) };
            let (lo, hi, at) = if flat { (p.x.min(q.x), p.x.max(q.x), p.y) } else { (p.y.min(q.y), p.y.max(q.y), p.x) };
            let place = |u: usize, v: usize| if flat { v * nx + u } else { u * nx + v };
            let (along, across) = if flat { (&mut cost.flat, &mut cost.upright) } else { (&mut cost.upright, &mut cost.flat) };
            for v in within(vs, at - TRACK / 2.0, at + TRACK / 2.0) {
                for u in reaching(us, lo, hi) {
                    along[place(u, v)] += SHARE * (us[u + 1].min(hi) - us[u].max(lo)).max(0.0);
                }
            }
            // the step across that starts on the line or passes it, so that a crossing counts once
            let v = vs.partition_point(|&x| x - 0.5 <= at);
            if v > 0 && v < vs.len() && at < vs[v] - 0.5 {
                for u in within(us, lo + 0.5, hi - 0.5) {
                    across[place(u, v - 1)] += CROSS;
                }
            }
        }
        cost
    }

    /// The cheapest way from `link.a` to `link.b` round the cards; `others` are the unrelated lines already placed.
    fn path(&self, link: &Link, others: &[(Pos2, Pos2)]) -> Option<Vec<Pos2>> {
        let (nx, ny) = (self.xs.len(), self.ys.len());
        let half = |v: f32| if self.halves { half(v) } else { v };
        let start = (index(&self.xs, link.a.x), index(&self.ys, half(link.a.y + MARGIN)));
        let goal = (index(&self.xs, link.b.x), index(&self.ys, half(link.b.y - MARGIN)));
        let at = |x: usize, y: usize| pos2(self.xs[x], self.ys[y]);
        // A card the line starts or ends inside (cards overlapping) cannot be kept clear of.
        let mut walls = std::borrow::Cow::Borrowed(&self.walls);
        for card in self.cards {
            let w = self.kept(*card);
            if w.contains(at(start.0, start.1)) || w.contains(at(goal.0, goal.1)) {
                self.wall(walls.to_mut(), *card, |n| *n -= 1);
            }
        }
        let penalty = self.penalties(others);
        const DIRS: [(isize, isize); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
        const DOWN: usize = 0;
        let state = |x: usize, y: usize, d: usize| (y * nx + x) * 4 + d;
        let goal_at = at(goal.0, goal.1);
        let left = |x: usize, y: usize| (self.xs[x] - goal_at.x).abs() + (self.ys[y] - goal_at.y).abs();
        let mut cost = vec![f32::INFINITY; nx * ny * 4];
        let mut came = vec![usize::MAX; nx * ny * 4];
        let mut open = BinaryHeap::new();
        let first = state(start.0, start.1, DOWN);
        cost[first] = 0.0;
        open.push((Reverse(left(start.0, start.1) as u32), first));
        while let Some((Reverse(rank), s)) = open.pop() {
            let (d, x, y) = (s % 4, (s / 4) % nx, (s / 4) / nx);
            if rank > (cost[s] + left(x, y)) as u32 {
                continue; // a cheaper way here was found since this was queued
            }
            if (x, y) == goal && d == DOWN {
                let mut pts = vec![link.b];
                let mut s = s;
                while s != usize::MAX {
                    pts.push(at((s / 4) % nx, (s / 4) / nx));
                    s = came[s];
                }
                pts.push(link.a);
                pts.reverse();
                return Some(simplify(pts));
            }
            // turning on the spot, so that the last stretch can head down into the port
            if (x, y) == goal && d != 2 {
                let n = state(x, y, DOWN);
                let c = cost[s] + BEND;
                if c < cost[n] {
                    cost[n] = c;
                    came[n] = s;
                    open.push((Reverse((c + left(x, y)) as u32), n));
                }
            }
            for (nd, (dx, dy)) in DIRS.iter().enumerate() {
                if nd == (d + 2) % 4 {
                    continue;
                }
                let (Some(mx), Some(my)) = (x.checked_add_signed(*dx), y.checked_add_signed(*dy)) else { continue };
                if mx >= nx || my >= ny {
                    continue;
                }
                let k = y.min(my) * nx + x.min(mx);
                let (wall, extra) = if *dy == 0 { (walls.flat[k], penalty.flat[k]) } else { (walls.upright[k], penalty.upright[k]) };
                if wall > 0 {
                    continue;
                }
                let len = (at(mx, my) - at(x, y)).length();
                let c = cost[s] + len + extra + if nd == d { 0.0 } else { BEND };
                let n = state(mx, my, nd);
                if c < cost[n] {
                    cost[n] = c;
                    came[n] = s;
                    open.push((Reverse((c + left(mx, my)) as u32), n));
                }
            }
        }
        None
    }
}

/// Drop repeated points and the middle of three in a straight run.
fn simplify(pts: Vec<Pos2>) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = vec![];
    for p in pts {
        if out.last().is_some_and(|q| (p - *q).length() < 0.5) {
            continue;
        }
        if let [.., a, b] = out[..] {
            let straight = ((a.x - b.x).abs() < 0.5 && (b.x - p.x).abs() < 0.5)
                || ((a.y - b.y).abs() < 0.5 && (b.y - p.y).abs() < 0.5);
            if straight {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

/// Move inner segments of unrelated lines off each other, onto tracks `TRACK` apart. The first and last segment of a
/// line belong to its ports and stay.
fn separate(cards: &[Rect], links: &[Option<Link>], lines: &mut [Vec<Pos2>]) {
    let mut placed: Vec<(usize, (Pos2, Pos2))> = vec![];
    for (i, line) in lines.iter().enumerate() {
        if line.len() > 1 {
            placed.push((i, (line[0], line[1])));
            if line.len() > 2 {
                placed.push((i, (line[line.len() - 2], line[line.len() - 1])));
            }
        }
    }
    for i in 0..lines.len() {
        let Some(link) = links[i] else { continue };
        for k in 1..lines[i].len().saturating_sub(2) {
            let line = &lines[i];
            let flat = (line[k].y - line[k + 1].y).abs() < 0.5;
            let taken = |s: (Pos2, Pos2)| {
                placed.iter().any(|&(j, o)| j != i && links[j].is_some_and(|l| !l.related(&link)) && shared(s, o, TRACK - 1.0) > 2.0)
            };
            let mut segment = (line[k], line[k + 1]);
            if taken(segment) {
                for step in 1..=8 {
                    let off = TRACK * ((step + 1) / 2) as f32 * if step % 2 == 1 { 1.0 } else { -1.0 };
                    let move_by = |p: Pos2| if flat { pos2(p.x, p.y + off) } else { pos2(p.x + off, p.y) };
                    let moved = [line[k - 1], move_by(line[k]), move_by(line[k + 1]), line[k + 2]];
                    // the neighbours must keep their direction and nothing may move onto a card
                    let same_way = |a: usize| (moved[a + 1] - moved[a]).dot(line[k + a] - line[k + a - 1]) > 0.0;
                    if same_way(0) && same_way(2) && clear(&moved, cards) && !taken((moved[1], moved[2])) {
                        segment = (moved[1], moved[2]);
                        break;
                    }
                }
                (lines[i][k], lines[i][k + 1]) = segment;
            }
            placed.push((i, segment));
        }
    }
}

/// The routes of the graph on screen, kept until a card or an edge changes.
#[derive(Default)]
pub struct Cache {
    key: u64,
    lines: Rc<Vec<Vec<Pos2>>>,
}

impl Cache {
    pub fn route(&mut self, cards: &[Rect], links: &[Option<Link>], lr: bool) -> Rc<Vec<Vec<Pos2>>> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let bits = |p: Pos2| (p.x.to_bits(), p.y.to_bits());
        lr.hash(&mut h);
        cards.len().hash(&mut h);
        for c in cards {
            (bits(c.min), bits(c.max)).hash(&mut h);
        }
        for l in links {
            l.map(|l| (bits(l.a), bits(l.b), l.from, l.to)).hash(&mut h);
        }
        let key = h.finish();
        if key != self.key || self.lines.len() != links.len() {
            self.key = key;
            self.lines = Rc::new(route(cards, links, lr));
        }
        self.lines.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(x: f32, y: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), egui::vec2(200.0, 64.0))
    }

    fn link(from: (NodeId, &Rect), to: (NodeId, &Rect)) -> Option<Link> {
        Some(Link { a: from.1.center_bottom(), b: to.1.center_top(), from: (from.0, 0), to: (to.0, 0) })
    }

    #[test]
    fn a_line_goes_round_a_card_in_its_way_in_either_direction() {
        let cards = [card(0.0, 0.0), card(0.0, 150.0), card(0.0, 300.0)];
        for links in [[link((1, &cards[0]), (3, &cards[2]))], [link((3, &cards[2]), (1, &cards[0]))]] {
            let lines = route(&cards, &links, false);
            assert!(clear(&lines[0], &cards), "{lines:?}");
            assert_eq!((lines[0][0], *lines[0].last().unwrap()), (links[0].unwrap().a, links[0].unwrap().b));
            assert!(lines[0].windows(2).all(|s| s[0].x == s[1].x || s[0].y == s[1].y), "right angles only: {lines:?}");
        }
    }

    #[test]
    fn a_line_with_nothing_in_its_way_keeps_the_plain_shape() {
        let cards = [card(0.0, 0.0), card(300.0, 200.0)];
        let lines = route(&cards, &[link((1, &cards[0]), (2, &cards[1]))], false);
        assert_eq!(lines[0], [pos2(100.0, 64.0), pos2(100.0, 136.0), pos2(400.0, 136.0), pos2(400.0, 200.0)]);
        // the run is on the half grid, except in a gap that is too small for it
        let close = [card(0.0, 0.0), card(300.0, 71.0)];
        let line = &route(&close, &[link((1, &close[0]), (2, &close[1]))], false)[0];
        assert!(line[1].y > 64.0 && line[1].y < 71.0, "{line:?}");
    }

    #[test]
    fn unrelated_lines_on_one_track_are_moved_apart() {
        let cards = [card(0.0, 0.0), card(300.0, 0.0), card(0.0, 200.0), card(300.0, 200.0)];
        let links = [link((1, &cards[0]), (4, &cards[3])), link((2, &cards[1]), (3, &cards[2]))];
        let lines = route(&cards, &links, false);
        assert!((lines[0][1].y - lines[1][1].y).abs() >= TRACK, "{lines:?}");
    }

    #[test]
    fn loops_run_at_different_heights() {
        let cards = [card(0.0, 0.0), card(0.0, 400.0)];
        let mut nth = 0;
        let l = link((2, &cards[1]), (1, &cards[0])).unwrap();
        let ys: Vec<f32> = (0..4).map(|_| plain(&cards, &l, &mut nth)[1].y).collect();
        assert!((0..4).all(|i| (0..i).all(|j| (ys[i] - ys[j]).abs() >= 5.0)), "{ys:?}");
    }

    #[test]
    fn overlapping_cards_do_not_stop_the_routing() {
        let cards = [card(0.0, 0.0), card(10.0, 10.0), card(5.0, 20.0)];
        let lines = route(&cards, &[link((1, &cards[0]), (3, &cards[2])), None], false);
        assert!(lines[0].len() >= 2 && lines[1].is_empty());
    }

    #[test]
    fn laid_out_workflows_have_no_line_behind_a_card_or_on_an_unrelated_line() {
        let sources = [
            include_str!("../fixtures/literal_router.py"),
            include_str!("../fixtures/react_agent.py"),
            include_str!("../fixtures/map_reduce.py"),
            include_str!("../fixtures/workflow_object.py"),
            include_str!("../fixtures/support_ticket_triage.py"),
            include_str!("../fixtures/retry_loops.py"),
            include_str!("../fixtures/supervisor_team.py"),
        ];
        let mut crossings = vec![];
        for (n, src) in sources.into_iter().enumerate() {
            for lr in [false, true] {
                let mut g = crate::importer::import_python(src, None).unwrap().graph;
                g.settings.left_to_right = lr;
                crate::layout::auto_layout(&mut g);
                let (cards, links) = (cards(&g), links(&g));
                let lines = route(&cards, &links, lr);
                let mut crossed = 0;
                // with the cards on the grid, so is every stretch of every line
                let on = |s: &[Pos2]| if s[0].x == s[1].x { s[0].x == half(s[0].x) } else { s[0].y == s[1].y && s[0].y == half(s[0].y) };
                for (i, line) in lines.iter().enumerate() {
                    assert!(line.windows(2).all(on), "fixture {n} lr {lr}: edge {i} is off the grid: {line:?}");
                }
                for (i, line) in lines.iter().enumerate() {
                    assert!(clear(line, &cards), "fixture {n} lr {lr}: edge {i} is behind a card: {line:?}");
                    for (j, other) in lines.iter().enumerate().take(i) {
                        let related = links[i].zip(links[j]).is_some_and(|(a, b)| a.related(&b));
                        for s in line.windows(2) {
                            for o in other.windows(2) {
                                assert!(related || shared((s[0], s[1]), (o[0], o[1]), 1.0) <= 4.0, "fixture {n} lr {lr}: edges {j} and {i} merge");
                                crossed += usize::from(crosses((s[0], s[1]), (o[0], o[1])));
                            }
                        }
                    }
                }
                crossings.push(crossed);
            }
        }
        // a ceiling, so that a change cannot quietly tangle the lines more
        let total: usize = crossings.iter().sum();
        assert!(total <= 30, "{total} crossings: {crossings:?}");
    }
}
