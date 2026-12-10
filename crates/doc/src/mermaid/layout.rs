//! Laying a diagram out as graphic items.
//!
//! Flowcharts take a layered layout: each node goes in the layer one past the deepest node that
//! links to it (links that close a cycle are left out of that), a link across several layers
//! passes through a point in each, the nodes of each layer are ordered by where their
//! neighbours are (a few sweeps down and up), and each is placed over its neighbours where
//! there is room. Sequence diagrams are columns (participants) and rows (messages, notes).
//! Text is placed before it is shaped, at an estimated width per character, as charts do.

use super::sequence::{Arrow, Event, Sequence, Side};
use super::{Diagram, Direction, Flow, Head, Node, NodeShape, ParseError, Stroke, parse};
use crate::graphic::{GraphicItem, PathSeg, TextAlign};
use crate::para::ShapeKind;
use crate::props::Rgb;

/// Text size, points.
pub(super) const SIZE: f32 = 11.0;
/// Estimated width of a character, in text sizes.
const CHAR_W: f32 = 0.56;
/// Line height, in text sizes.
pub(super) const LINE: f32 = 1.25;
/// Space inside a node around its text.
pub(super) const PAD: f32 = 8.0;
/// Space between nodes in a layer, and between layers.
const GAP: f32 = 28.0;
const LAYER_GAP: f32 = 44.0;
/// Space around the whole drawing.
pub(super) const MARGIN: f32 = 8.0;
/// Arrowhead length.
const HEAD: f32 = 7.0;
/// A hollow triangle's and a diamond's length (UML relation ends).
const TRIANGLE: f32 = 11.0;
const DIAMOND: f32 = 14.0;
/// Most points long links pass through, all together: past it a link is drawn straight.
const MAX_POINTS: usize = 4_000;
/// Most dashes in one dashed line: a longer line has longer dashes.
const MAX_DASHES: f32 = 200.0;

const NODE_FILL: Rgb = Rgb(0xE8, 0xF0, 0xFE);
const NODE_LINE: Rgb = Rgb(0x3B, 0x5B, 0xA5);
pub(super) const TEXT: Rgb = Rgb(0x1F, 0x29, 0x37);
pub(super) const LINK: Rgb = Rgb(0x4B, 0x55, 0x63);
pub(super) const GROUP_FILL: Rgb = Rgb(0xF5, 0xF7, 0xFA);
pub(super) const GROUP_LINE: Rgb = Rgb(0x9C, 0xA3, 0xAF);
const NOTE_FILL: Rgb = Rgb(0xFF, 0xF7, 0xD6);
const NOTE_LINE: Rgb = Rgb(0xC9, 0xA2, 0x27);
pub(super) const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);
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
    items_with(source, &|_| None)
}

/// [`items`], with the icons of the installed packs (see `icons`).
pub fn items_with(source: &str, icons: super::icons::IconLookup) -> DiagramDrawing {
    match parse(source) {
        Ok(Diagram::Architecture(a)) => super::architecture::draw(&a, icons),
        Ok(Diagram::Flow(f) | Diagram::State(f) | Diagram::Class(f)) => flow(&f),
        Ok(Diagram::Sequence(s)) => sequence(&s),
        Ok(Diagram::Mindmap(m)) => mindmap(&m),
        Ok(Diagram::Unsupported(kind)) if kind.is_empty() => {
            message_box(&["Empty diagram", "Write Mermaid source, e.g. `flowchart TD` and `A --> B`."], None)
        }
        Ok(Diagram::Unsupported(kind)) => message_box(
            &[
                &format!("`{kind}` diagrams are not supported"),
                "Supported: flowchart (graph), sequenceDiagram, stateDiagram, classDiagram, mindmap and architecture-beta.",
            ],
            None,
        ),
        Err(e) => {
            let text = e.to_string();
            message_box(&["This diagram has an error", &text], Some(e))
        }
    }
}

pub(super) fn text_w(s: &str) -> f32 {
    s.chars().count() as f32 * SIZE * CHAR_W
}

/// A label's lines and its size, points.
pub(super) fn measure(label: &str) -> (Vec<String>, f32, f32) {
    let lines: Vec<String> = label.split('\n').map(str::to_string).collect();
    let w = lines.iter().map(|l| text_w(l)).fold(0.0, f32::max);
    let h = lines.len().max(1) as f32 * SIZE * LINE;
    (lines, w, h)
}

/// `label` as centred lines in `rect`.
pub(super) fn text(out: &mut Vec<GraphicItem>, rect: [f32; 4], label: &str, bold: bool) {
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

pub(super) fn shape(out: &mut Vec<GraphicItem>, rect: [f32; 4], kind: ShapeKind, fill: Option<Rgb>, stroke: Rgb, width: f32) {
    out.push(GraphicItem::Shape { rect, kind, fill, stroke: Some(stroke), stroke_width: width });
}

pub(super) fn path(out: &mut Vec<GraphicItem>, segs: Vec<PathSeg>, fill: Option<Rgb>, stroke: Option<Rgb>, width: f32) {
    out.push(GraphicItem::Path { segs, fill, stroke, stroke_width: width });
}

pub(super) fn polygon(pts: &[(f32, f32)]) -> Vec<PathSeg> {
    let mut segs = Vec::with_capacity(pts.len() + 1);
    for (i, (x, y)) in pts.iter().enumerate() {
        segs.push(if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) });
    }
    segs.push(PathSeg::Close);
    segs
}

/// A box with lines of text: an unsupported diagram, or one with an error.
pub(super) fn message_box(lines: &[&str], error: Option<ParseError>) -> DiagramDrawing {
    let w = lines.iter().map(|l| text_w(l)).fold(160.0, f32::max) + 2.0 * PAD;
    let h = lines.len() as f32 * SIZE * LINE + 2.0 * PAD;
    let mut items = Vec::new();
    let stroke = if error.is_some() { ERROR_LINE } else { GROUP_LINE };
    shape(&mut items, [0.0, 0.0, w, h], ShapeKind::Rectangle, Some(GROUP_FILL), stroke, 1.0);
    text(&mut items, [0.0, PAD, w, h - 2.0 * PAD], &lines.join("\n"), false);
    DiagramDrawing { items, w, h, error }
}

