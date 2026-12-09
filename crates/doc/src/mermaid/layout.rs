//! Laying a diagram out as graphic items.
//!
//! Flowcharts take a layered layout: each node goes in the layer one past the deepest node that
//! links to it (links that close a cycle are left out of that), a link across several layers
//! passes through a point in each, the nodes of each layer are ordered by where their
//! neighbours are (a few sweeps down and up), and each is placed over its neighbours where
//! there is room. Sequence diagrams are columns (participants) and rows (messages, notes).
//! Text is placed before it is shaped, at an estimated width per character, as charts do.

use super::sequence::{Arrow, Event, Sequence, Side};
use super::{Diagram, Direction, Flow, Head, NodeShape, ParseError, Stroke, parse};
use crate::graphic::{GraphicItem, PathSeg, TextAlign};
use crate::para::ShapeKind;
use crate::props::Rgb;

/// Text size, points.
const SIZE: f32 = 11.0;
/// Estimated width of a character, in text sizes.
const CHAR_W: f32 = 0.56;
/// Line height, in text sizes.
const LINE: f32 = 1.25;
/// Space inside a node around its text.
const PAD: f32 = 8.0;
/// Space between nodes in a layer, and between layers.
const GAP: f32 = 28.0;
const LAYER_GAP: f32 = 44.0;
/// Space around the whole drawing.
const MARGIN: f32 = 8.0;
/// Arrowhead length.
const HEAD: f32 = 7.0;

const NODE_FILL: Rgb = Rgb(0xE8, 0xF0, 0xFE);
const NODE_LINE: Rgb = Rgb(0x3B, 0x5B, 0xA5);
const TEXT: Rgb = Rgb(0x1F, 0x29, 0x37);
const LINK: Rgb = Rgb(0x4B, 0x55, 0x63);
const GROUP_FILL: Rgb = Rgb(0xF5, 0xF7, 0xFA);
const GROUP_LINE: Rgb = Rgb(0x9C, 0xA3, 0xAF);
const NOTE_FILL: Rgb = Rgb(0xFF, 0xF7, 0xD6);
const NOTE_LINE: Rgb = Rgb(0xC9, 0xA2, 0x27);
const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);
const ERROR_LINE: Rgb = Rgb(0xB4, 0x23, 0x18);

/// A diagram drawn: its items, the size they were made for, and the error its source has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagramDrawing {
    pub items: Vec<GraphicItem>,
    pub w: f32,
    pub h: f32,
    pub error: Option<ParseError>,
}

/// `source` drawn: the diagram, or a box saying why it can't be.
pub fn items(source: &str) -> DiagramDrawing {
    match parse(source) {
        Ok(Diagram::Flow(f)) => flow(&f),
        Ok(Diagram::Sequence(s)) => sequence(&s),
        Ok(Diagram::Unsupported(kind)) if kind.is_empty() => {
            message_box(&["Empty diagram", "Write Mermaid source, e.g. `flowchart TD` and `A --> B`."], None)
        }
        Ok(Diagram::Unsupported(kind)) => {
            message_box(&[&format!("`{kind}` diagrams are not supported"), "Supported: flowchart (graph) and sequenceDiagram."], None)
        }
        Err(e) => {
            let text = e.to_string();
            message_box(&["This diagram has an error", &text], Some(e))
        }
    }
}

fn text_w(s: &str) -> f32 {
    s.chars().count() as f32 * SIZE * CHAR_W
}

/// A label's lines and its size, points.
fn measure(label: &str) -> (Vec<String>, f32, f32) {
    let lines: Vec<String> = label.split('\n').map(str::to_string).collect();
    let w = lines.iter().map(|l| text_w(l)).fold(0.0, f32::max);
    let h = lines.len().max(1) as f32 * SIZE * LINE;
    (lines, w, h)
}

/// `label` as centred lines in `rect`.
fn text(out: &mut Vec<GraphicItem>, rect: [f32; 4], label: &str, bold: bool) {
    let (lines, _, h) = measure(label);
    let line_h = SIZE * LINE;
    let top = rect[1] + (rect[3] - h) / 2.0;
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        out.push(GraphicItem::Text {
            rect: [rect[0], top + i as f32 * line_h, rect[2], line_h],
            text: line.clone(),
            size: SIZE,
            color: TEXT,
            bold,
            align: TextAlign::Center,
            font: None,
        });
    }
}

fn shape(out: &mut Vec<GraphicItem>, rect: [f32; 4], kind: ShapeKind, fill: Option<Rgb>, stroke: Rgb, width: f32) {
    out.push(GraphicItem::Shape { rect, kind, fill, stroke: Some(stroke), stroke_width: width });
}

fn path(out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>, fill: Option<Rgb>, stroke: Option<Rgb>, width: f32) {
    out.push(GraphicItem::Path { segs, fill, stroke, stroke_width: width });
}

fn polygon(pts: &[(f32, f32)]) -> Vec<PathSeg> {
    let mut segs = Vec::with_capacity(pts.len() + 1);
    for (i, (x, y)) in pts.iter().enumerate() {
        segs.push(if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) });
    }
    segs.push(PathSeg::Close);
    segs
}

