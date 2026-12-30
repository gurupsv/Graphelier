//! The workflow canvas: grid, edges, nodes, ports, floating controls and minimap.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Painter, Pos2, Rect, RichText, Sense, Shadow, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::app::{button, describe, toggle_button, App, Connecting, NodeDrag, Sel, Tab, Tool};
use crate::icons::{self, Icon};
use crate::library::draw_tile;
use crate::model::{EdgeKind, GRID, Graph, Kind, Node, NodeId, Place};
use crate::route::{self, segment_meets};
use crate::runview::NodeRun;
use crate::theme::*;

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 2.0;
/// Below this zoom a card shows only its icon and name, the name no smaller than `SIMPLE_TEXT`, so it stays readable.
const SIMPLE_BELOW: f32 = 0.6;
const SIMPLE_TEXT: f32 = 11.0;
/// Auto-layout suggests the other direction of flow when the graph would fit at least this much larger that way.
const WORTH_TURNING: f32 = 1.15;

/// That suggestion. It stands only while the cards are where Auto-layout put them.
pub struct DirectionOffer {
    positions: Vec<(NodeId, Pos2)>,
    lr: bool,
    zoom_here: f32,
    zoom_there: f32,
}

fn positions(g: &Graph) -> Vec<(NodeId, Pos2)> {
    g.nodes.iter().map(|n| (n.id, n.pos)).collect()
}

fn bounds(g: &Graph) -> Rect {
    g.nodes.iter().fold(Rect::NOTHING, |bb, n| bb.union(Rect::from_min_size(n.pos, n.kind.size())))
}

/// What has to be in sight: the cards and the lines round them. A far return is left out, as its line shows only when
/// asked for.
fn drawn_bounds(g: &Graph, routes: &mut route::Cache) -> Rect {
    let lines = routes.route(&route::cards(g), &route::links(g), g.settings.left_to_right);
    let shown = lines.iter().zip(far_returns(g)).filter(|(_, back)| !back).flat_map(|(line, _)| line);
    shown.fold(bounds(g), |bb, &p| bb.union(Rect::from_min_max(p, p)))
}

/// The zoom at which `bb` fits the canvas, with room for the title and buttons above, the toolbar below and a little
/// at the sides.
fn fit_zoom(bb: Rect, canvas: Rect, max_zoom: f32) -> f32 {
    let avail = vec2(canvas.width() - 64.0, canvas.height() - 160.0).max(vec2(100.0, 100.0));
    (avail.x / bb.width()).min(avail.y / bb.height()).clamp(MIN_ZOOM, max_zoom)
}

/// Lays `g` out the other way to see how large it would fit, then puts it back.
fn direction_offer(g: &mut Graph, canvas: Rect) -> Option<DirectionOffer> {
    if g.nodes.is_empty() {
        return None;
    }
    let (positions_here, lr) = (positions(g), g.settings.left_to_right);
    let zoom_here = fit_zoom(drawn_bounds(g, &mut Default::default()), canvas, 1.0);
    g.settings.left_to_right = !lr;
    crate::layout::auto_layout(g);
    let zoom_there = fit_zoom(drawn_bounds(g, &mut Default::default()), canvas, 1.0);
    g.settings.left_to_right = lr;
    for (n, (_, pos)) in g.nodes.iter_mut().zip(&positions_here) {
        n.pos = *pos;
    }
    (zoom_there >= zoom_here * WORTH_TURNING).then_some(DirectionOffer { positions: positions_here, lr, zoom_here, zoom_there })
}

/// Rounded elbow connector between an output (top) and an input (bottom) port.
/// Returns the polyline and the y of the horizontal run.
fn elbow(a: Pos2, b: Pos2, z: f32) -> (Vec<Pos2>, f32) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let ymid = a.y + dy * 0.5;
    if dx.abs() < 0.5 {
        return (vec![a, b], ymid);
    }
    let r = (8.0 * z).min(dx.abs() / 2.0).min(dy.abs() / 4.0);
    let sx = dx.signum();
    let sy = if dy == 0.0 { 1.0 } else { dy.signum() };
    let mut pts = vec![a];
    let mut quad = |p0: Pos2, c: Pos2, p1: Pos2| {
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            pts.push(pos2(
                u * u * p0.x + 2.0 * u * t * c.x + t * t * p1.x,
                u * u * p0.y + 2.0 * u * t * c.y + t * t * p1.y,
            ));
        }
    };
    quad(pos2(a.x, ymid - sy * r), pos2(a.x, ymid), pos2(a.x + sx * r, ymid));
    quad(pos2(b.x - sx * r, ymid), pos2(b.x, ymid), pos2(b.x, ymid + sy * r));
    pts.push(b);
    (pts, ymid)
}

/// `p` with its axes swapped: left-to-right routing is top-to-bottom routing seen through this.
fn swap(p: Pos2) -> Pos2 {
    pos2(p.y, p.x)
}

/// The connector from output `a` to input `b` in either direction of flow, and where its label goes.
fn forward_edge(a: Pos2, b: Pos2, z: f32, lr: bool) -> (Vec<Pos2>, Pos2) {
    if lr {
        let (pts, xmid) = elbow(swap(a), swap(b), z);
        (pts.into_iter().map(swap).collect(), pos2(xmid, a.y + (b.y - a.y) * 0.56))
    } else {
        let (pts, ymid) = elbow(a, b, z);
        (pts, pos2(a.x + (b.x - a.x) * 0.56, ymid))
    }
}

/// A polyline through `pts` with the corners rounded to radius `r`.
fn rounded(pts: &[Pos2], r: f32) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let rr = r.min((b - a).length() / 2.0).min((c - b).length() / 2.0);
        let p0 = b + (a - b).normalized() * rr;
        let p1 = b + (c - b).normalized() * rr;
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            out.push(pos2(
                u * u * p0.x + 2.0 * u * t * b.x + t * t * p1.x,
                u * u * p0.y + 2.0 * u * t * b.y + t * t * p1.y,
            ));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// The radius of a port's ring on screen.
fn port_radius(z: f32) -> f32 {
    4.0 * z.max(0.6)
}

/// The arrowhead of a line that arrives from `from` with its point at `tip`: the point, then the two back corners.
fn arrowhead(from: Pos2, tip: Pos2, z: f32) -> [Pos2; 3] {
    // a floor, so that the direction can still be read when zoomed out
    let length = (8.0 * z).max(6.0);
    let along = (tip - from).normalized();
    let back = tip - along * length;
    let half = along.rot90() * (length / 2.0);
    [tip, back + half, back - half]
}

/// The arrowhead of an edge drawn as `pts`, which ends in the middle of its input port: it points along the last
/// stretch and stops at the port's ring.
fn port_arrow(pts: &[Pos2], z: f32) -> Option<[Pos2; 3]> {
    let end = *pts.last()?;
    let from = *pts.iter().rev().find(|p| (**p - end).length() > 0.1)?;
    let along = (end - from).normalized();
    // the ring is stroked around its radius, so half of the stroke lies outside it
    let tip = end - along * (port_radius(z) + 0.75 * z.max(0.6));
    Some(arrowhead(tip - along, tip, z))
}