/// A node's size by its label and outline; a fork or join bar lies across the flow.
fn node_size(node: &Node, horizontal: bool) -> (f32, f32) {
    let (_, tw, th) = measure(&node.label);
    let (w, h) = (tw + 2.0 * PAD + 8.0, th + 2.0 * PAD);
    let (w, h) = match node.shape {
        NodeShape::Diamond if node.label.is_empty() => (28.0, 28.0),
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
        NodeShape::Start => return (14.0, 14.0),
        NodeShape::End => return (18.0, 18.0),
        NodeShape::Bar => return if horizontal { (7.0, 64.0) } else { (64.0, 7.0) },
        NodeShape::Class => return class_size(node),
    };
    (w.max(48.0), h.max(32.0))
}

/// The height of a class compartment holding `text`.
fn compartment_h(text: &str) -> f32 {
    if text.is_empty() { PAD } else { measure(text).2 + PAD }
}

/// A class's box: its name, then each compartment under a line.
fn class_size(node: &Node) -> (f32, f32) {
    let (_, nw, nh) = measure(&node.label);
    let widest = node.compartments.iter().map(|c| measure(c).1).fold(nw, f32::max);
    let h = nh + PAD + node.compartments.iter().map(|c| compartment_h(c)).sum::<f32>();
    ((widest + 2.0 * PAD + 8.0).max(80.0), h.max(32.0))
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

/// The layered graph of a flowchart: its vertices, each link's chain of them, the vertices of
/// each layer in order, and each vertex's neighbours one layer up and down.
struct Layered {
    verts: Vec<Vertex>,
    chains: Vec<Vec<usize>>,
    rows: Vec<Vec<usize>>,
    up: Vec<Vec<usize>>,
    down: Vec<Vec<usize>>,
}

impl Layered {
    fn new(f: &Flow, horizontal: bool) -> Layered {
        let pairs: Vec<(usize, usize)> = f.edges.iter().map(|e| (e.from, e.to)).collect();
        let layer = layers(f.nodes.len(), &pairs);
        let at = |i: usize| layer.get(i).copied().unwrap_or(0);
        // Vertices: the nodes, then the points of long links.
        let mut verts: Vec<Vertex> = f
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| {
                let (w, h) = node_size(node, horizontal);
                let (across, along) = if horizontal { (h, w) } else { (w, h) };
                Vertex { node: Some(i), across, along, layer: at(i), x: 0.0 }
            })
            .collect();
        // Each link's chain of vertices, from its start to its end; a link drawn backwards (up
        // the layers) gets its points too.
        let mut chains: Vec<Vec<usize>> = Vec::with_capacity(f.edges.len());
        for e in &f.edges {
            let (la, lb) = (at(e.from), at(e.to));
            let mids: Vec<usize> = (la.min(lb) + 1..la.max(lb)).collect();
            // Past the cap, straight from end to end.
            let mids = if verts.len() + mids.len() > f.nodes.len() + MAX_POINTS { Vec::new() } else { mids };
            let ordered: Vec<usize> = if la <= lb { mids } else { mids.into_iter().rev().collect() };
            let mut chain = vec![e.from];
            for l in ordered {
                verts.push(Vertex { node: None, across: 8.0, along: 0.0, layer: l, x: 0.0 });
                chain.push(verts.len() - 1);
            }
            chain.push(e.to);
            chains.push(chain);
        }
        let depth = verts.iter().map(|v| v.layer).max().unwrap_or(0) + 1;
        let mut rows: Vec<Vec<usize>> = vec![Vec::new(); depth];
        for (i, v) in verts.iter().enumerate() {
            if let Some(r) = rows.get_mut(v.layer) {
                r.push(i);
            }
        }
        let (up, down) = neighbours(&verts, &chains);
        Layered { verts, chains, rows, up, down }
    }

    fn depth(&self) -> usize {
        self.rows.len()
    }

    /// The layers in sweep `k`'s order: down from the second, or up from the one before last.
    fn sweep(&self, k: usize) -> (bool, Vec<usize>) {
        let depth = self.depth();
        let downward = k.is_multiple_of(2);
        (downward, if downward { (1..depth).collect() } else { (0..depth.saturating_sub(1)).rev().collect() })
    }

    /// Order within layers: by the mean place of the neighbours, sweeping down then up.
    fn order(&mut self) {
        let mut place: Vec<f32> = vec![0.0; self.verts.len()];
        for r in &self.rows {
            for (k, &v) in r.iter().enumerate() {
                if let Some(p) = place.get_mut(v) {
                    *p = k as f32;
                }
            }
        }
        for sweep in 0..8 {
            let (downward, order) = self.sweep(sweep);
            for l in order {
                let nbrs = if downward { &self.up } else { &self.down };
                let Some(row) = self.rows.get_mut(l) else { continue };
                let mut keyed: Vec<(f32, f32, usize)> = row
                    .iter()
                    .map(|&v| {
                        let own = place.get(v).copied().unwrap_or(0.0);
                        (mean(nbrs.get(v), |u| place.get(u).copied()).unwrap_or(own), own, v)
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
    }

    /// Across the layer: packed in order, then each moved towards its neighbours where it may.
    fn spread(&mut self) {
        for r in &self.rows {
            let mut x = 0.0;
            for &v in r {
                if let Some(vx) = self.verts.get_mut(v) {
                    vx.x = x + vx.across / 2.0;
                    x += vx.across + GAP;
                }
            }
        }
        for pass in 0..4 {
            let (downward, order) = self.sweep(pass);
            for l in order {
                let nbrs = if downward { &self.up } else { &self.down };
                let Some(row) = self.rows.get(l) else { continue };
                let verts = &self.verts;
                let want: Vec<f32> = row
                    .iter()
                    .map(|&v| mean(nbrs.get(v), |u| verts.get(u).map(|x| x.x)).unwrap_or_else(|| verts.get(v).map_or(0.0, |x| x.x)))
                    .collect();
                // Left to right: each at least a gap after the one before.
                let mut min_x = f32::NEG_INFINITY;
                for (k, &v) in row.iter().enumerate() {
                    if let Some(vx) = self.verts.get_mut(v) {
                        vx.x = want.get(k).copied().unwrap_or(vx.x).max(min_x + vx.across / 2.0);
                        min_x = vx.x + vx.across / 2.0 + GAP;
                    }
                }
            }
        }
    }
}

/// The mean of `f` over the vertices `of`; `None` when there are none.
fn mean(of: Option<&Vec<usize>>, f: impl Fn(usize) -> Option<f32>) -> Option<f32> {
    let of = of.filter(|v| !v.is_empty())?;
    Some(of.iter().map(|u| f(*u).unwrap_or(0.0)).sum::<f32>() / of.len() as f32)
}

/// Each vertex's neighbours one layer up and down, by the links' chains.
fn neighbours(verts: &[Vertex], chains: &[Vec<usize>]) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for pair in chains.iter().flat_map(|c| c.windows(2)) {
        let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else { continue };
        let (la, lb) = (verts.get(a).map_or(0, |v| v.layer), verts.get(b).map_or(0, |v| v.layer));
        if la == lb {
            continue;
        }
        let (top, bottom) = if la < lb { (a, b) } else { (b, a) };
        if let Some(d) = down.get_mut(top) {
            d.push(bottom);
        }
        if let Some(u) = up.get_mut(bottom) {
            u.push(top);
        }
    }
    (up, down)
}

/// Where the laid-out vertices go on the page.
struct Frame {
    direction: Direction,
    /// Each layer's start and depth along the flow.
    layer_top: Vec<(f32, f32)>,
    min_x: f32,
    total_across: f32,
    total_along: f32,
}

impl Frame {
    fn new(g: &Layered, direction: Direction, gap: f32) -> Frame {
        let mut layer_top = Vec::with_capacity(g.depth());
        let mut y = 0.0;
        for r in &g.rows {
            let along = r.iter().filter_map(|v| g.verts.get(*v)).map(|v| v.along).fold(0.0, f32::max);
            layer_top.push((y, along));
            y += along + gap;
        }
        let min_x = g.verts.iter().map(|v| v.x - v.across / 2.0).fold(f32::INFINITY, f32::min);
        let min_x = if min_x.is_finite() { min_x } else { 0.0 };
        let total_across = g.verts.iter().map(|v| v.x + v.across / 2.0 - min_x).fold(0.0, f32::max);
        Frame { direction, layer_top, min_x, total_across, total_along: (y - gap).max(0.0) }
    }

    fn horizontal(&self) -> bool {
        matches!(self.direction, Direction::Right | Direction::Left)
    }

    /// A vertex's centre on the page.
    fn point(&self, v: &Vertex) -> (f32, f32) {
        let a = v.x - self.min_x;
        let b = self.layer_top.get(v.layer).map_or(0.0, |(t, d)| t + d / 2.0);
        let (a, b) = match self.direction {
            Direction::Down => (a, b),
            Direction::Up => (a, self.total_along - b),
            Direction::Right => (b, a),
            Direction::Left => (self.total_along - b, a),
        };
        (a + MARGIN, b + MARGIN + 6.0)
    }

    /// A vertex's width and height on the page.
    fn size(&self, v: &Vertex) -> (f32, f32) {
        if self.horizontal() { (v.along, v.across) } else { (v.across, v.along) }
    }

    fn rect(&self, v: &Vertex) -> [f32; 4] {
        let ((cx, cy), (w, h)) = (self.point(v), self.size(v));
        [cx - w / 2.0, cy - h / 2.0, w, h]
    }

    /// The drawing's size, before subgraph boxes.
    fn extent(&self) -> (f32, f32) {
        let (w, h) = if self.horizontal() { (self.total_along, self.total_across) } else { (self.total_across, self.total_along) };
        (w + 2.0 * MARGIN, h + 2.0 * MARGIN + 12.0)
    }
}

fn flow(f: &Flow) -> DiagramDrawing {
    let mut g = Layered::new(f, matches!(f.direction, Direction::Right | Direction::Left));
    g.order();
    g.spread();
    // Room for subgraph titles between layers when there are subgraphs.
    let gap = if f.subgraphs.is_empty() { LAYER_GAP } else { LAYER_GAP + SIZE * LINE + 10.0 };
    let frame = Frame::new(&g, f.direction, gap);
    let mut items = Vec::new();
    let (mut w, mut h) = frame.extent();
    let (mut min_x, mut min_y) = (MARGIN, MARGIN);
    for rect in draw_groups(&mut items, f, &g, &frame) {
        w = w.max(rect[0] + rect[2] + MARGIN);
        h = h.max(rect[1] + rect[3] + MARGIN);
        min_x = min_x.min(rect[0]);
        min_y = min_y.min(rect[1]);
    }
    // Links, then nodes over their ends.
    for (e, chain) in f.edges.iter().zip(&g.chains) {
        draw_edge(&mut items, e, chain, &g, &frame);
    }
    for v in &g.verts {
        let Some(node) = v.node.and_then(|i| f.nodes.get(i)) else { continue };
        draw_flow_node(&mut items, frame.rect(v), node);
    }
    // A box around nodes at the edge, or a link's label, reaches past the margin: everything
    // moves in, and the drawing is as large as what it holds.
    for it in &items {
        if let GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } = it
            && rect.iter().all(|v| v.is_finite())
        {
            min_x = min_x.min(rect[0]);
            min_y = min_y.min(rect[1]);
            w = w.max(rect[0] + rect[2] + MARGIN);
            h = h.max(rect[1] + rect[3] + MARGIN);
        }
    }
    let (dx, dy) = ((MARGIN - min_x).max(0.0), (MARGIN - min_y).max(0.0));
    if dx > 0.0 || dy > 0.0 {
        for it in &mut items {
            shift_item(it, dx, dy);
        }
    }
    DiagramDrawing { items, w: (w + dx).max(1.0), h: (h + dy).max(1.0), error: None }
}

/// Subgraphs behind, outer first: a box around their nodes, its title at the top. Returns the
/// boxes.
fn draw_groups(items: &mut Vec<GraphicItem>, f: &Flow, g: &Layered, frame: &Frame) -> Vec<[f32; 4]> {
    let mut groups: Vec<&super::Subgraph> = f.subgraphs.iter().collect();
    groups.sort_by_key(|s| s.depth);
    let mut out = Vec::new();
    for s in groups {
        let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for r in s.nodes.iter().filter_map(|n| g.verts.get(*n)).map(|v| frame.rect(v)) {
            b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[0] + r[2]), b[3].max(r[1] + r[3])];
        }
        if !b.iter().all(|v| v.is_finite()) {
            continue;
        }
        let inset = 10.0 - 3.0 * s.depth.min(3) as f32;
        let title_h = if s.title.is_empty() { 0.0 } else { SIZE * LINE + 2.0 };
        let rect = [b[0] - inset, b[1] - inset - title_h, b[2] - b[0] + 2.0 * inset, b[3] - b[1] + 2.0 * inset + title_h];
        shape(items, rect, ShapeKind::Rectangle, Some(GROUP_FILL), GROUP_LINE, 1.0);
        text(items, [rect[0], rect[1] + 2.0, rect[2], SIZE * LINE], &s.title, true);
        out.push(rect);
    }
    out
}