/// A box with lines of text: an unsupported diagram, or one with an error.
fn message_box(lines: &[&str], error: Option<ParseError>) -> DiagramDrawing {
    let w = lines.iter().map(|l| text_w(l)).fold(160.0, f32::max) + 2.0 * PAD;
    let h = lines.len() as f32 * SIZE * LINE + 2.0 * PAD;
    let mut items = Vec::new();
    let stroke = if error.is_some() { ERROR_LINE } else { GROUP_LINE };
    shape(&mut items, [0.0, 0.0, w, h], ShapeKind::Rectangle, Some(GROUP_FILL), stroke, 1.0);
    text(&mut items, [0.0, PAD, w, h - 2.0 * PAD], &lines.join("\n"), false);
    DiagramDrawing { items, w, h, error }
}

/// A node's size by its label and outline.
fn node_size(label: &str, shape: NodeShape) -> (f32, f32) {
    let (_, tw, th) = measure(label);
    let (w, h) = (tw + 2.0 * PAD + 8.0, th + 2.0 * PAD);
    let (w, h) = match shape {
        NodeShape::Diamond => (w * 1.5 + 8.0, h * 1.6),
        NodeShape::Circle => {
            let d = w.max(h) + 4.0;
            (d, d)
        }
        NodeShape::Hexagon | NodeShape::Slanted | NodeShape::Flag => (w + 24.0, h),
        NodeShape::Cylinder => (w, h + 12.0),
        NodeShape::Stadium => (w + h * 0.5, h),
        NodeShape::Subroutine => (w + 16.0, h),
        NodeShape::Rect | NodeShape::Round => (w, h),
    };
    (w.max(48.0), h.max(32.0))
}

/// One vertex of the layered graph: a node, or a point a long link passes through.
struct Vertex {
    /// The node's index; `None` for a point.
    node: Option<usize>,
    /// Size across the layer and along the flow.
    across: f32,
    along: f32,
    layer: usize,
    /// Centre across the layer.
    x: f32,
}

/// The layer of each node: one past the deepest node that links to it, leaving out the links
/// that close a cycle.
fn layers(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    // Links found going back to a node still being visited close a cycle.
    let mut out_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in edges {
        if a != b
            && let Some(v) = out_of.get_mut(a)
        {
            v.push(b);
        }
    }
    let mut state = vec![0u8; n];
    let mut forward: Vec<Vec<usize>> = vec![Vec::new(); n];
    for root in 0..n {
        if state.get(root).copied() != Some(0) {
            continue;
        }
        // Each frame: the node and how many of its links are done.
        let mut stack = vec![(root, 0usize)];
        if let Some(s) = state.get_mut(root) {
            *s = 1;
        }
        while let Some((v, i)) = stack.pop() {
            let next = out_of.get(v).and_then(|o| o.get(i)).copied();
            match next {
                Some(w) => {
                    stack.push((v, i + 1));
                    match state.get(w).copied() {
                        Some(0) => {
                            if let Some(f) = forward.get_mut(v) {
                                f.push(w);
                            }
                            if let Some(s) = state.get_mut(w) {
                                *s = 1;
                            }
                            stack.push((w, 0));
                        }
                        Some(2) => {
                            if let Some(f) = forward.get_mut(v) {
                                f.push(w);
                            }
                        }
                        _ => {}
                    }
                }
                None => {
                    if let Some(s) = state.get_mut(v) {
                        *s = 2;
                    }
                }
            }
        }
    }
    // Longest path, in an order where each node comes after every node linking to it.
    let mut into = vec![0usize; n];
    for f in &forward {
        for &w in f {
            if let Some(c) = into.get_mut(w) {
                *c += 1;
            }
        }
    }
    let mut ready: Vec<usize> = (0..n).filter(|v| into.get(*v) == Some(&0)).rev().collect();
    let mut layer = vec![0usize; n];
    while let Some(v) = ready.pop() {
        let lv = layer.get(v).copied().unwrap_or(0);
        for &w in forward.get(v).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(l) = layer.get_mut(w) {
                *l = (*l).max(lv + 1);
            }
            if let Some(c) = into.get_mut(w) {
                *c = c.saturating_sub(1);
                if *c == 0 {
                    ready.push(w);
                }
            }
        }
    }
    layer
}

/// Where the line from `c` towards `toward` leaves a `w` × `h` box centred on `c`.
fn clip_to_box(c: (f32, f32), w: f32, h: f32, toward: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (toward.0 - c.0, toward.1 - c.1);
    if dx.abs() < 1e-3 && dy.abs() < 1e-3 {
        return c;
    }
    let tx = if dx.abs() > 1e-3 { (w / 2.0) / dx.abs() } else { f32::INFINITY };
    let ty = if dy.abs() > 1e-3 { (h / 2.0) / dy.abs() } else { f32::INFINITY };
    let t = tx.min(ty).min(1.0);
    (c.0 + dx * t, c.1 + dy * t)
}