/// Where the straight line from `from` to `to`, a point on the edge of `card`, first reaches that card. A handoff to a
/// card above or below runs behind it to get to its side, so its arrowhead belongs where the line goes in.
fn entry(from: Pos2, to: Pos2, card: Rect) -> Pos2 {
    let step = to - from;
    let reached = |start: f32, step: f32, low: f32, high: f32| if step == 0.0 { 0.0 } else { ((low - start) / step).min((high - start) / step) };
    let at = reached(from.x, step.x, card.left(), card.right()).max(reached(from.y, step.y, card.top(), card.bottom()));
    from + step * at.clamp(0.0, 1.0)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 == 0.0 {
        return (p - a).length();
    }
    let t = (((p - a).dot(ab)) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// A line going back is drawn as a "back to X" tag when at least this many edges lead from X forward to where it
/// starts: the long ways back are the ones that clutter a drawing.
const FAR_BACK: usize = 4;

/// Which edges, in the order of `g.edges`, go back to a much earlier block: the target stands before the source in the
/// direction of flow, and the shortest way from the target round to the source is long.
fn far_returns(g: &Graph) -> Vec<bool> {
    let lr = g.settings.left_to_right;
    let far = |i: usize, e: &crate::model::Edge| {
        let (Some(from), Some(to)) = (g.node(e.from), g.node(e.to)) else { return false };
        let before = if lr { to.pos.x + to.kind.size().x <= from.pos.x } else { to.pos.y + to.kind.size().y <= from.pos.y };
        if !before {
            return false;
        }
        // breadth first from the target, without this edge
        let mut seen = vec![e.to];
        let mut front = vec![e.to];
        for steps in 1.. {
            let next: Vec<NodeId> = g.edges.iter().enumerate().filter(|&(j, f)| j != i && front.contains(&f.from)).map(|(_, f)| f.to).filter(|id| !seen.contains(id)).collect();
            if next.contains(&e.from) {
                return steps >= FAR_BACK;
            }
            if next.is_empty() {
                break;
            }
            seen.extend(&next);
            front = next;
        }
        false
    };
    g.edges.iter().enumerate().map(|(i, e)| far(i, e)).collect()
}

/// Where to centre a "back to X" tag: just past the port its line leaves (`port`), to one side or a little further
/// when that covers a card or another label, and least over other lines.
fn place_tag(port: Pos2, size: Vec2, lr: bool, cards: &[Rect], taken: &[Rect], others: &[&[Pos2]], heads: &[Rect]) -> Pos2 {
    let mut best = (u32::MAX, port);
    for further in 0..4 {
        for side in [0.0, 1.0, -1.0] {
            let c = if lr {
                port + vec2(size.x / 2.0 + 6.0, side * size.y + further as f32 * size.y)
            } else {
                port + vec2(side * (size.x / 2.0 - 8.0), size.y / 2.0 + 4.0 + further as f32 * size.y)
            };
            let r = Rect::from_center_size(c, size);
            let lines = others.iter().filter(|o| o.windows(2).any(|l| segment_meets(l[0], l[1], r))).count();
            let cost = 1000 * cards.iter().filter(|k| k.intersects(r)).count() as u32
                + 100 * taken.iter().filter(|k| k.intersects(r)).count() as u32
                + 10 * heads.iter().filter(|k| k.intersects(r)).count() as u32
                + lines as u32;
            if cost < best.0 {
                best = (cost, c);
            }
        }
    }
    best.1
}

/// An edge as it is drawn, in screen coordinates.
struct DrawnEdge {
    pts: Vec<Pos2>,
    label: Option<(String, Rect)>,
    cond: bool,
    dashed: bool,
    /// A far return: its label is the "back to X" tag, and the line shows only when asked for.
    back: bool,
    /// The arrowhead at the target's input port. A far return shows it only with its line.
    head: Option<[Pos2; 3]>,
}

/// `line` (right angles only) moved sideways by `by`, to its left or, with a negative `by`, to its right.
fn beside(line: &[Pos2], by: f32) -> Vec<Pos2> {
    let sideways: Vec<Vec2> = line.windows(2).map(|s| (s[1] - s[0]).normalized().rot90() * by).collect();
    let at = |i: usize| match (i.checked_sub(1).and_then(|b| sideways.get(b)), sideways.get(i)) {
        // a corner moves with both its stretches; between two in the same direction it moves once
        (Some(a), Some(b)) if a.dot(*b).abs() < 0.5 => *a + *b,
        (Some(v), _) | (None, Some(v)) => *v,
        (None, None) => Vec2::ZERO,
    };
    line.iter().enumerate().map(|(i, p)| *p + at(i)).collect()
}

/// How far `line` runs on top of the lines `others`.
fn on_top_of(line: &[Pos2], others: &[Vec<Pos2>], near: f32) -> f32 {
    let steps = |l: &[Pos2]| l.windows(2).map(|s| (s[0], s[1])).collect::<Vec<_>>();
    others.iter().flat_map(|o| steps(o)).map(|o| steps(line).into_iter().map(|s| route::shared(s, o, near)).sum::<f32>()).sum()
}

/// A dashed line on top of a solid one (they leave or enter by the same port) looks solid there. It then runs `by`
/// beside it, on the side where it crosses less.
fn clear_of_solid(line: Vec<Pos2>, solid: &[Vec<Pos2>], by: f32) -> Vec<Pos2> {
    if on_top_of(&line, solid, 1.0) < by {
        return line;
    }
    let crossings = |l: &[Pos2]| {
        let all = solid.iter().flat_map(|o| o.windows(2));
        all.map(|o| l.windows(2).filter(|s| route::crosses((s[0], s[1]), (o[0], o[1]))).count()).sum::<usize>()
    };
    let (left, right) = (beside(&line, by), beside(&line, -by));
    if crossings(&right) < crossings(&left) {
        right
    } else {
        left
    }
}

/// The route and label of every edge, in the order of `g.edges` (an edge with a missing port gets no points).
/// `label_width` is the width of a label's box on screen.
fn plan_edges(g: &Graph, routes: &mut route::Cache, origin: Pos2, z: f32, label_width: &dyn Fn(&str) -> f32) -> Vec<DrawnEdge> {
    let to_screen = |w: Pos2| pos2(origin.x + w.x * z, origin.y + w.y * z);
    // Lines are routed in world coordinates, so panning and zooming neither move them nor cost a new search.
    let lines = routes.route(&route::cards(g), &route::links(g), g.settings.left_to_right);
    let mut drawn: Vec<DrawnEdge> = vec![];
    let mut names: Vec<Option<String>> = vec![];
    let far = far_returns(g);
    let is_dashed = |e: &crate::model::Edge| e.kind == EdgeKind::Dynamic || g.node(e.from).is_some_and(Node::code_routes);
    let corners_of = |line: &[Pos2]| line.iter().map(|&p| to_screen(p)).collect::<Vec<Pos2>>();
    let solid: Vec<Vec<Pos2>> = g.edges.iter().zip(lines.iter()).zip(&far).filter(|((e, _), back)| !is_dashed(e) && !**back).map(|((_, line), _)| corners_of(line)).collect();
    for ((e, line), back) in g.edges.iter().zip(lines.iter()).zip(far) {
        if line.is_empty() {
            drawn.push(DrawnEdge { pts: vec![], label: None, cond: false, dashed: false, back: false, head: None });
            names.push(None);
            continue;
        }
        let from = g.node(e.from);
        let cond = from.is_some_and(|n| n.kind == Kind::Conditional);
        let routes = from.is_some_and(Node::code_routes);
        let dashed = is_dashed(e);
        let mut corners = corners_of(line);
        if dashed && !back {
            corners = clear_of_solid(corners, &solid, 4.5 * z.max(0.7));
        }
        let pts = rounded(&corners, 8.0 * z);
        let mut name = if cond {
            from.and_then(|n| n.rules.get(e.port).map(|rule| branch_label(n, e.port, &rule.name)))
        } else {
            routes.then(|| "goto".to_string())
        };
        if let Some(to) = g.node(e.to).filter(|_| back) {
            let tag = format!("back to {}", to.name);
            name = Some(name.map_or(tag.clone(), |branch| format!("{branch}: {tag}")));
        }
        names.push(name);
        let head = port_arrow(&pts, z);
        drawn.push(DrawnEdge { pts, label: None, cond, dashed, back, head });
    }
    // Labels are placed once every line is known, so each can sit on a stretch of its own line.
    let cards: Vec<Rect> = g.nodes.iter().map(|n| Rect::from_min_size(to_screen(n.pos), n.kind.size() * z)).collect();
    let mut taken: Vec<Rect> = vec![];
    // labels stand back from the arrowheads that show
    let heads: Vec<Rect> = drawn.iter().filter(|d| !d.back).filter_map(|d| d.head).map(|h| Rect::from_points(&h)).collect();
    // tags first: they have one place to be, branch names have their whole line
    let mut order: Vec<(usize, String)> = names.into_iter().enumerate().filter_map(|(i, n)| n.map(|n| (i, n))).collect();
    order.sort_by_key(|&(i, _)| !drawn[i].back);
    for (i, name) in order {
        let size = vec2(label_width(&name), 22.0 * z);
        let others: Vec<&[Pos2]> = drawn.iter().enumerate().filter(|(j, d)| *j != i && !d.back).map(|(_, d)| d.pts.as_slice()).collect();
        let centre = match drawn[i].pts.first() {
            Some(&port) if drawn[i].back => place_tag(port, size, g.settings.left_to_right, &cards, &taken, &others, &heads),
            _ => place_label(&drawn[i].pts, size, &cards, &taken, &others, &heads, z),
        };
        let rect = Rect::from_center_size(centre, size);
        taken.push(rect);
        drawn[i].label = Some((name, rect));
    }
    drawn
}

/// Where to centre a label of `size` on the line `pts`: the spot nearest the line's end that covers no card, no other
/// label, no arrowhead and no other line, or else the spot that covers least (in that order of importance).
fn place_label(pts: &[Pos2], size: Vec2, cards: &[Rect], taken: &[Rect], others: &[&[Pos2]], heads: &[Rect], z: f32) -> Pos2 {
    let mut best = (u32::MAX, pts.last().copied().unwrap_or(Pos2::ZERO));
    let step = (4.0 * z).max(1.0);
    // distance walked back from the end of the line
    let (mut walked, mut next) = (0.0, size.y / 2.0 + 4.0 * z);
    for s in pts.windows(2).rev() {
        let (end, start) = (s[1], s[0]);
        let len = (start - end).length();
        while next <= walked + len {
            let c = end + (start - end) * ((next - walked) / len.max(f32::EPSILON));
            let r = Rect::from_center_size(c, size);
            let covered = |other: &&[Pos2]| other.windows(2).any(|l| segment_meets(l[0], l[1], r));
            let cost = 1000 * cards.iter().filter(|k| k.intersects(r)).count() as u32
                + 100 * taken.iter().filter(|k| k.intersects(r)).count() as u32
                + 10 * heads.iter().filter(|k| k.intersects(r)).count() as u32
                + others.iter().filter(|o| covered(o)).count() as u32;
            if cost < best.0 {
                best = (cost, c);
            }
            if cost == 0 {
                return c;
            }
            next += step;
        }
        walked += len;
    }
    best.1
}

/// A branch's label, saying when its nodes run once per item or per task.
fn branch_label(router: &Node, port: usize, name: &str) -> String {
    if router.maps() && port == 0 {
        format!("{name} · per {}", router.cfg.map_as.trim())
    } else if router.sends_tasks() {
        format!("{name} · per task")
    } else {
        name.to_string()
    }
}

fn draw_port(p: &Painter, c: Pos2, z: f32, color: Color32, hot: bool) {
    let r = port_radius(z);
    if hot {
        p.circle_filled(c, r + 4.0, pal().primary_soft);
    }
    p.circle(c, r, pal().panel, Stroke::new(1.5 * z.max(0.6), color));
}

/// What stands left of the name on a zoomed-out card.
#[derive(Debug, PartialEq)]
enum Mark {
    Icon,
    /// A bar in the icon's colour, where the icon would leave the name too little room.
    Stripe,
    /// The card is too narrow for either.
    Bare,
}

/// The mark of the zoomed-out card `rect` whose name is `name_width` wide, and where that name starts.
fn simple_mark(rect: Rect, name_width: f32) -> (Mark, f32) {
    if rect.width() < 70.0 {
        return (Mark::Bare, rect.left() + 4.0);
    }
    let after_icon = rect.left() + 6.0 + (rect.height() * 0.6).min(24.0) + 5.0;
    if name_width <= rect.right() - 4.0 - after_icon {
        (Mark::Icon, after_icon)
    } else {
        (Mark::Stripe, rect.left() + 10.0)
    }
}

/// The inside of a card when zoomed out: the name, larger than the zoom would make it, and the icon when both fit.
/// Returns whether the name had to be cut.
fn draw_simple_face(p: &Painter, n: &Node, rect: Rect) -> bool {
    let size = SIMPLE_TEXT.min(rect.height() * 0.7);
    let width_of = |s: &str| measure(p, s, size, false);
    let (mark, x) = simple_mark(rect, width_of(&n.name));
    match mark {
        Mark::Icon => {
            let side = (rect.height() * 0.6).min(24.0);
            let tile = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - side / 2.0), vec2(side, side));
            draw_tile(p, n.kind, tile, side * 0.22, side * 0.6);
        }
        Mark::Stripe => {
            let stripe = Rect::from_min_size(rect.min + vec2(3.0, 4.0), vec2(3.0, rect.height() - 8.0));
            p.rect_filled(stripe, cr(1.5), n.kind.colors().1);
        }
        Mark::Bare => {}
    }
    let name = shorten(&n.name, rect.right() - 4.0 - x, &width_of);
    text(p, pos2(x, rect.center().y), Align2::LEFT_CENTER, &name, size, W::Semi, false, pal().ink);
    name != n.name
}