/// A link along its chain, cut at the boxes of its ends, with its label on its middle.
fn draw_edge(items: &mut Vec<GraphicItem>, e: &super::Edge, chain: &[usize], g: &Layered, frame: &Frame) {
    let (Some(first), Some(last)) = (chain.first().and_then(|v| g.verts.get(*v)), chain.last().and_then(|v| g.verts.get(*v))) else { return };
    let mut pts: Vec<(f32, f32)> = chain.iter().filter_map(|v| g.verts.get(*v)).map(|v| frame.point(v)).collect();
    let n = pts.len();
    if e.from == e.to {
        // A link to itself: a loop out of the node's side.
        let (c, (vw, vh)) = (frame.point(first), frame.size(first));
        let (x, y) = (c.0 + vw / 2.0, c.1);
        pts = vec![(x, y - vh / 4.0), (x + 18.0, y - vh / 4.0), (x + 18.0, y + vh / 4.0), (x, y + vh / 4.0)];
    } else if let (Some(next), Some(prev)) = (pts.get(1).copied(), n.checked_sub(2).and_then(|i| pts.get(i)).copied()) {
        let (sw, tw) = (frame.size(first), frame.size(last));
        let (s, t) = (frame.point(first), frame.point(last));
        if let Some(p) = pts.first_mut() {
            *p = clip_to_box(s, sw.0, sw.1, next);
        }
        if let Some(p) = pts.last_mut() {
            *p = clip_to_box(t, tw.0, tw.1, prev);
        }
    }
    draw_link(items, &pts, e.stroke, e.head, e.tail);
    // Multiplicities beside each end.
    let n = pts.len();
    for (text_at, end, next) in [(&e.tail_label, pts.first(), pts.get(1)), (&e.head_label, pts.last(), n.checked_sub(2).and_then(|i| pts.get(i)))] {
        if let (false, Some(&end), Some(&next)) = (text_at.is_empty(), end, next) {
            let along = toward(end, next, 16.0);
            let (dx, dy) = (next.0 - end.0, next.1 - end.1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (_, lw, lh) = measure(text_at);
            let c = (along.0 - dy / len * (lw / 2.0 + 6.0), along.1 + dx / len * (lh / 2.0 + 4.0));
            text(items, [c.0 - lw / 2.0, c.1 - lh / 2.0, lw, lh], text_at, false);
        }
    }
    if e.label.is_empty() || pts.len() < 2 {
        return;
    }
    let mid = pts.len() / 2;
    let (a, b) = (pts.get(mid - 1).copied().unwrap_or((0.0, 0.0)), pts.get(mid).copied().unwrap_or((0.0, 0.0)));
    let c = if pts.len() % 2 == 1 { b } else { ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0) };
    let (_, lw, lh) = measure(&e.label);
    let rect = [c.0 - lw / 2.0 - 3.0, c.1 - lh / 2.0 - 1.0, lw + 6.0, lh + 2.0];
    out_rect(items, rect);
    text(items, rect, &e.label, false);
}