fn flow(f: &Flow) -> DiagramDrawing {
    let horizontal = matches!(f.direction, Direction::Right | Direction::Left);
    let n = f.nodes.len();
    let pairs: Vec<(usize, usize)> = f.edges.iter().map(|e| (e.from, e.to)).collect();
    let layer = layers(n, &pairs);
    // Vertices: the nodes, then the points of long links.
    let mut verts: Vec<Vertex> = f
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let (w, h) = node_size(&node.label, node.shape);
            let (across, along) = if horizontal { (h, w) } else { (w, h) };
            Vertex { node: Some(i), across, along, layer: layer.get(i).copied().unwrap_or(0), x: 0.0 }
        })
        .collect();
    // Each link's chain of vertices, from its start to its end; a link drawn backwards (up the
    // layers) gets its points too.
    let mut chains: Vec<Vec<usize>> = Vec::with_capacity(f.edges.len());
    for e in &f.edges {
        let (la, lb) = (layer.get(e.from).copied().unwrap_or(0), layer.get(e.to).copied().unwrap_or(0));
        let mut chain = vec![e.from];
        let (lo, hi) = (la.min(lb), la.max(lb));
        let mids: Vec<usize> = (lo + 1..hi).collect();
        let ordered: Vec<usize> = if la <= lb { mids } else { mids.into_iter().rev().collect() };
        for l in ordered {
            // A label rides on the middle point of its link.
            verts.push(Vertex { node: None, across: 8.0, along: 0.0, layer: l, x: 0.0 });
            chain.push(verts.len() - 1);
        }
        chain.push(e.to);
        chains.push(chain);
    }
    let depth = verts.iter().map(|v| v.layer).max().unwrap_or(0) + 1;
    // Each layer's vertices, in order.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth];
    for (i, v) in verts.iter().enumerate() {
        if let Some(r) = rows.get_mut(v.layer) {
            r.push(i);
        }
    }
    // Neighbours one layer up and down, by the chains.
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for chain in &chains {
        for pair in chain.windows(2) {
            let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else { continue };
            let (la, lb) = (verts.get(a).map_or(0, |v| v.layer), verts.get(b).map_or(0, |v| v.layer));
            let (top, bottom) = if la < lb { (a, b) } else { (b, a) };
            if la != lb {
                if let Some(d) = down.get_mut(top) {
                    d.push(bottom);
                }
                if let Some(u) = up.get_mut(bottom) {
                    u.push(top);
                }
            }
        }
    }
    // Order within layers: by the mean place of the neighbours, sweeping down then up.
    let mut place: Vec<f32> = vec![0.0; verts.len()];
    let set_places = |rows: &Vec<Vec<usize>>, place: &mut Vec<f32>| {
        for r in rows {
            for (k, &v) in r.iter().enumerate() {
                if let Some(p) = place.get_mut(v) {
                    *p = k as f32;
                }
            }
        }
    };
    set_places(&rows, &mut place);
    for sweep in 0..8 {
        let downward = sweep % 2 == 0;
        let order: Vec<usize> = if downward { (1..depth).collect() } else { (0..depth.saturating_sub(1)).rev().collect() };
        for l in order {
            let Some(row) = rows.get_mut(l) else { continue };
            let nbrs = if downward { &up } else { &down };
            let mut keyed: Vec<(f32, f32, usize)> = row
                .iter()
                .map(|&v| {
                    let ns = nbrs.get(v).map(Vec::as_slice).unwrap_or(&[]);
                    let own = place.get(v).copied().unwrap_or(0.0);
                    let mean =
                        if ns.is_empty() { own } else { ns.iter().map(|u| place.get(*u).copied().unwrap_or(0.0)).sum::<f32>() / ns.len() as f32 };
                    (mean, own, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            *row = keyed.into_iter().map(|(_, _, v)| v).collect();
            for (k, &v) in row.iter().enumerate() {
                if let Some(p) = place.get_mut(v) {
                    *p = k as f32;
                }
            }
        }
    }
    // Across the layer: packed in order, then each moved towards its neighbours where it may.
    for r in &rows {
        let mut x = 0.0;
        for &v in r {
            if let Some(vx) = verts.get_mut(v) {
                vx.x = x + vx.across / 2.0;
                x += vx.across + GAP;
            }
        }
    }
    for pass in 0..4 {
        let downward = pass % 2 == 0;
        let order: Vec<usize> = if downward { (1..depth).collect() } else { (0..depth.saturating_sub(1)).rev().collect() };
        for l in order {
            let Some(row) = rows.get(l) else { continue };
            let nbrs = if downward { &up } else { &down };
            let want: Vec<f32> = row
                .iter()
                .map(|&v| {
                    let ns = nbrs.get(v).map(Vec::as_slice).unwrap_or(&[]);
                    let own = verts.get(v).map_or(0.0, |x| x.x);
                    if ns.is_empty() { own } else { ns.iter().map(|u| verts.get(*u).map_or(0.0, |x| x.x)).sum::<f32>() / ns.len() as f32 }
                })
                .collect();
            // Left to right: each at least a gap after the one before.
            let mut min_x = f32::NEG_INFINITY;
            for (k, &v) in row.iter().enumerate() {
                if let Some(vx) = verts.get_mut(v) {
                    let w = want.get(k).copied().unwrap_or(vx.x);
                    vx.x = w.max(min_x + vx.across / 2.0);
                    min_x = vx.x + vx.across / 2.0 + GAP;
                }
            }
        }
    }
    // Along the flow: each layer as deep as its deepest node.
    let mut layer_top = Vec::with_capacity(depth);
    let mut y = 0.0;
    for r in &rows {
        let along = r.iter().filter_map(|v| verts.get(*v)).map(|v| v.along).fold(0.0, f32::max);
        layer_top.push((y, along));
        y += along + LAYER_GAP;
    }
    let centre_along = |v: &Vertex| layer_top.get(v.layer).map_or(0.0, |(t, a)| t + a / 2.0);
    // Make the across positions start at 0.
    let min_x = verts.iter().map(|v| v.x - v.across / 2.0).fold(f32::INFINITY, f32::min);
    let min_x = if min_x.is_finite() { min_x } else { 0.0 };
    let total_across = verts.iter().map(|v| v.x + v.across / 2.0 - min_x).fold(0.0, f32::max);
    let total_along = (y - LAYER_GAP).max(0.0);
    // Page coordinates: centre of each vertex, and its width and height.
    let point = |v: &Vertex| -> (f32, f32) {
        let a = v.x - min_x;
        let b = centre_along(v);
        let (a, b) = match f.direction {
            Direction::Down => (a, b),
            Direction::Up => (a, total_along - b),
            Direction::Right => (b, a),
            Direction::Left => (total_along - b, a),
        };
        (a + MARGIN, b + MARGIN + 6.0)
    };
    let size = |v: &Vertex| if horizontal { (v.along, v.across) } else { (v.across, v.along) };
    let (w, h) = if horizontal { (total_along, total_across) } else { (total_across, total_along) };
    let (w, h) = (w + 2.0 * MARGIN, h + 2.0 * MARGIN + 12.0);
    let mut items = Vec::new();
    // Subgraphs behind, outer first: a box around their nodes, its title at the top.
    let mut groups: Vec<&super::Subgraph> = f.subgraphs.iter().collect();
    groups.sort_by_key(|g| g.depth);
    let mut group_boxes = Vec::new();
    for g in &groups {
        let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for &n in &g.nodes {
            if let Some(v) = verts.get(n) {
                let ((cx, cy), (vw, vh)) = (point(v), size(v));
                b = [b[0].min(cx - vw / 2.0), b[1].min(cy - vh / 2.0), b[2].max(cx + vw / 2.0), b[3].max(cy + vh / 2.0)];
            }
        }
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let inset = 10.0 - 3.0 * g.depth.min(3) as f32;
        let title_h = if g.title.is_empty() { 0.0 } else { SIZE * LINE + 2.0 };
        let rect = [b[0] - inset, b[1] - inset - title_h, b[2] - b[0] + 2.0 * inset, b[3] - b[1] + 2.0 * inset + title_h];
        group_boxes.push((rect, g.title.clone()));
    }
    let (mut gw, mut gh) = (w, h);
    for (rect, title) in &group_boxes {
        shape(&mut items, *rect, ShapeKind::Rectangle, Some(GROUP_FILL), GROUP_LINE, 1.0);
        text(&mut items, [rect[0], rect[1] + 2.0, rect[2], SIZE * LINE], title, true);
        gw = gw.max(rect[0] + rect[2] + MARGIN);
        gh = gh.max(rect[1] + rect[3] + MARGIN);
    }
    // Links, then nodes over their ends.
    for (e, chain) in f.edges.iter().zip(&chains) {
        let pts: Vec<(f32, f32)> = chain.iter().filter_map(|v| verts.get(*v)).map(&point).collect();
        let (Some(first), Some(last)) = (chain.first().and_then(|v| verts.get(*v)), chain.last().and_then(|v| verts.get(*v))) else { continue };
        let mut pts = pts;
        let n_pts = pts.len();
        if e.from == e.to {
            // A link to itself: a loop out of the node's side.
            let (c, (vw, vh)) = (point(first), size(first));
            let (x, y) = (c.0 + vw / 2.0, c.1);
            pts = vec![(x, y - vh / 4.0), (x + 18.0, y - vh / 4.0), (x + 18.0, y + vh / 4.0), (x, y + vh / 4.0)];
        } else if n_pts >= 2 {
            let (s, sw) = (point(first), size(first));
            let (t, tw) = (point(last), size(last));
            if let (Some(next), Some(prev)) = (pts.get(1).copied(), pts.get(n_pts - 2).copied()) {
                if let Some(p) = pts.first_mut() {
                    *p = clip_to_box(s, sw.0, sw.1, next);
                }
                if let Some(p) = pts.last_mut() {
                    *p = clip_to_box(t, tw.0, tw.1, prev);
                }
            }
        }
        draw_link(&mut items, &pts, e.stroke, e.head, e.tail);
        if !e.label.is_empty() && pts.len() >= 2 {
            let mid = pts.len() / 2;
            let (a, b) = (pts.get(mid - 1).copied().unwrap_or((0.0, 0.0)), pts.get(mid).copied().unwrap_or((0.0, 0.0)));
            let c = if pts.len() % 2 == 1 { b } else { ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0) };
            let (_, lw, lh) = measure(&e.label);
            let rect = [c.0 - lw / 2.0 - 3.0, c.1 - lh / 2.0 - 1.0, lw + 6.0, lh + 2.0];
            out_rect(&mut items, rect);
            text(&mut items, rect, &e.label, false);
        }
    }
    for v in &verts {
        let Some(node) = v.node.and_then(|i| f.nodes.get(i)) else { continue };
        let ((cx, cy), (vw, vh)) = (point(v), size(v));
        draw_node(&mut items, [cx - vw / 2.0, cy - vh / 2.0, vw, vh], node.shape);
        text(&mut items, [cx - vw / 2.0, cy - vh / 2.0, vw, vh], &node.label, false);
    }
    DiagramDrawing { items, w: gw.max(1.0), h: gh.max(1.0), error: None }
}

/// The white patch under a link's label.
fn out_rect(out: &mut Vec<GraphicItem>, rect: [f32; 4]) {
    out.push(GraphicItem::Shape { rect, kind: ShapeKind::Rectangle, fill: Some(WHITE), stroke: None, stroke_width: 0.0 });
}

fn draw_node(out: &mut Vec<GraphicItem>, r: [f32; 4], s: NodeShape) {
    let [x, y, w, h] = r;
    let fill = Some(NODE_FILL);
    match s {
        NodeShape::Rect => shape(out, r, ShapeKind::Rectangle, fill, NODE_LINE, 1.0),
        NodeShape::Round => shape(out, r, ShapeKind::RoundedRectangle, fill, NODE_LINE, 1.0),
        NodeShape::Circle => shape(out, r, ShapeKind::Ellipse, fill, NODE_LINE, 1.0),
        NodeShape::Diamond => shape(out, r, ShapeKind::Diamond, fill, NODE_LINE, 1.0),
        NodeShape::Stadium => {
            // Half circles at each end, as cubic curves.
            let rad = h / 2.0;
            let k = 0.5523 * rad;
            let segs = vec![
                PathSeg::Move(x + rad, y),
                PathSeg::Line(x + w - rad, y),
                PathSeg::Cubic(x + w - rad + k, y, x + w, y + rad - k, x + w, y + rad),
                PathSeg::Cubic(x + w, y + rad + k, x + w - rad + k, y + h, x + w - rad, y + h),
                PathSeg::Line(x + rad, y + h),
                PathSeg::Cubic(x + rad - k, y + h, x, y + rad + k, x, y + rad),
                PathSeg::Cubic(x, y + rad - k, x + rad - k, y, x + rad, y),
                PathSeg::Close,
            ];
            path(out, segs, fill, Some(NODE_LINE), 1.0);
        }
        NodeShape::Subroutine => {
            shape(out, r, ShapeKind::Rectangle, fill, NODE_LINE, 1.0);
            for dx in [8.0, w - 8.0] {
                path(out, vec![PathSeg::Move(x + dx, y), PathSeg::Line(x + dx, y + h)], None, Some(NODE_LINE), 1.0);
            }
        }
        NodeShape::Cylinder => {
            let ry = 6.0;
            let k = 0.5523;
            let rx = w / 2.0;
            let top = |yy: f32, flip: f32| {
                vec![
                    PathSeg::Cubic(x, yy - flip * ry * k, x + rx - rx * k, yy - flip * ry, x + rx, yy - flip * ry),
                    PathSeg::Cubic(x + rx + rx * k, yy - flip * ry, x + w, yy - flip * ry * k, x + w, yy),
                ]
            };
            let mut body = vec![PathSeg::Move(x, y + ry)];
            body.extend(top(y + ry, 1.0));
            body.push(PathSeg::Line(x + w, y + h - ry));
            body.push(PathSeg::Cubic(x + w, y + h - ry + ry * k, x + rx + rx * k, y + h, x + rx, y + h));
            body.push(PathSeg::Cubic(x + rx - rx * k, y + h, x, y + h - ry + ry * k, x, y + h - ry));
            body.push(PathSeg::Close);
            path(out, body, fill, Some(NODE_LINE), 1.0);
            // The near rim of the top.
            let mut rim = vec![PathSeg::Move(x, y + ry)];
            rim.extend(top(y + ry, -1.0));
            path(out, rim, None, Some(NODE_LINE), 1.0);
        }
        NodeShape::Hexagon => path(
            out,
            polygon(&[(x + 12.0, y), (x + w - 12.0, y), (x + w, y + h / 2.0), (x + w - 12.0, y + h), (x + 12.0, y + h), (x, y + h / 2.0)]),
            fill,
            Some(NODE_LINE),
            1.0,
        ),
        NodeShape::Slanted => path(out, polygon(&[(x + 12.0, y), (x + w, y), (x + w - 12.0, y + h), (x, y + h)]), fill, Some(NODE_LINE), 1.0),
        NodeShape::Flag => path(out, polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x + 12.0, y + h / 2.0)]), fill, Some(NODE_LINE), 1.0),
    }
}