/// `name`, cut short with an ellipsis until `width_of` says it fits in `room`.
pub(crate) fn shorten(name: &str, room: f32, width_of: &dyn Fn(&str) -> f32) -> String {
    if width_of(name) <= room {
        return name.to_string();
    }
    let mut cut: Vec<char> = name.chars().collect();
    while cut.pop().is_some() {
        let short = format!("{}…", cut.iter().collect::<String>().trim_end());
        if width_of(&short) <= room {
            return short;
        }
    }
    String::new()
}

/// Draws one card. Returns whether its name or code name had to be cut.
#[allow(clippy::too_many_arguments)]
fn draw_node(p: &Painter, n: &Node, rect: Rect, z: f32, selected: bool, hovered: bool, run: Option<NodeRun>, now: f64, activity: Option<&str>) -> bool {
    let rr = cr(10.0 * z);
    p.add(
        Shadow {
            offset: [0, (3.0 * z).round() as i8],
            blur: (4.0 * z).round() as u8,
            spread: 0,
            color: pal().shadow,
        }
        .as_shape(rect, rr),
    );
    p.rect_filled(rect, rr, pal().panel);
    let running = run == Some(NodeRun::Running);
    if running {
        // A soft halo that breathes, so the node being worked on stands out from far away.
        let pulse = (0.5 + 0.5 * (now * 4.0).sin()) as f32;
        let grow = (3.0 + 4.0 * pulse) * z;
        p.rect_stroke(rect.expand(grow), cr(10.0 * z + grow), Stroke::new((3.0 * z).max(2.0), pal().primary.gamma_multiply(0.10 + 0.22 * (1.0 - pulse))), StrokeKind::Outside);
    }
    let stroke = if selected {
        Stroke::new((2.0 * z).max(1.5), pal().selected)
    } else if running {
        Stroke::new((2.0 * z).max(1.5), pal().primary)
    } else if run == Some(NodeRun::Failed) {
        Stroke::new((2.0 * z).max(1.5), pal().danger)
    } else if hovered {
        Stroke::new((1.0 * z).max(1.0), pal().label_border)
    } else {
        Stroke::new((1.0 * z).max(1.0), pal().node_border)
    };
    p.rect_stroke(rect, rr, stroke, StrokeKind::Inside);

    let cy = rect.center().y;
    let cut = if z < SIMPLE_BELOW {
        draw_simple_face(p, n, rect)
    } else {
        let h = rect.height() / z;
        let tile = Rect::from_min_size(rect.min + vec2(13.0, (h - 32.0) / 2.0) * z, vec2(32.0, 32.0) * z);
        draw_tile(p, n.kind, tile, 7.0 * z, 18.0 * z);

        let y_top = cy - 17.25 * z;
        let x = rect.left() + 55.0 * z;
        let room = rect.right() - 10.0 * z - x;
        let name = shorten(&n.name, room, &|s| measure(p, s, 13.0 * z, false));
        let ident = shorten(&n.ident, room, &|s| measure(p, s, 10.5 * z, true));
        text(p, pos2(x, y_top + 9.0 * z), Align2::LEFT_CENTER, &name, 13.0 * z, W::Semi, false, pal().ink);
        text(p, pos2(x, y_top + 26.75 * z), Align2::LEFT_CENTER, &ident, 10.5 * z, W::Medium, true, pal().muted);
        name != n.name || ident != n.ident
    };
    if let Some(st) = run {
        let (col, ring) = match st {
            NodeRun::Running => (pal().primary, pal().primary_soft),
            NodeRun::Done => (pal().success, pal().success_ring),
            NodeRun::Waiting => (pal().glyph_amber, pal().tile_amber),
            NodeRun::Failed => (pal().danger, pal().danger_soft),
        };
        let c = pos2(rect.right() - 9.0 * z, rect.top() + 9.0 * z);
        if st == NodeRun::Running {
            p.circle_filled(c, 7.0 * z, ring);
            // A spinner: an arc that turns.
            let a0 = (now * 5.0) as f32;
            let pts: Vec<Pos2> = (0..=14).map(|i| {
                let a = a0 + i as f32 * 0.11 * std::f32::consts::PI;
                c + vec2(a.cos(), a.sin()) * 4.4 * z
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new((1.8 * z).max(1.2), col)));
        } else {
            run_badge(p, st, c, (7.0 * z).max(5.5), col);
        }
    }
    if let (true, Some(what)) = (running && z >= 0.55, activity) {
        // What it is doing, under the node.
        let size = 10.5 * z;
        let w = measure(p, what, size, false) + 16.0 * z;
        let pill = Rect::from_center_size(pos2(rect.center().x, rect.bottom() + 14.0 * z), vec2(w, 18.0 * z));
        p.rect_filled(pill, cr(9.0 * z), pal().primary_soft);
        p.rect_stroke(pill, cr(9.0 * z), Stroke::new(1.0, pal().label_border), StrokeKind::Inside);
        text(p, pill.center(), Align2::CENTER_CENTER, what, size, W::Medium, false, pal().primary);
    }
    if (selected || hovered) && n.kind == Kind::Conditional && z > 0.5 {
        icons::paint(p, Icon::Dots, pos2(rect.right() - 13.0 * z - 8.0 * z, cy), 16.0 * z, pal().muted);
    }
    cut
}

/// The narrowest canvas that still shows the minimap.
const MINIMAP_FROM_WIDTH: f32 = 640.0;

/// Where the mark of a node with a problem sits: on its top left corner, so it covers neither the tile nor the run badge.
fn problem_spot(rect: Rect, z: f32) -> Rect {
    Rect::from_center_size(rect.min + vec2(4.0, 4.0) * z, Vec2::splat((15.0 * z).max(11.0)))
}

/// A warning triangle on a disc: a shape of its own, so it does not depend on its colour.
fn draw_problem_mark(p: &Painter, spot: Rect) {
    p.circle_filled(spot.center(), spot.width() / 2.0 + 1.0, pal().panel);
    icons::paint(p, Icon::Alert, spot.center(), spot.width(), pal().danger);
}

impl App {
    fn screen_to_world(&self, canvas: Rect, s: Pos2) -> Pos2 {
        let v = (s - canvas.min - self.pan) / self.zoom;
        pos2(v.x, v.y)
    }

    pub fn zoom_about(&mut self, new_zoom: f32, anchor: Pos2, canvas: Rect) {
        let nz = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let w = (anchor - canvas.min - self.pan) / self.zoom;
        self.pan = anchor - canvas.min - w * nz;
        self.zoom = nz;
    }

    pub fn fit_to_view(&mut self, canvas: Rect, max_zoom: f32) {
        if self.graph.nodes.is_empty() {
            self.pan = Vec2::ZERO;
            self.zoom = 1.0;
            return;
        }
        let bb = drawn_bounds(&self.graph, &mut self.routes);
        let z = fit_zoom(bb, canvas, max_zoom);
        self.zoom = z;
        let centre = bb.center().to_vec2() * z;
        self.pan = canvas.size() / 2.0 + vec2(0.0, 16.0) - centre;
    }