/// The white patch under a link's label.
fn out_rect(out: &mut Vec<GraphicItem>, rect: [f32; 4]) {
    out.push(GraphicItem::Shape { rect, kind: ShapeKind::Rectangle, fill: Some(WHITE), stroke: None, stroke_width: 0.0 });
}

/// A node of a flowchart, state or class diagram, with its text.
fn draw_flow_node(out: &mut Vec<GraphicItem>, r: [f32; 4], node: &Node) {
    let [x, y, w, h] = r;
    match node.shape {
        NodeShape::Start => shape(out, r, ShapeKind::Ellipse, Some(TEXT), TEXT, 1.0),
        NodeShape::End => {
            shape(out, r, ShapeKind::Ellipse, Some(WHITE), TEXT, 1.2);
            shape(out, [x + 4.0, y + 4.0, w - 8.0, h - 8.0], ShapeKind::Ellipse, Some(TEXT), TEXT, 1.0);
        }
        NodeShape::Bar => shape(out, r, ShapeKind::Rectangle, Some(TEXT), TEXT, 1.0),
        NodeShape::Class => {
            shape(out, r, ShapeKind::Rectangle, Some(NODE_FILL), NODE_LINE, 1.0);
            let nh = measure(&node.label).2 + PAD;
            text(out, [x, y, w, nh], &node.label, true);
            let mut top = y + nh;
            for c in &node.compartments {
                path(out, vec![PathSeg::Move(x, top), PathSeg::Line(x + w, top)], None, Some(NODE_LINE), 1.0);
                let ch = compartment_h(c);
                text_left(out, [x + PAD, top + PAD / 2.0, w - 2.0 * PAD, ch - PAD], c);
                top += ch;
            }
        }
        _ => {
            draw_node(out, r, node.shape);
            text(out, r, &node.label, false);
        }
    }
}

/// `label` as lines from the top left of `rect`.
fn text_left(out: &mut Vec<GraphicItem>, rect: [f32; 4], label: &str) {
    let line_h = SIZE * LINE;
    for (i, line) in label.split('\n').enumerate().filter(|(_, l)| !l.is_empty()) {
        out.push(GraphicItem::Text {
            rect: [rect[0], rect[1] + i as f32 * line_h, rect[2], line_h],
            text: line.to_string(),
            size: SIZE,
            color: TEXT,
            bold: false,
            align: TextAlign::Left,
            font: None,
        });
    }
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
        // Drawn by `draw_flow_node`.
        NodeShape::Start | NodeShape::End | NodeShape::Bar | NodeShape::Class => shape(out, r, ShapeKind::Rectangle, fill, NODE_LINE, 1.0),
    }
}