/// A line through `pts`, dotted as short dashes, with its heads.
fn draw_link(out: &mut Vec<GraphicItem>, pts: &[(f32, f32)], stroke: Stroke, head: Head, tail: Head) {
    let width = if stroke == Stroke::Thick { 2.5 } else { 1.2 };
    if pts.len() < 2 {
        return;
    }
    // Shortened under a head, so the line doesn't poke through its point.
    let mut line: Vec<(f32, f32)> = pts.to_vec();
    let n = line.len();
    if head == Head::Arrow
        && let (Some(&a), Some(&b)) = (line.get(n - 2), line.get(n - 1))
    {
        if let Some(p) = line.last_mut() {
            *p = toward(b, a, HEAD * 0.8);
        }
    }
    if tail == Head::Arrow
        && let (Some(&a), Some(&b)) = (line.get(1), line.first())
    {
        if let Some(p) = line.first_mut() {
            *p = toward(b, a, HEAD * 0.8);
        }
    }
    if stroke == Stroke::Dotted {
        path(out, dashes(&line, 3.0, 3.0), None, Some(LINK), width);
    } else {
        let mut segs = vec![];
        for (i, (x, y)) in line.iter().enumerate() {
            segs.push(if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) });
        }
        path(out, segs, None, Some(LINK), width);
    }
    if let (Some(&a), Some(&b)) = (pts.get(pts.len() - 2), pts.last()) {
        end_mark(out, a, b, head, width);
    }
    if let (Some(&a), Some(&b)) = (pts.get(1), pts.first()) {
        end_mark(out, a, b, tail, width);
    }
}