    pub fn canvas_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().canvas);

        match self.tab {
            Tab::Graph => {}
            Tab::StateSchema => {
                self.settings_view(ui, r);
                return;
            }
            Tab::RunHistory => {
                self.run_view(ui, r);
                return;
            }
        }

        if let Some(max_zoom) = self.pending_fit.take() {
            self.fit_to_view(r, max_zoom);
        }

        let ptr = ui.input(|i| i.pointer.hover_pos());
        let ptr_in = ptr.is_some_and(|q| r.contains(q));

        // Zoom (pinch / ctrl+scroll) and pan (scroll) while hovering the canvas.
        if ptr_in {
            let zd = ui.input(|i| i.zoom_delta());
            if (zd - 1.0).abs() > 1e-4 {
                self.zoom_about(self.zoom * zd, ptr.unwrap(), r);
            }
            let sd = ui.input(|i| i.smooth_scroll_delta);
            if sd != Vec2::ZERO {
                self.pan += sd;
            }
        }

        let z = self.zoom;
        let origin = r.min + self.pan;
        let to_screen = |w: Pos2| pos2(origin.x + w.x * z, origin.y + w.y * z);

        // Background interaction first, so everything drawn later sits above it.
        // not focusable: a ring around the whole canvas would say nothing
        let bg = ui.interact(r, ui.scope_id().with("canvas_bg"), Sense::CLICK | Sense::DRAG);
        describe(&bg, egui::Role::Canvas, "Workflow canvas", None);
        match self.tool {
            Tool::Pan => {
                ui.ctx().set_cursor_icon(if bg.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
            }
            Tool::AddNode => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            _ => {}
        }
        // Shift+drag on the background draws a selection box; a plain drag pans.
        if bg.drag_started() && self.tool != Tool::Pan && ui.input(|i| i.modifiers.shift) {
            self.box_from = ui.input(|i| i.pointer.press_origin());
        }
        if bg.dragged() && self.box_from.is_none() {
            self.pan += bg.drag_delta();
        }

        // Dot grid
        let mut step = GRID * z;
        while step < 8.0 {
            step *= 2.0;
        }
        // Dots sit on the world grid: origin + k*step.
        let gx = r.left() + (origin.x - r.left()).rem_euclid(step);
        let gy0 = r.top() + (origin.y - r.top()).rem_euclid(step);
        let mut x = gx;
        while x < r.right() {
            let mut y = gy0;
            while y < r.bottom() {
                p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(1.8, 1.8)), 0.0, pal().grid_dot);
                y += step;
            }
            x += step;
        }

        // Edges
        let lr = self.graph.settings.left_to_right;
        let mut drawn = plan_edges(&self.graph, &mut self.routes, origin, z, &|name| measure(&p, name, 10.5 * z, true) + 14.0 * z);
        // The hovered block, else the one selected block: its lines are drawn over everything and the rest fade.
        let pointed = ptr.filter(|_| ptr_in && self.connecting.is_none() && self.box_from.is_none()).and_then(|q| {
            let under = |n: &&Node| Rect::from_min_size(to_screen(n.pos), n.kind.size() * z).contains(q);
            self.graph.nodes.iter().rev().find(under).map(|n| n.id)
        });
        let focus = pointed.or_else(|| self.selected_node()).filter(|&id| self.graph.has_lines(id));
        // pointing at a "back to" tag asks for its line
        let tagged = ptr.filter(|_| ptr_in && pointed.is_none() && self.connecting.is_none() && self.box_from.is_none()).and_then(|q| {
            drawn.iter().position(|de| de.back && de.label.as_ref().is_some_and(|l| l.1.contains(q)))
        });
        let tracing = focus.is_some() || tagged.is_some();
        let is_lit = |i: usize, e: &crate::model::Edge| tagged == Some(i) || focus.is_some_and(|f| e.from == f || e.to == f);
        let fade = |c: Color32, faded: bool| if faded { c.gamma_multiply(0.25) } else { c };
        let mut on_top: Vec<Shape> = vec![];
        for (i, de) in drawn.iter().enumerate() {
            if de.pts.len() < 2 {
                continue;
            }
            let selected = self.sel == Sel::Edge(i);
            let lit = is_lit(i, &self.graph.edges[i]);
            if selected {
                p.add(Shape::line(de.pts.clone(), Stroke::new(5.0 * z.max(0.6), pal().primary_soft)));
            }
            let col = if selected || de.cond || lit { pal().selected } else { pal().edge };
            let col = fade(col, tracing && !lit && !selected);
            let stroke = Stroke::new(if lit { 2.5 } else { 1.5 } * z.max(0.7), col);
            // a far return shows no more than the way to its tag until it is asked for
            let pts = match &de.label {
                Some((_, tag)) if de.back && !lit && !selected => vec![de.pts[0], tag.clamp(de.pts[0])],
                _ => de.pts.clone(),
            };
            let mut shapes = if de.dashed {
                Shape::dashed_line(&pts, stroke, 6.0 * z.max(0.7), 4.0 * z.max(0.7))
            } else {
                vec![Shape::line(pts, stroke)]
            };
            if let Some(head) = de.head.filter(|_| !de.back || lit || selected) {
                shapes.push(Shape::convex_polygon(head.to_vec(), col, Stroke::NONE));
            }
            if lit {
                on_top.extend(shapes);
            } else {
                p.extend(shapes);
            }
        }
        let mut labels: Vec<(String, Rect, bool)> = vec![];
        for (i, de) in drawn.iter_mut().enumerate() {
            if let Some((name, rect)) = de.label.clone() {
                labels.push((name, rect, tracing && !is_lit(i, &self.graph.edges[i])));
            }
        }
        // "asks" lines (an agent to the agents it may ask) and handoffs (to the nodes its tools can pass the run to):
        // both come from the agent's settings, not from edges, and are display only
        for a in self.graph.nodes.iter().filter(|n| n.kind == Kind::Agent && !self.graph.is_imported(n.id)) {
            let asked = a.cfg.subagents.iter().map(|s| (s, true));
            for (name, asks) in asked.chain(a.cfg.handoffs.iter().map(|s| (s, false))) {
                let found = self.graph.nodes.iter().find(|b| b.id != a.id && b.ident == name.trim() && (!asks || b.kind == Kind::Agent));
                let Some(b) = found else { continue };
                let (sa, sb) = (a.kind.size(), b.kind.size());
                // side to side, from whichever sides face each other
                let right = a.pos.x + sa.x * 0.5 <= b.pos.x + sb.x * 0.5;
                let height = if asks { 0.5 } else { 0.7 };
                let from = to_screen(pos2(a.pos.x + if right { sa.x } else { 0.0 }, a.pos.y + sa.y * height));
                let to = to_screen(pos2(b.pos.x + if right { 0.0 } else { sb.x }, b.pos.y + sb.y * height));
                let lit = focus.is_some_and(|f| a.id == f || b.id == f);
                let faded = tracing && !lit;
                let col = fade(pal().selected, faded);
                let (width, dash) = if asks { (1.2, 2.0) } else { (1.5, 6.0) };
                let stroke = Stroke::new(width * z.max(0.7), col);
                let mut shapes = Shape::dashed_line(&[from, to], stroke, dash * z.max(0.7), 4.0 * z.max(0.7));
                let tip = entry(from, to, Rect::from_min_size(to_screen(b.pos), sb * z));
                let head = arrowhead(from, tip, z);
                if asks {
                    shapes.push(Shape::circle_filled(to, 3.0 * z.max(0.7), col));
                } else {
                    shapes.push(Shape::convex_polygon(head.to_vec(), col, Stroke::NONE));
                }
                if lit {
                    on_top.extend(shapes);
                } else {
                    p.extend(shapes);
                }
                if !asks {
                    let size = vec2(measure(&p, "hands off", 10.5 * z, true) + 14.0 * z, 22.0 * z);
                    // half way along, and above the arrowhead where the line is too short for both
                    let mut label = Rect::from_center_size(from + (to - from) * 0.5, size);
                    let head = Rect::from_points(&head);
                    if label.intersects(head) {
                        label = label.translate(vec2(0.0, head.top() - 1.0 - label.bottom()));
                    }
                    labels.push(("hands off".into(), label, faded));
                }
            }
        }

        // Edge picking via background click
        if bg.clicked() && !ui.input(|i| i.modifiers.shift) {
            ui.memory_mut(|m| m.stop_text_input());
            if let Some(q) = bg.interact_pointer_pos() {
                match self.tool {
                    Tool::AddNode => {
                        let w = self.screen_to_world(r, q);
                        let size = Kind::Agent.size();
                        let id = self.graph.add_node(Kind::Agent, self.place(Kind::Agent, pos2(w.x, w.y) - size / 2.0));
                        self.sel = Sel::Node(id);
                        self.mark_dirty(now);
                    }
                    _ => {
                        let on_tag = |de: &DrawnEdge| de.back && de.label.as_ref().is_some_and(|l| l.1.contains(q));
                        // a far return that is not shown cannot be hit, only its tag
                        let on_line = |(i, de): (usize, &DrawnEdge)| {
                            (!de.back || self.sel == Sel::Edge(i)) && de.pts.windows(2).any(|s| dist_to_segment(q, s[0], s[1]) < 6.0)
                        };
                        let hit = drawn.iter().position(on_tag).or_else(|| drawn.iter().enumerate().position(on_line));
                        self.sel = hit.map_or(Sel::None, Sel::Edge);
                    }
                }
            }
        }

        // Under the nodes, so that one moved over the card stays in reach.
        let untouched = self.untouched();
        if untouched {
            let centres = self.graph.nodes.iter().map(|n| to_screen(n.pos + n.kind.size() / 2.0).to_vec2());
            let middle = centres.fold(Vec2::ZERO, |sum, c| sum + c) / self.graph.nodes.len() as f32;
            self.start_card_ui(ui, &p, middle.to_pos2(), now);
        }

        // Nodes (selected last so it renders on top)
        let problems = if untouched { vec![] } else { self.graph.located_issues() };
        let chosen = self.selection();
        let mut order: Vec<NodeId> = self.graph.nodes.iter().map(|n| n.id).collect();
        if let Some(sel) = self.selected_node() {
            order.retain(|i| *i != sel);
            order.push(sel);
        }
        let connecting = self.connecting;
        let mut start_connect: Option<Connecting> = None;
        let mut open_child: Option<std::path::PathBuf> = None;
        let mut port_hot: Vec<(Pos2, bool)> = vec![];

        for id in &order {
            let Some(n) = self.graph.node(*id).cloned() else { continue };
            let n = &n;
            let rect = Rect::from_min_size(to_screen(n.pos), n.kind.size() * z);
            let hit = rect.intersect(r);
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let resp = ui.interact(hit, ui.scope_id().with(("node", *id)), Sense::click_and_drag());
            let selected = chosen.contains(id);
            resp.widget_info(|| {
                let run = match self.run.node_run.get(&n.ident) {
                    Some(NodeRun::Running) => ", running",
                    Some(NodeRun::Done) => ", done",
                    Some(NodeRun::Waiting) => ", waiting",
                    Some(NodeRun::Failed) => ", failed",
                    None => "",
                };
                let wrong = if problems.iter().any(|(at, _)| *at == Place::Node(*id)) { ", has a problem" } else { "" };
                egui::WidgetInfo::selected(egui::Role::Button, true, selected, format!("{} node {}{run}{wrong}", n.kind.label(), n.name))
            });
            if resp.hovered() && connecting.is_none() {
                ui.ctx().set_cursor_icon(match self.tool {
                    Tool::Connect => CursorIcon::Crosshair,
                    Tool::Pan => CursorIcon::Grab,
                    _ => CursorIcon::PointingHand,
                });
            }
            let node_run = self.run.node_run.get(&n.ident).copied();
            let activity = if node_run == Some(NodeRun::Running) { self.run.activity_label(&n.ident, now) } else { None };
            let cut = draw_node(&p, n, rect, z, selected, resp.hovered(), node_run, now, activity.as_deref());
            // where the run-status dot is; pointing at it has its own tooltip
            let badge = Rect::from_center_size(pos2(rect.right() - 9.0 * z, rect.top() + 9.0 * z), vec2(16.0, 16.0) * z.max(1.0));
            let wrong: Vec<&str> = problems.iter().filter(|(at, _)| *at == Place::Node(*id)).map(|(_, message)| message.as_str()).collect();
            let spot = problem_spot(rect, z);
            if !wrong.is_empty() {
                draw_problem_mark(&p, spot);
                ui.interact(spot.intersect(hit), ui.scope_id().with(("problem", *id)), Sense::hover()).on_hover_text(wrong.join("\n"));
            }
            // A card that cut its name short says it in full when pointed at.
            let on_mark = |q| (node_run.is_some() && badge.contains(q)) || (!wrong.is_empty() && spot.contains(q));
            if cut && connecting.is_none() && !resp.hover_pos().is_some_and(on_mark) {
                resp.clone().on_hover_ui(|ui| {
                    ui.set_max_width(340.0);
                    ui.label(RichText::new(&n.name).size(12.0).semi(ui).color(pal().ink));
                    ui.label(RichText::new(&n.ident).size(11.0).monospace().color(pal().muted));
                });
            }
            if let Some(st) = node_run {
                // Hovering the run-status dot explains it and shows what the node produced.
                let tip = ui.interact(badge.intersect(hit), ui.scope_id().with(("badge", *id)), Sense::hover());
                if tip.hovered() && connecting.is_none() {
                    ui.ctx().set_cursor_icon(CursorIcon::Help);
                }
                let (name, ident) = (n.name.clone(), n.ident.clone());
                tip.on_hover_ui(|ui| self.run.badge_tooltip(ui, &name, &ident, st, now));
            }

            if resp.double_clicked() && n.kind == Kind::Subgraph {
                open_child = crate::model::subgraph_manifest(self.graph.base_dir.as_deref(), &n.cfg.subgraph);
            }
            if resp.clicked() || resp.drag_started() {
                let adding = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if resp.clicked() && adding {
                    self.toggle_selected(*id);
                } else if resp.drag_started() && self.selection().contains(id) {
                    self.sel = Sel::Node(*id); // dragging one of a group keeps the group
                } else {
                    self.set_selection(vec![*id]);
                }
                ui.memory_mut(|m| m.stop_text_input());
            }
            if resp.drag_started() {
                match self.tool {
                    Tool::Connect => {
                        let outs = self.graph.output_count(n);
                        let port = (0..outs)
                            .find(|pt| !self.graph.edges.iter().any(|e| e.from == *id && e.port == *pt))
                            .unwrap_or(0);
                        if outs > 0 {
                            start_connect = Some(Connecting { from: *id, port });
                        }
                    }
                    Tool::Pan => {}
                    _ => {
                        let others = self.selection().into_iter().filter(|x| x != id).filter_map(|x| self.graph.node(x).map(|n| (x, n.pos))).collect();
                        let start = self.graph.node(*id).map_or(Pos2::ZERO, |n| n.pos);
                        self.node_drag = Some(NodeDrag { id: *id, start, acc: Vec2::ZERO, others });
                    }
                }
            }
            if resp.dragged() {
                if self.tool == Tool::Pan {
                    self.pan += resp.drag_delta();
                } else if let Some(d) = self.node_drag.as_mut().filter(|d| d.id == *id) {
                    d.acc += resp.drag_delta() / z;
                    // the dragged card lands on the grid; the others move with it and keep their distance to it
                    let to = d.start + d.acc;
                    let by = if self.config.snap { n.kind.on_grid(to) } else { to } - d.start;
                    let moves: Vec<(NodeId, Pos2)> = std::iter::once((d.id, d.start)).chain(d.others.iter().copied()).map(|(id, from)| (id, from + by)).collect();
                    for (id, pos) in moves {
                        if let Some(node) = self.graph.node_mut(id) {
                            node.pos = pos;
                        }
                    }
                    self.last_edit = Some(now);
                }
            }
            if resp.drag_stopped() {
                self.node_drag = None;
            }
        }

        // Highlighted lines, then all labels: above the cards, so a label is never hidden
        p.extend(on_top);
        labels.sort_by_key(|l| !l.2); // faded ones first
        for (name, rect, faded) in &labels {
            p.rect_filled(*rect, cr(5.0 * z), pal().panel);
            p.rect_stroke(*rect, cr(5.0 * z), Stroke::new(1.0, fade(pal().label_border, *faded)), StrokeKind::Inside);
            text(&p, rect.center(), Align2::CENTER_CENTER, name, 10.5 * z, W::Medium, true, fade(pal().primary, *faded));
        }

        // Ports (above nodes)
        for id in &order {
            let Some(n) = self.graph.node(*id) else { continue };
            let selected = self.sel == Sel::Node(*id);
            let ins: Vec<Pos2> = (0..n.kind.inputs()).filter_map(|j| self.graph.in_port(*id, j)).map(to_screen).collect();
            let outs: Vec<Pos2> = (0..self.graph.output_count(n)).filter_map(|j| self.graph.out_port(*id, j)).map(to_screen).collect();
            for &c in &ins {
                let hot = connecting.is_some_and(|cn| cn.from != *id);
                draw_port(&p, c, z, if selected { pal().selected } else { pal().edge }, hot);
                port_hot.push((c, hot));
            }
            for (j, &c) in outs.iter().enumerate() {
                if !r.contains(c) {
                    continue;
                }
                let cond = n.kind == Kind::Conditional;
                let hit = Rect::from_center_size(c, vec2(22.0, 22.0));
                // dragged only, so the keyboard does not stop at it
                let resp = ui.interact(hit, ui.scope_id().with(("out", *id, j)), Sense::DRAG);
                describe(&resp, egui::Role::Button, &format!("Output {} of {}: drag to connect", j + 1, n.name), None);
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                }
                let active = connecting.is_some_and(|cn| cn.from == *id && cn.port == j);
                let col = if selected || cond { pal().selected } else { pal().edge };
                draw_port(&p, c, z, col, resp.hovered() || active || self.tool == Tool::Connect);
                if resp.drag_started() {
                    start_connect = Some(Connecting { from: *id, port: j });
                    self.sel = Sel::Node(*id);
                }
            }
        }
        if let Some(c) = start_connect {
            self.connecting = Some(c);
        }
        if let Some(manifest) = open_child {
            let now = ui.input(|i| i.time);
            self.open_subgraph(&manifest, now);
        }

        // Live connection preview + completion
        if let Some(cn) = self.connecting {
            let q = ui.input(|i| i.pointer.latest_pos());
            if let (Some(q), Some(a)) = (q, self.graph.out_port(cn.from, cn.port)) {
                let a = to_screen(a);
                let (pts, _) = forward_edge(a, q, z, lr);
                p.add(Shape::line(pts, Stroke::new(1.5 * z.max(0.7), pal().primary)));
                p.circle_filled(q, 3.5, pal().primary);
            }
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if !ui.input(|i| i.pointer.any_down()) {
                if let Some(q) = q {
                    let also = ui.input(|i| i.modifiers.shift);
                    self.finish_connection(cn, q, r, now, also);
                }
                self.connecting = None;
            }
        }

        // The selection box being dragged
        if let Some(from) = self.box_from {
            let to = ui.input(|i| i.pointer.latest_pos()).unwrap_or(from);
            let area = Rect::from_two_pos(from, to);
            p.rect_filled(area, 0.0, pal().primary.gamma_multiply(0.07));
            p.rect_stroke(area, 0.0, Stroke::new(1.0, pal().primary), StrokeKind::Inside);
            if !ui.input(|i| i.pointer.any_down()) {
                let world = Rect::from_two_pos(self.screen_to_world(r, from), self.screen_to_world(r, to));
                self.select_in(world);
                self.box_from = None;
            }
        }
        let count = self.selection().len();
        if count > 1 {
            let key = if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" };
            let hint = format!("{count} nodes selected · {key}C copy · {key}D duplicate · Del delete");
            let w = measure(&p, &hint, 11.0, false) + 24.0;
            let pill = Rect::from_center_size(pos2(r.center().x, r.top() + 90.0), vec2(w, 26.0));
            p.rect_filled(pill, cr(6.0), pal().primary_soft);
            text(&p, pill.center(), Align2::CENTER_CENTER, &hint, 11.0, W::Medium, false, pal().primary);
        }

        self.canvas_overlays(ui, &p, r, now);
        self.canvas_rect = r;
        self.find_ui(ui, r);
    }

    /// The pointer as a point of the graph, while it is over the canvas.
    pub fn pointer_in_world(&self, ui: &Ui) -> Option<Pos2> {
        ui.input(|i| i.pointer.latest_pos()).filter(|q| self.canvas_rect.contains(*q)).map(|q| self.screen_to_world(self.canvas_rect, q))
    }

    /// Lays every node out again and fits the result in view; one undo step.
    pub fn auto_arrange(&mut self, now: f64) {
        crate::layout::auto_layout(&mut self.graph);
        self.node_drag = None;
        self.pending_fit = Some(1.0);
        self.mark_dirty(now);
    }

    /// Lays the selected blocks out among themselves; the other blocks and the view stay put. One undo step.
    pub fn arrange_selected(&mut self, now: f64) {
        let ids = self.selection();
        crate::layout::arrange_selection(&mut self.graph, &ids);
        self.node_drag = None;
        self.mark_dirty(now);
    }

    /// Moves every block, or with two or more selected only those, to the nearest place on the grid; the arrangement
    /// and the view stay. One undo step.
    pub fn align_to_grid(&mut self, now: f64) {
        let ids = self.to_align();
        crate::layout::align(&mut self.graph, &ids);
        self.node_drag = None;
        self.mark_dirty(now);
    }

    /// The blocks *Align to grid* is about.
    fn to_align(&self) -> Vec<NodeId> {
        let chosen = self.selection();
        if chosen.len() > 1 {
            chosen
        } else {
            self.graph.nodes.iter().map(|n| n.id).collect()
        }
    }

    fn finish_connection(&mut self, cn: Connecting, q: Pos2, r: Rect, now: f64, also: bool) {
        if !r.contains(q) {
            return;
        }
        let z = self.zoom;
        let origin = r.min + self.pan;
        let mut best: Option<(f32, NodeId, usize)> = None;
        for n in &self.graph.nodes {
            if n.id == cn.from {
                continue;
            }
            let rect = Rect::from_min_size(pos2(origin.x + n.pos.x * z, origin.y + n.pos.y * z), n.kind.size() * z);
            let inside = rect.expand(6.0).contains(q);
            for j in 0..n.kind.inputs() {
                let Some(c) = self.graph.in_port(n.id, j).map(|c| pos2(origin.x + c.x * z, origin.y + c.y * z)) else { continue };
                let d = (c - q).length();
                if (inside || d < 26.0) && best.is_none_or(|b| d < b.0) {
                    best = Some((d, n.id, j));
                }
            }
        }
        if let Some((_, to, to_port)) = best {
            // Shift adds a destination to a router branch (it then runs them in parallel) instead of re-routing it
            let made = if also { self.graph.connect_also(cn.from, cn.port, to, to_port) } else { self.graph.connect(cn.from, cn.port, to, to_port) };
            if made {
                self.mark_dirty(now);
            }
        }
    }

    /// The suggestion to flow the other way, under the layout buttons, its right edge at `corner`.
    fn direction_offer_ui(&mut self, ui: &mut Ui, p: &Painter, corner: Pos2, now: f64) {
        let Some(o) = &self.direction_offer else { return };
        if o.lr != self.graph.settings.left_to_right || o.positions != positions(&self.graph) {
            self.direction_offer = None;
            return;
        }
        let way = if o.lr { "top to bottom" } else { "left to right" };
        let label = format!("Try {way}: fits at {:.0}% instead of {:.0}%", o.zoom_there * 100.0, o.zoom_here * 100.0);
        let close = Rect::from_min_size(pos2(corner.x - 27.0, corner.y), vec2(27.0, 27.0));
        let w = measure(p, &label, 11.0, false) + 24.0;
        let offer = Rect::from_min_size(pos2(close.left() - 4.0 - w, corner.y), vec2(w, 27.0));
        let take = button(ui, offer, "direction_offer", &label);
        p.rect_filled(offer, cr(6.0), if take.hovered() { pal().surface } else { pal().primary_soft });
        p.rect_stroke(offer, cr(6.0), Stroke::new(1.0, pal().primary), StrokeKind::Inside);
        text(p, offer.center(), Align2::CENTER_CENTER, &label, 11.0, W::Medium, false, pal().primary);
        let dismiss = button(ui, close, "direction_offer_close", "Keep this direction");
        p.rect_filled(close, cr(6.0), if dismiss.hovered() { pal().surface } else { pal().panel });
        p.rect_stroke(close, cr(6.0), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
        text(p, close.center(), Align2::CENTER_CENTER, "×", 14.0, W::Medium, false, pal().muted);
        if take.on_hover_text("Lays the graph out that way (Undo puts it back)").clicked() {
            self.graph.settings.left_to_right = !self.graph.settings.left_to_right;
            self.auto_arrange(now);
            self.direction_offer = None;
        } else if dismiss.on_hover_text("Keep this direction").clicked() {
            self.direction_offer = None;
        }
    }

    /// What to do with a workflow that holds Start and End only: shown between the two until the first change.
    fn start_card_ui(&mut self, ui: &mut Ui, p: &Painter, middle: Pos2, now: f64) {
        let card_rect = Rect::from_center_size(middle, vec2(340.0, 116.0));
        let (top, x) = (card_rect.top(), card_rect.center().x);
        p.rect_filled(card_rect, cr(10.0), pal().panel);
        let outline = [card_rect.left_top(), card_rect.right_top(), card_rect.right_bottom(), card_rect.left_bottom(), card_rect.left_top()];
        p.extend(egui::Shape::dashed_line(&outline, Stroke::new(1.0, pal().faint), 5.0, 4.0));
        text(p, pos2(x, top + 24.0), Align2::CENTER_CENTER, "Drag an AI agent here", 14.0, W::Bold, false, pal().ink);
        text(p, pos2(x, top + 47.0), Align2::CENTER_CENTER, "From the library. Then connect Start → agent → End.", 11.5, W::Regular, false, pal().muted);

        let choice = |ui: &mut Ui, left: f32, id: &str, label: &str, tip: &str| {
            let rect = Rect::from_min_size(pos2(left, top + 70.0), vec2(150.0, 30.0));
            let resp = button(ui, rect, id, label);
            p.rect_filled(rect, cr(6.0), if resp.hovered() { pal().surface } else { pal().panel });
            p.rect_stroke(rect, cr(6.0), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
            text(p, rect.center(), Align2::CENTER_CENTER, label, 12.0, W::Medium, false, pal().ink);
            resp.on_hover_text(tip).clicked()
        };
        let example = choice(ui, x - 156.0, "start_example", "Open an example", "A travel planner: one agent with a tool that looks up the weather");
        let file = choice(ui, x + 6.0, "start_file", "Open a .py file…", "Read a LangGraph file, or open a Graphelier workflow (.json)");
        if example {
            self.open_example(now);
        }
        if file {
            self.pick_and_import(now);
        }
    }

    fn canvas_overlays(&mut self, ui: &mut Ui, p: &Painter, r: Rect, now: f64) {
        // The buttons on the right are placed from the right edge. The workflow's name sits level with them and is cut
        // short before them, so that a long one never runs under them.
        let part = self.selection().len() > 1;
        let narrow = r.width() < 680.0;
        let (arrange_w, align_w) = (if part { 116.0 } else { 92.0 }, if narrow { 48.0 } else { 92.0 });
        let pill = Rect::from_min_size(pos2(r.right() - 19.0 - 115.0, r.top() + 27.0), vec2(115.0, 27.0));
        let arrange = Rect::from_min_size(pos2(pill.left() - 8.0 - arrange_w, pill.top()), vec2(arrange_w, 27.0));
        let align = Rect::from_min_size(pos2(arrange.left() - 8.0 - align_w, pill.top()), vec2(align_w, 27.0));

        // Name and version
        // a hidden library leaves its "show" button in this corner: the title moves aside for it
        let left = r.left() + if self.library_open { 24.0 } else { 62.0 };
        let version = crate::chrome::version_label(&self.graph.settings.version);
        let version_w = version.as_ref().map_or(0.0, |v| measure(p, v, 11.0, true) + 10.0);
        // measured in the weight the name is drawn in (semibold is narrower than bold)
        let name_width = |s: &str| p.layout_no_wrap(s.to_string(), egui::FontId::new(22.0, family(p.ctx(), W::Bold, false)), egui::Color32::WHITE).size().x;
        let name = shorten(&self.workflow_name, align.left() - 16.0 - left - version_w, &name_width);
        let cy = pill.center().y;
        // the canvas colour behind the words only, so the graph shows everywhere else
        p.rect_filled(Rect::from_min_size(pos2(left - 4.0, cy - 16.0), vec2(name_width(&name) + version_w + 8.0, 32.0)), cr(4.0), pal().canvas);
        let end = text(p, pos2(left, cy), Align2::LEFT_CENTER, &name, 22.0, W::Bold, false, pal().ink).right();
        if let Some(version) = version {
            text(p, pos2(end + 10.0, cy + 2.0), Align2::LEFT_CENTER, &version, 11.0, W::Medium, true, pal().muted);
        }

        let chip = |resp: &egui::Response, rect: Rect, hot: bool| {
            p.rect_filled(rect, cr(6.0), if hot && resp.hovered() { pal().surface } else { pal().panel });
            p.rect_stroke(rect, cr(6.0), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
        };
        // made from left to right, the order Tab walks them in

        // greyed out when there is nothing to move; a short name where the canvas is narrow
        let label = if narrow { "Align" } else { "Align to grid" };
        let off = !crate::layout::aligned(&self.graph, &self.to_align());
        let resp = button(ui, align, "align_to_grid", label);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, off, "Align to grid"));
        chip(&resp, align, off);
        text(p, align.center(), Align2::CENTER_CENTER, label, 11.0, W::Medium, false, if off { pal().muted } else { pal().faint });
        let tip = match (off, part) {
            (false, _) => "Already on the grid",
            (true, true) => "Move the selected nodes to the nearest place on the grid (Undo puts them back)",
            (true, false) => "Move all nodes to the nearest place on the grid (Undo puts them back)",
        };
        if resp.on_hover_text(tip).clicked() && off {
            self.align_to_grid(now);
        }

        // with two or more blocks selected it arranges those only
        let (label, tip) = match part {
            true => ("Arrange selection", "Arrange the selected nodes only (Undo puts them back)"),
            false => ("Auto-layout", "Arrange all nodes (Undo puts them back)"),
        };
        let resp = button(ui, arrange, "auto_layout", label);
        chip(&resp, arrange, true);
        text(p, arrange.center(), Align2::CENTER_CENTER, label, 11.0, W::Medium, false, pal().muted);
        if resp.on_hover_text(tip).clicked() {
            if part {
                self.arrange_selected(now);
            } else {
                self.auto_arrange(now);
                self.direction_offer = direction_offer(&mut self.graph, r);
            }
        }

        // Direction of flow (click to switch)
        let lr = self.graph.settings.left_to_right;
        let way = if lr { "Left to right" } else { "Top to bottom" };
        let resp = button(ui, pill, "orientation", &format!("Flow direction: {way}"));
        chip(&resp, pill, true);
        icons::paint(p, if lr { Icon::LeftToRight } else { Icon::TopToBottom }, pill.left_center() + vec2(9.0 + 7.0, 0.0), 14.0, pal().muted);
        text(p, pill.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, way, 11.0, W::Medium, false, pal().muted);
        let tip = if lr { "Switch to top to bottom (lays the graph out again)" } else { "Switch to left to right (lays the graph out again)" };
        if resp.on_hover_text(tip).clicked() {
            self.graph.settings.left_to_right = !lr;
            self.auto_arrange(now);
        }
        self.direction_offer_ui(ui, p, pos2(pill.right(), pill.bottom() + 8.0), now);

        // Tool palette
        let tools = Rect::from_min_size(pos2(r.left() + 20.0, r.bottom() - 58.0), vec2(181.0, 40.0));
        card(p, tools, 9.0);
        let defs = [
            (Tool::Select, Icon::Cursor, "Select (V)"),
            (Tool::Pan, Icon::Pan, "Pan (H)"),
            (Tool::Connect, Icon::Connector, "Connect (C)"),
            (Tool::AddNode, Icon::Plus, "Add node (A)"),
        ];
        for (i, (tool, icon, tip)) in defs.iter().enumerate() {
            let b = Rect::from_min_size(tools.min + vec2(5.0 + i as f32 * 34.0, 5.0), vec2(31.0, 30.0));
            let active = self.tool == *tool;
            let resp = toggle_button(ui, b, tip, tip, active);
            if active {
                p.rect_filled(b, cr(5.0), pal().primary_soft);
            } else if resp.hovered() {
                p.rect_filled(b, cr(5.0), pal().surface);
            }
            icons::paint(p, *icon, b.center(), 17.0, if active { pal().primary } else { pal().muted });
            if resp.on_hover_text(*tip).clicked() {
                self.tool = *tool;
            }
        }
        p.line_segment(
            [tools.min + vec2(141.5, 11.0), tools.min + vec2(141.5, 29.0)],
            Stroke::new(1.0, pal().node_border),
        );
        let fit = Rect::from_min_size(tools.min + vec2(145.0, 5.0), vec2(31.0, 30.0));
        let fresp = button(ui, fit, "fit", "Fit to view");
        if fresp.hovered() {
            p.rect_filled(fit, cr(5.0), pal().surface);
        }
        icons::paint(p, Icon::Fit, fit.center(), 17.0, pal().muted);
        if fresp.on_hover_text("Fit to view").clicked() {
            self.fit_to_view(r, 1.5);
        }

        // Zoom
        let zr = Rect::from_min_size(pos2(r.left() + 209.0, r.bottom() - 58.0), vec2(95.0, 37.0));
        card(p, zr, 8.0);
        let cy = zr.center().y;
        let minus = Rect::from_center_size(pos2(zr.left() + 10.0 + 7.5, cy), vec2(26.0, 28.0));
        let plus = Rect::from_center_size(pos2(zr.left() + 70.0 + 7.5, cy), vec2(26.0, 28.0));
        let label = Rect::from_center_size(pos2(zr.left() + 34.0 + 13.5, cy), vec2(34.0, 28.0));
        let centre = r.center();
        for (rect, icon, delta, id, name) in [(minus, Icon::Minus, -0.1_f32, "zoom_out", "Zoom out"), (plus, Icon::Plus, 0.1, "zoom_in", "Zoom in")] {
            let resp = button(ui, rect, id, name);
            if resp.hovered() {
                p.rect_filled(rect, cr(4.0), pal().surface);
            }
            icons::paint(p, icon, rect.center(), 15.0, pal().muted);
            if resp.clicked() {
                let nz = ((self.zoom + delta) * 10.0).round() / 10.0;
                self.zoom_about(nz, centre, r);
            }
        }
        let lresp = button(ui, label, "zoom_reset", &format!("Zoom {}%: reset to 100%", (self.zoom * 100.0).round()));
        text(p, label.center(), Align2::CENTER_CENTER, &format!("{}%", (self.zoom * 100.0).round()), 11.0, W::Medium, true, pal().ink);
        if lresp.on_hover_text("Reset zoom to 100%").clicked() {
            self.zoom_about(1.0, centre, r);
        }

        // Undo / redo (Cmd/Ctrl+Z, Cmd/Ctrl+Shift+Z): greyed out when there is nothing to step to
        let ur = Rect::from_min_size(pos2(zr.right() + 8.0, zr.top()), vec2(62.0, 37.0));
        card(p, ur, 8.0);
        let now = ui.input(|i| i.time);
        let (undo, redo) = (self.history.can_undo(&self.graph), self.history.can_redo(&self.graph));
        let ukey = if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" };
        for (i, icon, id, enabled, tip) in [
            (0.0, Icon::Undo, "undo", undo, format!("Undo ({ukey}Z)")),
            (1.0, Icon::Redo, "redo", redo, format!("Redo ({ukey}Shift+Z)")),
        ] {
            let rect = Rect::from_center_size(pos2(ur.left() + 17.0 + i * 28.0, ur.center().y), vec2(28.0, 28.0));
            let name = if icon == Icon::Undo { "Undo" } else { "Redo" };
            let resp = button(ui, rect, id, name);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
            if enabled && resp.hovered() {
                p.rect_filled(rect, cr(4.0), pal().surface);
            }
            icons::paint(p, icon, rect.center(), 15.0, if enabled { pal().muted } else { pal().faint });
            if resp.on_hover_text(tip).clicked() && enabled {
                if icon == Icon::Undo {
                    self.undo(now);
                } else {
                    self.redo(now);
                }
            }
        }

        self.minimap(ui, p, r);
    }

    fn minimap(&mut self, ui: &mut Ui, p: &Painter, r: Rect) {
        let card_r = Rect::from_min_size(pos2(r.right() - 16.0 - 149.0, r.bottom() - 16.0 - 101.0), vec2(149.0, 101.0));
        let z = self.zoom;
        let vis = Rect::from_min_size(pos2(-self.pan.x / z, -self.pan.y / z), r.size() / z);
        let mut bb = Rect::NOTHING;
        for n in &self.graph.nodes {
            bb = bb.union(Rect::from_min_size(n.pos, n.kind.size()));
        }
        // It helps to find what is out of sight. On a narrow canvas it would cover too much of the graph, and with all of
        // the graph in view it has nothing to say (unless it is being dragged: it must not vanish under the pointer).
        let id = ui.scope_id().with("minimap");
        let all_in_view = !bb.is_positive() || vis.contains_rect(bb);
        if r.width() < MINIMAP_FROM_WIDTH || (all_in_view && !ui.ctx().is_being_dragged(id)) {
            return;
        }
        card(p, card_r, 8.0);
        text_tracked(p, pos2(card_r.left() + 9.0, card_r.top() + 7.0 + 6.75), "MINIMAP", 8.5, W::Medium, true, 1.0, pal().muted);
        let ov = Rect::from_min_size(card_r.min + vec2(9.0, 25.0), vec2(131.0, 69.0));
        p.rect_filled(ov, cr(4.0), pal().primary_hint);
        p.rect_stroke(ov, cr(4.0), Stroke::new(1.0, pal().label_border), StrokeKind::Inside);

        let chosen = self.selection();
        if !bb.is_positive() {
            bb = vis;
        }
        let world = bb.union(vis).expand(24.0);
        let scale = (ov.width() / world.width()).min(ov.height() / world.height());
        let off = ov.center() - world.center().to_vec2() * scale;
        let map = |w: Pos2| pos2(off.x + w.x * scale, off.y + w.y * scale);
        let mp = p.with_clip_rect(ov.shrink(1.0));
        for n in &self.graph.nodes {
            let a = map(n.pos);
            let rect = Rect::from_min_size(a, n.kind.size() * scale);
            let sel = chosen.contains(&n.id);
            mp.rect_filled(rect, cr(1.5), if sel { pal().primary } else { pal().minimap_node });
        }
        let vr = Rect::from_min_max(map(vis.min), map(vis.max));
        mp.rect_filled(vr, 0.0, pal().primary.gamma_multiply(0.055));
        mp.rect_stroke(vr, cr(2.0), Stroke::new(1.0, pal().primary), StrokeKind::Inside);

        // a pointer control: the keyboard has nowhere to point
        let resp = ui.interact(ov, id, Sense::CLICK | Sense::DRAG);
        describe(&resp, egui::Role::Button, "Overview map", None);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() || resp.dragged() {
            if let Some(q) = resp.interact_pointer_pos() {
                let w = pos2((q.x - off.x) / scale, (q.y - off.y) / scale);
                self.pan = r.size() / 2.0 - vec2(w.x, w.y) * z;
            }
        }
    }
}