/// A line through `pts`, dotted as short dashes, with its heads.
pub(super) fn draw_link(out: &mut Vec<GraphicItem>, pts: &[(f32, f32)], stroke: Stroke, head: Head, tail: Head) {
    let width = if stroke == Stroke::Thick { 2.5 } else { 1.2 };
    if pts.len() < 2 {
        return;
    }
    // Shortened under a head, so the line doesn't poke through its point.
    let mut line: Vec<(f32, f32)> = pts.to_vec();
    let n = line.len();
    if let (Some(cut), Some(&a), Some(&b)) = (under(head), line.get(n - 2), line.get(n - 1))
        && let Some(p) = line.last_mut()
    {
        *p = toward(b, a, cut);
    }
    if let (Some(cut), Some(&a), Some(&b)) = (under(tail), line.get(1), line.first())
        && let Some(p) = line.first_mut()
    {
        *p = toward(b, a, cut);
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

/// How much of a line a head covers, where the line stops short of its point.
fn under(head: Head) -> Option<f32> {
    match head {
        Head::Arrow => Some(HEAD * 0.8),
        Head::Triangle => Some(TRIANGLE),
        Head::Diamond | Head::OpenDiamond => Some(DIAMOND),
        Head::None | Head::Cross | Head::Circle => None,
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
        Head::Triangle => {
            let base = (b.0 - ux * TRIANGLE, b.1 - uy * TRIANGLE);
            let half = TRIANGLE * 0.55;
            path(
                out,
                polygon(&[b, (base.0 + px * half, base.1 + py * half), (base.0 - px * half, base.1 - py * half)]),
                Some(WHITE),
                Some(LINK),
                width,
            );
        }
        Head::Diamond | Head::OpenDiamond => {
            let mid = (b.0 - ux * DIAMOND / 2.0, b.1 - uy * DIAMOND / 2.0);
            let back = (b.0 - ux * DIAMOND, b.1 - uy * DIAMOND);
            let half = DIAMOND * 0.32;
            let fill = if head == Head::Diamond { LINK } else { WHITE };
            path(
                out,
                polygon(&[b, (mid.0 + px * half, mid.1 + py * half), back, (mid.0 - px * half, mid.1 - py * half)]),
                Some(fill),
                Some(LINK),
                width,
            );
        }
    }
}

/// A polyline as dashes `on` long with `off` between.
pub(super) fn dashes(pts: &[(f32, f32)], on: f32, off: f32) -> Vec<PathSeg> {
    let total: f32 = pts
        .windows(2)
        .filter_map(|p| Some((p.first()?, p.get(1)?)))
        .map(|(a, b)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt())
        .filter(|l| l.is_finite())
        .sum();
    // Longer dashes on a long line, so it has at most `MAX_DASHES`.
    let k = (total / (on + off) / MAX_DASHES).max(1.0);
    let (on, off) = (on * k, off * k);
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

/// The width of each participant's box, and the gap after each column: room for the messages
/// and notes between neighbours.
fn columns(s: &Sequence) -> (Vec<f32>, Vec<f32>) {
    let widths: Vec<f32> = s.participants.iter().map(|p| (measure(&p.name).1 + 2.0 * PAD + 8.0).max(72.0)).collect();
    let mut gaps: Vec<f32> = vec![48.0; s.participants.len()];
    let number_w = if s.autonumber { text_w("99. ") } else { 0.0 };
    let mut widen = |k: usize, need: f32| {
        if let Some(g) = gaps.get_mut(k) {
            *g = g.max(need);
        }
    };
    for e in &s.events {
        match e {
            Event::Message { from, to, text, .. } => {
                let (a, b) = ((*from).min(*to), (*from).max(*to));
                let need = measure(text).1 + number_w + 24.0;
                if a == b {
                    widen(a, need + 30.0);
                }
                for k in a..b {
                    widen(k, need / (b - a) as f32);
                }
            }
            Event::Note { side: Side::Right, a, text, .. } => widen(*a, measure(text).1 + 2.0 * PAD + 16.0),
            Event::Note { side: Side::Left, a, text, .. } if *a > 0 => widen(a - 1, measure(text).1 + 2.0 * PAD + 16.0),
            _ => {}
        }
    }
    (widths, gaps)
}

/// A box (`loop`, `alt`…) still open: its kind and text, its top, the leftmost and rightmost
/// columns it holds, and where its parts (`else`) begin.
struct OpenBox {
    kind: String,
    text: String,
    top: f32,
    left: usize,
    right: usize,
    parts: Vec<(f32, String)>,
}

/// A sequence diagram being laid out, row by row.
struct Rows<'a> {
    s: &'a Sequence,
    widths: Vec<f32>,
    centres: Vec<f32>,
    /// Boxes, drawn behind everything.
    back: Vec<GraphicItem>,
    /// Messages and notes.
    body: Vec<GraphicItem>,
    y: f32,
    number: usize,
    open: Vec<OpenBox>,
}

/// The participant boxes' height.
const HEAD_H: f32 = SIZE * LINE * 2.0 + 2.0 * PAD;

impl Rows<'_> {
    fn cx(&self, i: usize) -> f32 {
        self.centres.get(i).copied().unwrap_or(0.0)
    }

    fn width(&self, i: usize) -> f32 {
        self.widths.get(i).copied().unwrap_or(72.0)
    }

    /// The open boxes hold columns `a` to `b` too.
    fn touch(&mut self, a: usize, b: usize) {
        for o in &mut self.open {
            o.left = o.left.min(a);
            o.right = o.right.max(b);
        }
    }

    fn event(&mut self, e: &Event) {
        match e {
            Event::Message { from, to, text, dashed, arrow } => self.message(*from, *to, text, *dashed, *arrow),
            Event::Note { side, a, b, text } => self.note(*side, *a, *b, text),
            Event::Open { kind, text } => {
                self.y += 8.0;
                self.open.push(OpenBox { kind: kind.clone(), text: text.clone(), top: self.y, left: usize::MAX, right: 0, parts: Vec::new() });
                self.y += SIZE * LINE + 8.0;
            }
            Event::Part { text } => {
                self.y += 6.0;
                let y = self.y;
                if let Some(o) = self.open.last_mut() {
                    o.parts.push((y, text.clone()));
                }
                self.y += SIZE * LINE + 6.0;
            }
            Event::Close => self.close(),
        }
    }

    fn message(&mut self, from: usize, to: usize, t: &str, dashed: bool, arrow: Arrow) {
        let label = if self.s.autonumber {
            self.number += 1;
            format!("{}. {t}", self.number)
        } else {
            t.to_string()
        };
        let (_, lw, lh) = measure(&label);
        self.y += lh;
        let y = self.y;
        let (x1, x2) = (self.cx(from), self.cx(to));
        self.touch(from.min(to), from.max(to));
        let pts = if from == to {
            text(&mut self.body, [x1 + 4.0, y - lh - 2.0, lw + 8.0, lh], &label, false);
            vec![(x1, y), (x1 + 36.0, y), (x1 + 36.0, y + 18.0), (x1 + 2.0, y + 18.0)]
        } else {
            text(&mut self.body, [x1.min(x2), y - lh - 2.0, (x2 - x1).abs(), lh], &label, false);
            vec![(x1, y), (x2, y)]
        };
        let head = match arrow {
            Arrow::Filled | Arrow::Open => Head::Arrow,
            Arrow::None => Head::None,
            Arrow::Cross => Head::Cross,
        };
        draw_link(&mut self.body, &pts, if dashed { Stroke::Dotted } else { Stroke::Solid }, head, Head::None);
        self.y += if from == to { 30.0 } else { 14.0 };
    }

    fn note(&mut self, side: Side, a: usize, b: usize, t: &str) {
        let (_, tw, th) = measure(t);
        let (w, h) = (tw + 2.0 * PAD, th + 2.0 * PAD);
        let (l, r) = (a.min(b), a.max(b));
        let x = match side {
            Side::Left => self.cx(l) - 12.0 - w,
            Side::Right => self.cx(r) + 12.0,
            Side::Over if l == r => self.cx(l) - w / 2.0,
            Side::Over => self.cx(l) - 16.0,
        };
        let w = if side == Side::Over && l != r { (self.cx(r) - self.cx(l) + 32.0).max(w) } else { w };
        self.touch(l, r);
        self.y += 6.0;
        shape(&mut self.body, [x, self.y, w, h], ShapeKind::Rectangle, Some(NOTE_FILL), NOTE_LINE, 1.0);
        text(&mut self.body, [x, self.y, w, h], t, false);
        self.y += h + 10.0;
    }

    /// The box behind what it holds, its kind in a tab and its parts split by dashed lines.
    fn close(&mut self) {
        self.y += 8.0;
        let Some(o) = self.open.pop() else { return };
        let (l, r) = if o.left == usize::MAX { (0, 0) } else { (o.left, o.right) };
        let x0 = self.cx(l) - self.width(l) / 2.0 - 8.0;
        let x1 = self.cx(r) + self.width(r) / 2.0 + 8.0;
        let (top, row) = (o.top, SIZE * LINE + 2.0);
        let fill = (o.kind == "rect").then_some(GROUP_FILL);
        self.back.push(GraphicItem::Shape {
            rect: [x0, top, x1 - x0, self.y - top],
            kind: ShapeKind::Rectangle,
            fill,
            stroke: Some(GROUP_LINE),
            stroke_width: 1.0,
        });
        if o.kind != "rect" {
            let tab = text_w(&o.kind) + 12.0;
            let corner = polygon(&[(x0, top), (x0 + tab, top), (x0 + tab, top + row - 6.0), (x0 + tab - 6.0, top + row), (x0, top + row)]);
            path(&mut self.back, corner, Some(WHITE), Some(GROUP_LINE), 1.0);
            text(&mut self.back, [x0, top, tab, row], &o.kind, true);
            if !o.text.is_empty() {
                text(&mut self.back, [x0 + tab, top, x1 - x0 - tab, row], &format!("[{}]", o.text), false);
            }
        }
        for (py, pt) in &o.parts {
            path(&mut self.back, dashes(&[(x0, *py), (x1, *py)], 4.0, 3.0), None, Some(GROUP_LINE), 1.0);
            if !pt.is_empty() {
                text(&mut self.back, [x0, py + 1.0, x1 - x0, SIZE * LINE], &format!("[{pt}]"), false);
            }
        }
        // An outer box holds everything this one held.
        self.touch(l, r);
        self.y += 4.0;
    }

    /// Lifelines, and the participants at the top and the bottom.
    fn participants(&mut self) {
        let bottom = self.y;
        for (k, p) in self.s.participants.iter().enumerate() {
            let (x, w) = (self.cx(k), self.width(k));
            path(&mut self.back, dashes(&[(x, MARGIN + HEAD_H), (x, bottom)], 3.0, 3.0), None, Some(GROUP_LINE), 1.0);
            for top in [MARGIN, bottom] {
                participant(&mut self.back, [x - w / 2.0, top, w, HEAD_H], &p.name, p.actor);
            }
        }
    }
}

/// A participant's box, or for an actor a figure over the name.
fn participant(items: &mut Vec<GraphicItem>, r: [f32; 4], name: &str, actor: bool) {
    if !actor {
        shape(items, r, ShapeKind::Rectangle, Some(NODE_FILL), NODE_LINE, 1.0);
        text(items, r, name, false);
        return;
    }
    let (hx, hy) = (r[0] + r[2] / 2.0, r[1] + 7.0);
    shape(items, [hx - 5.0, hy - 5.0, 10.0, 10.0], ShapeKind::Ellipse, Some(WHITE), NODE_LINE, 1.0);
    let limbs = vec![
        PathSeg::Move(hx, hy + 5.0),
        PathSeg::Line(hx, hy + 15.0),
        PathSeg::Move(hx - 8.0, hy + 9.0),
        PathSeg::Line(hx + 8.0, hy + 9.0),
        PathSeg::Move(hx, hy + 15.0),
        PathSeg::Line(hx - 6.0, hy + 23.0),
        PathSeg::Move(hx, hy + 15.0),
        PathSeg::Line(hx + 6.0, hy + 23.0),
    ];
    path(items, limbs, None, Some(NODE_LINE), 1.0);
    text(items, [r[0], r[1] + 26.0, r[2], r[3] - 26.0], name, false);
}

/// Column spacing and rows of a sequence diagram.
fn sequence(s: &Sequence) -> DiagramDrawing {
    if s.participants.is_empty() {
        return message_box(&["Empty sequence diagram", "Add a message, e.g. `Alice->>Bob: Hello`."], None);
    }
    let (widths, gaps) = columns(s);
    // Column centres.
    let mut centres = Vec::with_capacity(widths.len());
    let mut x = MARGIN + 60.0;
    for (k, w) in widths.iter().enumerate() {
        if let Some(prev) = k.checked_sub(1) {
            x += widths.get(prev).copied().unwrap_or(72.0) / 2.0 + gaps.get(prev).copied().unwrap_or(48.0) + w / 2.0;
        }
        centres.push(x);
    }
    let right =
        centres.last().copied().unwrap_or(0.0) + widths.last().copied().unwrap_or(72.0) / 2.0 + gaps.last().copied().unwrap_or(48.0).max(60.0);
    let mut rows = Rows { s, widths, centres, back: Vec::new(), body: Vec::new(), y: MARGIN + HEAD_H + 16.0, number: 0, open: Vec::new() };
    for e in &s.events {
        rows.event(e);
    }
    rows.y += 16.0;
    rows.participants();
    let h = rows.y + HEAD_H + MARGIN;
    let mut items = rows.back;
    items.extend(rows.body);
    // Anything drawn left of the first column (a note on its left) moves everything right.
    let min_x = items
        .iter()
        .filter_map(|i| match i {
            GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } => Some(rect[0]),
            _ => None,
        })
        .fold(f32::INFINITY, f32::min);
    let shift = (MARGIN - min_x).max(0.0);
    if shift > 0.0 && shift.is_finite() {
        for it in &mut items {
            shift_item(it, shift, 0.0);
        }
    }
    let shift = if shift.is_finite() { shift } else { 0.0 };
    DiagramDrawing { items, w: right + MARGIN + shift, h, error: None }
}