/// `p` moved `d` points towards `q`.
fn toward(p: (f32, f32), q: (f32, f32), d: f32) -> (f32, f32) {
    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 { p } else { (p.0 + dx / len * d.min(len), p.1 + dy / len * d.min(len)) }
}

/// The mark at `b` of a line from `a`.
fn end_mark(out: &mut Vec<GraphicItem>, a: (f32, f32), b: (f32, f32), head: Head, width: f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 {
        return;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (px, py) = (-uy, ux);
    match head {
        Head::None => {}
        Head::Arrow => {
            let base = (b.0 - ux * HEAD, b.1 - uy * HEAD);
            let half = HEAD * 0.5;
            path(out, polygon(&[b, (base.0 + px * half, base.1 + py * half), (base.0 - px * half, base.1 - py * half)]), Some(LINK), Some(LINK), 0.5);
        }
        Head::Cross => {
            let c = (b.0 - ux * 4.0, b.1 - uy * 4.0);
            let d = 3.5;
            for (sx, sy) in [(1.0, 1.0), (1.0, -1.0)] {
                let (ox, oy) = ((ux * sx + px * sy) * d, (uy * sx + py * sy) * d);
                path(out, vec![PathSeg::Move(c.0 - ox, c.1 - oy), PathSeg::Line(c.0 + ox, c.1 + oy)], None, Some(LINK), width);
            }
        }
        Head::Circle => {
            let c = (b.0 - ux * 4.0, b.1 - uy * 4.0);
            shape(out, [c.0 - 4.0, c.1 - 4.0, 8.0, 8.0], ShapeKind::Ellipse, Some(WHITE), LINK, width);
        }
    }
}

/// A polyline as dashes `on` long with `off` between.
fn dashes(pts: &[(f32, f32)], on: f32, off: f32) -> Vec<PathSeg> {
    let mut segs = Vec::new();
    let mut drawing = true;
    let mut left = on;
    for pair in pts.windows(2) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else { continue };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 || !len.is_finite() {
            continue;
        }
        let mut t = 0.0;
        // At most a few thousand dashes per segment.
        let step_min = len / 4000.0;
        while t < len {
            let step = left.min(len - t).max(step_min);
            let p0 = (a.0 + dx * t / len, a.1 + dy * t / len);
            let p1 = (a.0 + dx * (t + step) / len, a.1 + dy * (t + step) / len);
            if drawing {
                segs.push(PathSeg::Move(p0.0, p0.1));
                segs.push(PathSeg::Line(p1.0, p1.1));
            }
            t += step;
            left -= step;
            if left <= 1e-3 {
                drawing = !drawing;
                left = if drawing { on } else { off };
            }
        }
    }
    segs
}