/// The strokes of the sign inside a status badge of radius `r` around `c`: a tick when the node is done, two bars when it
/// waits for an answer, a cross when it failed. The three states differ in shape, so colour is not what tells them
/// apart. A running node has its spinner instead.
fn run_mark(st: NodeRun, c: Pos2, r: f32) -> Vec<Vec<Pos2>> {
    let at = |x: f32, y: f32| c + vec2(x, y) * r;
    match st {
        NodeRun::Done => vec![vec![at(-0.5, 0.05), at(-0.14, 0.4), at(0.52, -0.32)]],
        NodeRun::Waiting => vec![vec![at(-0.24, -0.4), at(-0.24, 0.4)], vec![at(0.24, -0.4), at(0.24, 0.4)]],
        NodeRun::Failed => vec![vec![at(-0.34, -0.34), at(0.34, 0.34)], vec![at(0.34, -0.34), at(-0.34, 0.34)]],
        NodeRun::Running => vec![],
    }
}

/// A finished or waiting status as a filled disc with its sign, in the colour of the panel so that it shows in every
/// tint.
pub(crate) fn run_badge(p: &Painter, st: NodeRun, c: Pos2, r: f32, col: Color32) {
    p.circle_filled(c, r, col);
    for line in run_mark(st, c, r) {
        p.add(egui::Shape::line(line, Stroke::new((r * 0.27).max(1.2), pal().panel)));
    }
}