fn shift_item(it: &mut GraphicItem, dx: f32, dy: f32) {
    match it {
        GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } | GraphicItem::Image { rect, .. } => {
            rect[0] += dx;
            rect[1] += dy;
        }
        GraphicItem::Path { segs, .. } => {
            for s in segs {
                match s {
                    PathSeg::Move(x, y) | PathSeg::Line(x, y) => {
                        *x += dx;
                        *y += dy;
                    }
                    PathSeg::Cubic(a, b, c, d, e, f) => {
                        *a += dx;
                        *b += dy;
                        *c += dx;
                        *d += dy;
                        *e += dx;
                        *f += dy;
                    }
                    PathSeg::Close => {}
                }
            }
        }
    }
}

/// Each top branch's fill and line: light tints, one per branch in turn.
const BRANCHES: [(Rgb, Rgb); 6] = [
    (Rgb(0xE0, 0xEE, 0xFF), Rgb(0x2F, 0x6F, 0xC4)),
    (Rgb(0xE3, 0xF6, 0xE8), Rgb(0x2E, 0x8B, 0x57)),
    (Rgb(0xFF, 0xF1, 0xD6), Rgb(0xC0, 0x7A, 0x12)),
    (Rgb(0xF6, 0xE6, 0xFA), Rgb(0x8E, 0x44, 0xAD)),
    (Rgb(0xFD, 0xE6, 0xE4), Rgb(0xC0, 0x39, 0x2B)),
    (Rgb(0xE2, 0xF5, 0xF5), Rgb(0x16, 0x8A, 0x8A)),
];
const ROOT_FILL: Rgb = Rgb(0x3B, 0x5B, 0xA5);
/// Space between a node and its children's column, and between siblings.
const MIND_GAP_X: f32 = 36.0;
const MIND_GAP_Y: f32 = 10.0;