/// Column spacing and rows of a sequence diagram.
fn sequence(s: &Sequence) -> DiagramDrawing {
    let n = s.participants.len();
    if n == 0 {
        return message_box(&["Empty sequence diagram", "Add a message, e.g. `Alice->>Bob: Hello`."], None);
    }
    let head_h = SIZE * LINE * 2.0 + 2.0 * PAD;
    let widths: Vec<f32> = s.participants.iter().map(|p| measure(&p.name).1 + 2.0 * PAD + 8.0).map(|w| w.max(72.0)).collect();
    // The gap after each column: room for the messages between neighbours.
    let mut gaps: Vec<f32> = vec![48.0; n];
    let number_w = if s.autonumber { text_w("99. ") } else { 0.0 };
    for e in &s.events {
        match e {
            Event::Message { from, to, text, .. } => {
                let (a, b) = ((*from).min(*to), (*from).max(*to));
                let need = measure(text).1 + number_w + 24.0;
                if a == b {
                    if let Some(g) = gaps.get_mut(a) {
                        *g = g.max(need + 30.0);
                    }
                } else {
                    let span = (b - a) as f32;
                    for k in a..b {
                        if let Some(g) = gaps.get_mut(k) {
                            *g = g.max(need / span);
                        }
                    }
                }
            }
            Event::Note { side: Side::Right, a, text, .. } => {
                if let Some(g) = gaps.get_mut(*a) {
                    *g = g.max(measure(text).1 + 2.0 * PAD + 16.0);
                }
            }
            Event::Note { side: Side::Left, a, text, .. } if *a > 0 => {
                if let Some(g) = gaps.get_mut(a - 1) {
                    *g = g.max(measure(text).1 + 2.0 * PAD + 16.0);
                }
            }
            _ => {}
        }
    }
    // Column centres.
    let mut centres = Vec::with_capacity(n);
    let mut x = MARGIN + 60.0;
    for k in 0..n {
        let w = widths.get(k).copied().unwrap_or(72.0);
        let prev = if k == 0 { 0.0 } else { widths.get(k - 1).copied().unwrap_or(72.0) / 2.0 + gaps.get(k - 1).copied().unwrap_or(48.0) };
        x += prev + if k == 0 { 0.0 } else { w / 2.0 };
        centres.push(x);
    }
    let cx = |i: usize| centres.get(i).copied().unwrap_or(0.0);
    let mut items = Vec::new();
    let mut body = Vec::new();
    let mut y = MARGIN + head_h + 16.0;
    let mut number = 0usize;
    // Open boxes: kind and text, top, leftmost and rightmost column touched.
    let mut open: Vec<(String, String, f32, usize, usize, Vec<(f32, String)>)> = Vec::new();
    let touch = |open: &mut Vec<(String, String, f32, usize, usize, Vec<(f32, String)>)>, a: usize, b: usize| {
        for o in open.iter_mut() {
            o.3 = o.3.min(a);
            o.4 = o.4.max(b);
        }
    };
    for e in &s.events {
        match e {
            Event::Message { from, to, text: t, dashed, arrow } => {
                let label = if s.autonumber {
                    number += 1;
                    format!("{number}. {t}")
                } else {
                    t.clone()
                };
                let (_, _, lh) = measure(&label);
                y += lh;
                let (x1, x2) = (cx(*from), cx(*to));
                touch(&mut open, (*from).min(*to), (*from).max(*to));
                let pts: Vec<(f32, f32)> = if from == to {
                    let r = vec![(x1, y), (x1 + 36.0, y), (x1 + 36.0, y + 18.0), (x1 + 2.0, y + 18.0)];
                    text(&mut body, [x1 + 4.0, y - lh - 2.0, measure(&label).1 + 8.0, lh], &label, false);
                    r
                } else {
                    text(&mut body, [x1.min(x2), y - lh - 2.0, (x2 - x1).abs(), lh], &label, false);
                    vec![(x1, y), (x2, y)]
                };
                let stroke = if *dashed { Stroke::Dotted } else { Stroke::Solid };
                let head = match arrow {
                    Arrow::Filled => Head::Arrow,
                    Arrow::None => Head::None,
                    Arrow::Cross => Head::Cross,
                    Arrow::Open => Head::Arrow,
                };
                draw_link(&mut body, &pts, stroke, head, Head::None);
                y += if from == to { 30.0 } else { 14.0 };
            }
            Event::Note { side, a, b, text: t } => {
                let (_, tw, th) = measure(t);
                let w = tw + 2.0 * PAD;
                let h = th + 2.0 * PAD;
                let (l, r) = ((*a).min(*b), (*a).max(*b));
                let x = match side {
                    Side::Left => cx(l) - 12.0 - w,
                    Side::Right => cx(r) + 12.0,
                    Side::Over if l == r => cx(l) - w / 2.0,
                    Side::Over => cx(l) - 16.0,
                };
                let w = if *side == Side::Over && l != r { (cx(r) - cx(l) + 32.0).max(w) } else { w };
                touch(&mut open, l, r);
                y += 6.0;
                shape(&mut body, [x, y, w, h], ShapeKind::Rectangle, Some(NOTE_FILL), NOTE_LINE, 1.0);
                text(&mut body, [x, y, w, h], t, false);
                y += h + 10.0;
            }
            Event::Open { kind, text: t } => {
                y += 8.0;
                open.push((kind.clone(), t.clone(), y, usize::MAX, 0, Vec::new()));
                y += SIZE * LINE + 8.0;
            }
            Event::Part { text: t } => {
                y += 6.0;
                if let Some(o) = open.last_mut() {
                    o.5.push((y, t.clone()));
                }
                y += SIZE * LINE + 6.0;
            }
            Event::Close => {
                y += 8.0;
                if let Some((kind, t, top, l, r, parts)) = open.pop() {
                    let (l, r) = if l == usize::MAX { (0, 0) } else { (l, r) };
                    let x0 = cx(l) - widths.get(l).copied().unwrap_or(72.0) / 2.0 - 8.0;
                    let x1 = cx(r) + widths.get(r).copied().unwrap_or(72.0) / 2.0 + 8.0;
                    // The box behind what it holds.
                    let rect = [x0, top, x1 - x0, y - top];
                    let fill = if kind == "rect" { Some(GROUP_FILL) } else { None };
                    items.push(GraphicItem::Shape { rect, kind: ShapeKind::Rectangle, fill, stroke: Some(GROUP_LINE), stroke_width: 1.0 });
                    if kind != "rect" {
                        let tab = text_w(&kind) + 12.0;
                        path(
                            &mut items,
                            polygon(&[
                                (x0, top),
                                (x0 + tab, top),
                                (x0 + tab, top + SIZE * LINE - 4.0),
                                (x0 + tab - 6.0, top + SIZE * LINE + 2.0),
                                (x0, top + SIZE * LINE + 2.0),
                            ]),
                            Some(WHITE),
                            Some(GROUP_LINE),
                            1.0,
                        );
                        text(&mut items, [x0, top, tab, SIZE * LINE + 2.0], &kind, true);
                        if !t.is_empty() {
                            text(&mut items, [x0 + tab, top, x1 - x0 - tab, SIZE * LINE + 2.0], &format!("[{t}]"), false);
                        }
                    }
                    for (py, pt) in parts {
                        path(&mut items, dashes(&[(x0, py), (x1, py)], 4.0, 3.0), None, Some(GROUP_LINE), 1.0);
                        if !pt.is_empty() {
                            text(&mut items, [x0, py + 1.0, x1 - x0, SIZE * LINE], &format!("[{pt}]"), false);
                        }
                    }
                    // An outer box holds everything this one held.
                    touch(&mut open, l, r);
                }
                y += 4.0;
            }
        }
    }
    y += 16.0;
    // Lifelines, then the participants at the top and the bottom.
    for (k, p) in s.participants.iter().enumerate() {
        let x = cx(k);
        path(&mut items, dashes(&[(x, MARGIN + head_h), (x, y)], 3.0, 3.0), None, Some(GROUP_LINE), 1.0);
        let w = widths.get(k).copied().unwrap_or(72.0);
        for top in [MARGIN, y] {
            let r = [x - w / 2.0, top, w, head_h];
            if p.actor {
                // A figure over the name.
                let (hx, hy) = (x, top + 7.0);
                shape(&mut items, [hx - 5.0, hy - 5.0, 10.0, 10.0], ShapeKind::Ellipse, Some(WHITE), NODE_LINE, 1.0);
                path(
                    &mut items,
                    vec![
                        PathSeg::Move(hx, hy + 5.0),
                        PathSeg::Line(hx, hy + 15.0),
                        PathSeg::Move(hx - 8.0, hy + 9.0),
                        PathSeg::Line(hx + 8.0, hy + 9.0),
                        PathSeg::Move(hx, hy + 15.0),
                        PathSeg::Line(hx - 6.0, hy + 23.0),
                        PathSeg::Move(hx, hy + 15.0),
                        PathSeg::Line(hx + 6.0, hy + 23.0),
                    ],
                    None,
                    Some(NODE_LINE),
                    1.0,
                );
                text(&mut items, [r[0], top + 26.0, w, head_h - 26.0], &p.name, false);
            } else {
                shape(&mut items, r, ShapeKind::Rectangle, Some(NODE_FILL), NODE_LINE, 1.0);
                text(&mut items, r, &p.name, false);
            }
        }
    }
    items.extend(body);
    let right =
        centres.last().copied().unwrap_or(0.0) + widths.last().copied().unwrap_or(72.0) / 2.0 + gaps.last().copied().unwrap_or(48.0).max(60.0);
    let w = right + MARGIN;
    let h = y + head_h + MARGIN;
    // Anything drawn left of the first column (a note on its left).
    let min_x = items.iter().filter_map(|i| match i {
        GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } => Some(rect[0]),
        _ => None,
    });
    let shift = (MARGIN - min_x.fold(f32::INFINITY, f32::min)).max(0.0);
    if shift > 0.0 && shift.is_finite() {
        for it in &mut items {
            shift_item(it, shift);
        }
    }
    DiagramDrawing { items, w: w + shift, h, error: None }
}

fn shift_item(it: &mut GraphicItem, dx: f32) {
    match it {
        GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } | GraphicItem::Image { rect, .. } => rect[0] += dx,
        GraphicItem::Path { segs, .. } => {
            for s in segs {
                match s {
                    PathSeg::Move(x, _) | PathSeg::Line(x, _) => *x += dx,
                    PathSeg::Cubic(a, _, b, _, c, _) => {
                        *a += dx;
                        *b += dx;
                        *c += dx;
                    }
                    PathSeg::Close => {}
                }
            }
        }
    }
}