fn card(p: &Painter, rect: Rect, radius: f32) {
    p.add(
        Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: pal().shadow,
        }
        .as_shape(rect, cr(radius)),
    );
    p.rect_filled(rect, cr(radius), pal().panel);
    p.rect_stroke(rect, cr(radius), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_finished_or_waiting_status_has_a_shape_of_its_own() {
        let marks: Vec<Vec<Vec<Pos2>>> = [NodeRun::Done, NodeRun::Waiting, NodeRun::Failed].into_iter().map(|st| run_mark(st, pos2(0.0, 0.0), 10.0)).collect();
        for (i, a) in marks.iter().enumerate() {
            assert!(!a.is_empty());
            // inside the disc, with room for the stroke
            assert!(a.iter().flatten().all(|p| p.to_vec2().length() < 8.0), "{a:?}");
            assert!(marks.iter().skip(i + 1).all(|b| a != b));
        }
    }

    #[test]
    fn the_other_direction_is_offered_only_when_it_fits_clearly_larger() {
        let mut g = Graph::default();
        for i in 0..8 {
            g.push_node(Kind::Agent, format!("a{i}"), format!("a{i}"), vec![]);
        }
        for i in 1..8 {
            let (a, b) = (g.nodes[i - 1].id, g.nodes[i].id);
            g.connect(a, 0, b, 0);
        }
        crate::layout::auto_layout(&mut g);
        let before = positions(&g);
        // a chain running down a wide, low canvas is better sideways; on a tall, narrow one it is not
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(2000.0, 500.0));
        let offer = direction_offer(&mut g, wide).expect("an offer");
        assert!(offer.zoom_there > offer.zoom_here);
        assert!(positions(&g) == before && !g.settings.left_to_right, "trying it changed nothing");
        assert!(direction_offer(&mut g, Rect::from_min_size(Pos2::ZERO, vec2(500.0, 2000.0))).is_none());
    }

    /// Every sample workflow, laid out in both directions.
    fn laid_out() -> Vec<(String, Graph)> {
        let mut all = vec![];
        for file in std::fs::read_dir("fixtures").unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "py")) {
            let text = std::fs::read_to_string(&file).unwrap();
            for lr in [false, true] {
                let Ok(found) = crate::importer::import_python(&text, None) else { continue };
                let mut g = found.graph;
                g.settings.left_to_right = lr;
                crate::layout::auto_layout(&mut g);
                all.push((format!("{} lr {lr}", file.display()), g));
            }
        }
        assert!(all.len() > 20);
        all
    }

    #[test]
    fn a_dashed_line_never_hides_on_a_solid_one() {
        let mut dashed = 0;
        for (name, g) in laid_out() {
            for z in [0.5, 1.0] {
                let drawn = plan_edges(&g, &mut Default::default(), Pos2::ZERO, z, &|s| s.len() as f32 * 6.3 + 14.0);
                let solid: Vec<Vec<Pos2>> = drawn.iter().filter(|d| !d.dashed && !d.back).map(|d| d.pts.clone()).collect();
                for (e, d) in g.edges.iter().zip(&drawn).filter(|(_, d)| d.dashed && !d.back) {
                    dashed += 1;
                    assert!(on_top_of(&d.pts, &solid, 2.0) < 6.0, "{name} at {z}: {:?} to {:?} lies on a solid line", g.node(e.from).map(|n| &n.name), g.node(e.to).map(|n| &n.name));
                    let port = g.out_port(e.from, e.port).unwrap();
                    assert!((d.pts[0] - pos2(port.x * z, port.y * z)).length() < 5.0, "{name}: it still starts at its port");
                }
            }
        }
        assert!(dashed > 0);
    }

    #[test]
    fn fit_to_view_keeps_the_lines_in_sight() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(886.0, 768.0));
        for (name, g) in laid_out() {
            let mut app = App::new();
            app.graph = g;
            app.fit_to_view(canvas, 1.0);
            if app.zoom <= MIN_ZOOM {
                continue; // too large for any zoom
            }
            let drawn = plan_edges(&app.graph, &mut Default::default(), app.pan.to_pos2(), app.zoom, &|s| s.len() as f32 * 6.3 + 14.0);
            for p in drawn.iter().filter(|d| !d.back).flat_map(|d| &d.pts) {
                assert!(canvas.contains(*p), "{name}: a line leaves the canvas at {p:?}");
            }
        }
    }

    #[test]
    fn only_returns_to_much_earlier_blocks_become_tags() {
        let mut g = Graph::default();
        let ids: Vec<NodeId> = (0..6).map(|i| g.push_node(Kind::Agent, format!("a{i}"), format!("a{i}"), vec![])).collect();
        let edge = |from, to| crate::model::Edge { from, port: 0, to, to_port: 0, kind: EdgeKind::Static };
        for w in ids.windows(2) {
            g.edges.push(edge(w[0], w[1]));
        }
        g.edges.push(edge(ids[4], ids[0])); // four edges back
        g.edges.push(edge(ids[5], ids[3])); // two
        for lr in [false, true] {
            g.settings.left_to_right = lr;
            crate::layout::auto_layout(&mut g);
            assert_eq!(far_returns(&g), [false, false, false, false, false, true, false], "lr {lr}");
            let drawn = plan_edges(&g, &mut Default::default(), Pos2::ZERO, 1.0, &|s| s.len() as f32 * 6.3 + 14.0);
            assert_eq!(drawn[5].label.as_ref().map(|l| l.0.as_str()), Some("back to a0"));
            let (port, tag) = (drawn[5].pts[0], drawn[5].label.as_ref().unwrap().1);
            assert!((tag.clamp(port) - port).length() < 30.0, "lr {lr}: the tag is by the port its line leaves");
            assert!(drawn[6].label.is_none());
        }
        // folding a chain sends lines back up the screen, but they go forward
        let mut chain = Graph::default();
        let ids: Vec<NodeId> = (0..20).map(|i| chain.push_node(Kind::Agent, format!("a{i}"), format!("a{i}"), vec![])).collect();
        for w in ids.windows(2) {
            chain.edges.push(edge(w[0], w[1]));
        }
        crate::layout::auto_layout(&mut chain);
        assert!(far_returns(&chain).iter().all(|b| !b));
    }

    #[test]
    fn a_long_name_is_cut_to_the_room_it_has() {
        let width = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(shorten("Planner", 100.0, &width), "Planner");
        assert_eq!(shorten("Research assistant", 100.0, &width), "Research…");
        assert_eq!(shorten("Planner", 5.0, &width), "");
    }

    #[test]
    fn a_label_moves_back_past_cards_labels_and_other_lines() {
        let line = [pos2(100.0, 0.0), pos2(100.0, 400.0)];
        let size = vec2(60.0, 22.0);
        assert_eq!(place_label(&line, size, &[], &[], &[], &[], 1.0), pos2(100.0, 385.0));
        let card = Rect::from_min_max(pos2(0.0, 300.0), pos2(200.0, 400.0));
        let at = place_label(&line, size, &[card], &[], &[], &[], 1.0);
        assert!(!card.intersects(Rect::from_center_size(at, size)) && at.y > 270.0, "{at:?}");
        let taken = Rect::from_center_size(pos2(100.0, 385.0), size);
        let at = place_label(&line, size, &[], &[taken], &[], &[], 1.0);
        assert!(!taken.intersects(Rect::from_center_size(at, size)), "{at:?}");
        let crossing = [pos2(0.0, 380.0), pos2(300.0, 380.0)];
        let at = place_label(&line, size, &[], &[], &[&crossing], &[], 1.0);
        assert!(!segment_meets(crossing[0], crossing[1], Rect::from_center_size(at, size)), "{at:?}");
        let head = Rect::from_points(&port_arrow(&line, 1.0).unwrap());
        let at = place_label(&line, size, &[], &[], &[], &[head], 1.0);
        assert!(!head.intersects(Rect::from_center_size(at, size)), "{at:?}");
    }

    #[test]
    fn an_arrowhead_points_into_its_port_and_stops_at_the_ring() {
        for (from, port, along) in [(pos2(0.0, 0.0), pos2(0.0, 100.0), vec2(0.0, 1.0)), (pos2(0.0, 0.0), pos2(100.0, 0.0), vec2(1.0, 0.0))] {
            for z in [0.25, 1.0, 2.0] {
                // the line's last point is repeated, as a rounded corner can leave it
                let [tip, a, b] = port_arrow(&[from, port, port], z).unwrap();
                let back = a + (b - a) * 0.5;
                assert!(((tip - back).normalized() - along).length() < 1e-3, "at {z}");
                assert!((port - tip).length() > port_radius(z), "outside the ring at {z}");
                assert!((tip - back).length() >= 6.0, "readable at {z}");
            }
        }
        assert!(port_arrow(&[pos2(1.0, 1.0)], 1.0).is_none());
    }

    #[test]
    fn every_edge_of_a_laid_out_workflow_ends_in_an_arrow_along_the_flow() {
        for (name, g) in laid_out() {
            let along = if g.settings.left_to_right { vec2(1.0, 0.0) } else { vec2(0.0, 1.0) };
            let drawn = plan_edges(&g, &mut Default::default(), Pos2::ZERO, 1.0, &|s| s.len() as f32 * 6.3 + 14.0);
            for (e, d) in g.edges.iter().zip(&drawn).filter(|(_, d)| !d.pts.is_empty()) {
                let [tip, a, b] = d.head.expect("an arrowhead");
                assert!(((tip - (a + (b - a) * 0.5)).normalized() - along).length() < 1e-3, "{name}: {e:?} at {tip:?}");
                // a dashed line may run beside a solid one, a few points off the port
                let port = g.in_port(e.to, e.to_port).unwrap();
                assert!((port - tip).length() < if d.dashed { 12.0 } else { 6.0 }, "{name}: {e:?} at {tip:?}, port {port:?}");
            }
        }
    }

    #[test]
    fn a_handoff_arrowhead_stands_where_its_line_goes_into_the_card() {
        let card = Rect::from_min_size(pos2(100.0, 100.0), vec2(200.0, 80.0));
        // from the side: the point on the edge it ends at
        assert_eq!(entry(pos2(0.0, 140.0), pos2(100.0, 140.0), card), pos2(100.0, 140.0));
        // from a card above, to the far side: it goes in at the top and runs behind the card to its end
        assert_eq!(entry(pos2(300.0, 40.0), pos2(100.0, 160.0), card), pos2(200.0, 100.0));
    }

    #[test]
    fn the_icon_gives_its_room_to_a_name_that_does_not_fit_beside_it() {
        let card = Rect::from_min_size(Pos2::ZERO, vec2(72.0, 24.0));
        assert_eq!(simple_mark(card, 30.0).0, Mark::Icon);
        let (mark, x) = simple_mark(card, 55.0);
        assert_eq!(mark, Mark::Stripe);
        assert!(card.right() - 4.0 - x >= 55.0, "the name now fits");
        assert_eq!(simple_mark(Rect::from_min_size(Pos2::ZERO, vec2(50.0, 14.0)), 55.0), (Mark::Bare, 4.0));
    }

    #[test]
    fn labels_of_laid_out_workflows_cover_no_card_no_label_and_no_arrowhead() {
        for src in [include_str!("../fixtures/literal_router.py"), include_str!("../fixtures/react_agent.py"), include_str!("../fixtures/map_reduce.py"), include_str!("../fixtures/workflow_object.py")] {
            for lr in [false, true] {
                let mut g = crate::importer::import_python(src, None).unwrap().graph;
                g.settings.left_to_right = lr;
                crate::layout::auto_layout(&mut g);
                let cards: Vec<Rect> = g.nodes.iter().map(|n| Rect::from_min_size(n.pos, n.kind.size())).collect();
                let drawn = plan_edges(&g, &mut Default::default(), Pos2::ZERO, 1.0, &|s| s.len() as f32 * 6.3 + 14.0);
                let heads: Vec<Rect> = drawn.iter().filter(|d| !d.back).filter_map(|d| d.head).map(|h| Rect::from_points(&h)).collect();
                let labels: Vec<(String, Rect)> = drawn.into_iter().filter_map(|d| d.label).collect();
                for (i, (name, r)) in labels.iter().enumerate() {
                    assert!(heads.iter().all(|h| !h.intersects(*r)), "{name} is on an arrowhead (lr {lr})");
                    assert!(cards.iter().all(|c| !c.intersects(*r)), "{name} is on a card (lr {lr})");
                    assert!(labels[..i].iter().all(|o| !o.1.intersects(*r)), "{name} is on a label (lr {lr})");
                }
            }
        }
    }
}