/// A mindmap node's size.
fn mind_size(n: &super::mindmap::MindNode) -> (f32, f32) {
    use super::mindmap::MindShape;
    let (_, tw, th) = measure(&n.label);
    let (w, h) = (tw + 2.0 * PAD + 4.0, th + PAD);
    match n.shape {
        MindShape::Circle => {
            let d = w.max(h) + 6.0;
            (d, d)
        }
        MindShape::Bang | MindShape::Cloud => (w + 24.0, h + 16.0),
        MindShape::Hexagon => (w + 20.0, h + 4.0),
        MindShape::Plain | MindShape::Square | MindShape::Round => (w.max(30.0), h.max(22.0)),
    }
}

/// A mindmap: the root in the middle, the first half of its branches to its right and the rest
/// to its left, each subtree a column per level with its children stacked beside it.
fn mindmap(m: &super::mindmap::Mindmap) -> DiagramDrawing {
    let Some(root) = m.nodes.first() else {
        return message_box(&["Empty mindmap", "Write the root on the line after `mindmap`, and its branches indented under it."], None);
    };
    let n = m.nodes.len();
    let sizes: Vec<(f32, f32)> = m.nodes.iter().map(mind_size).collect();
    let size = |i: usize| sizes.get(i).copied().unwrap_or((30.0, 22.0));
    let child = |i: usize| m.nodes.get(i).map(|x| x.children.as_slice()).unwrap_or(&[]);
    // How tall each subtree is, children before parents (a child's index is above its parent's).
    let mut tall = vec![0.0f32; n];
    for i in (0..n).rev() {
        let kids: f32 =
            child(i).iter().map(|c| tall.get(*c).copied().unwrap_or(0.0)).sum::<f32>() + MIND_GAP_Y * child(i).len().saturating_sub(1) as f32;
        if let Some(t) = tall.get_mut(i) {
            *t = size(i).1.max(kids);
        }
    }
    let height = |i: usize| tall.get(i).copied().unwrap_or(0.0);
    // Top branches: the first half right (+1), the rest left (-1).
    let top = &root.children;
    let right = top.len().div_ceil(2);
    // Each column's width, per side and level.
    let mut cols: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
    let mut side_of = vec![0usize; n];
    let mut branch_of = vec![0usize; n];
    let mut stack: Vec<(usize, usize, usize)> = top.iter().enumerate().map(|(k, &c)| (c, usize::from(k >= right), k)).collect();
    while let Some((i, side, branch)) = stack.pop() {
        if let (Some(s), Some(b)) = (side_of.get_mut(i), branch_of.get_mut(i)) {
            *s = side;
            *b = branch;
        }
        let depth = m.nodes.get(i).map_or(1, |x| x.depth).max(1);
        if let Some(col) = cols.get_mut(side) {
            if col.len() < depth {
                col.resize(depth, 0.0);
            }
            if let Some(w) = col.get_mut(depth - 1) {
                *w = w.max(size(i).0);
            }
        }
        stack.extend(child(i).iter().map(|&c| (c, side, branch)));
    }
    // Centres, the root at (0, 0).
    let mut centre = vec![(0.0f32, 0.0f32); n];
    let x_at = |side: usize, depth: usize| -> f32 {
        let col = cols.get(side).map(Vec::as_slice).unwrap_or(&[]);
        let before: f32 = col.iter().take(depth.saturating_sub(1)).map(|w| w + MIND_GAP_X).sum();
        let own = col.get(depth.saturating_sub(1)).copied().unwrap_or(0.0);
        let x = size(0).0 / 2.0 + MIND_GAP_X + before + own / 2.0;
        if side == 0 { x } else { -x }
    };
    for (side, branches) in [(0usize, top.get(..right).unwrap_or(&[])), (1, top.get(right..).unwrap_or(&[]))] {
        let total: f32 = branches.iter().map(|b| height(*b)).sum::<f32>() + MIND_GAP_Y * branches.len().saturating_sub(1) as f32;
        // Each subtree in a band from `y`; its node in the band's middle, its children stacked.
        let mut todo: Vec<(usize, f32)> = Vec::new();
        let mut y = -total / 2.0;
        for &b in branches {
            todo.push((b, y));
            y += height(b) + MIND_GAP_Y;
        }
        while let Some((i, band)) = todo.pop() {
            let depth = m.nodes.get(i).map_or(1, |x| x.depth);
            if let Some(c) = centre.get_mut(i) {
                *c = (x_at(side, depth), band + height(i) / 2.0);
            }
            let kids = child(i);
            let kids_h: f32 = kids.iter().map(|c| height(*c)).sum::<f32>() + MIND_GAP_Y * kids.len().saturating_sub(1) as f32;
            let mut y = band + (height(i) - kids_h) / 2.0;
            for &c in kids {
                todo.push((c, y));
                y += height(c) + MIND_GAP_Y;
            }
        }
    }
    // To the page: everything right of and below the margin.
    let rect = |i: usize| {
        let ((cx, cy), (w, h)) = (centre.get(i).copied().unwrap_or((0.0, 0.0)), size(i));
        [cx - w / 2.0, cy - h / 2.0, w, h]
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for i in 0..n {
        let r = rect(i);
        min_x = min_x.min(r[0]);
        min_y = min_y.min(r[1]);
        max_x = max_x.max(r[0] + r[2]);
        max_y = max_y.max(r[1] + r[3]);
    }
    let (dx, dy) = (MARGIN - min_x, MARGIN - min_y);
    let at = |i: usize| {
        let r = rect(i);
        [r[0] + dx, r[1] + dy, r[2], r[3]]
    };
    let mut items = Vec::new();
    // Branches behind: a curve from each node's side to its child's.
    for i in 0..n {
        let p = at(i);
        for &c in child(i) {
            let q = at(c);
            let right = side_of.get(c).copied().unwrap_or(0) == 0;
            let (x1, y1) = (if right { p[0] + p[2] } else { p[0] }, p[1] + p[3] / 2.0);
            let (x2, y2) = (if right { q[0] } else { q[0] + q[2] }, q[1] + q[3] / 2.0);
            let (x1, x2) = if i == 0 { ((p[0] + p[2] / 2.0), x2) } else { (x1, x2) };
            let mx = (x1 + x2) / 2.0;
            let line = BRANCHES.get(branch_of.get(c).copied().unwrap_or(0) % BRANCHES.len()).map_or(LINK, |b| b.1);
            path(&mut items, vec![PathSeg::Move(x1, y1), PathSeg::Cubic(mx, y1, mx, y2, x2, y2)], None, Some(line), if i == 0 { 2.0 } else { 1.4 });
        }
    }
    for (i, node) in m.nodes.iter().enumerate() {
        let r = at(i);
        let (fill, line) = if i == 0 {
            (ROOT_FILL, ROOT_FILL)
        } else {
            BRANCHES.get(branch_of.get(i).copied().unwrap_or(0) % BRANCHES.len()).copied().unwrap_or((NODE_FILL, NODE_LINE))
        };
        draw_mind_node(&mut items, r, node, fill, line, i == 0);
    }
    let (w, h) = (max_x - min_x + 2.0 * MARGIN, max_y - min_y + 2.0 * MARGIN);
    DiagramDrawing { items, w: if w.is_finite() { w.max(1.0) } else { 1.0 }, h: if h.is_finite() { h.max(1.0) } else { 1.0 }, error: None }
}

fn draw_mind_node(out: &mut Vec<GraphicItem>, r: [f32; 4], node: &super::mindmap::MindNode, fill: Rgb, line: Rgb, root: bool) {
    use super::mindmap::MindShape;
    let [x, y, w, h] = r;
    match node.shape {
        MindShape::Plain if !root => {
            // Text on a line, as a branch's own words.
            path(out, vec![PathSeg::Move(x, y + h), PathSeg::Line(x + w, y + h)], None, Some(line), 1.4);
        }
        MindShape::Plain | MindShape::Round => shape(out, r, ShapeKind::RoundedRectangle, Some(fill), line, 1.0),
        MindShape::Square => shape(out, r, ShapeKind::Rectangle, Some(fill), line, 1.0),
        MindShape::Circle | MindShape::Cloud => shape(out, r, ShapeKind::Ellipse, Some(fill), line, 1.0),
        MindShape::Bang => shape(out, r, ShapeKind::Star, Some(fill), line, 1.0),
        MindShape::Hexagon => path(
            out,
            polygon(&[(x + 10.0, y), (x + w - 10.0, y), (x + w, y + h / 2.0), (x + w - 10.0, y + h), (x + 10.0, y + h), (x, y + h / 2.0)]),
            Some(fill),
            Some(line),
            1.0,
        ),
    }
    if root {
        // White on the root's dark fill.
        let (lines, _, th) = measure(&node.label);
        let top = y + (h - th) / 2.0;
        for (k, l) in lines.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
            out.push(GraphicItem::Text {
                rect: [x, top + k as f32 * SIZE * LINE, w, SIZE * LINE],
                text: l.clone(),
                size: SIZE,
                color: WHITE,
                bold: true,
                align: TextAlign::Center,
                font: None,
            });
        }
    } else {
        text(out, r, &node.label, false);
    }
}
