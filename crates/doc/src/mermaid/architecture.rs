//! `architecture-beta`: services and the groups they are in (a cloud, a region, a network, a
//! cluster…), joined by links between their sides.
//!
//! ```text
//! architecture-beta
//!     group cloud(cloud)[Cloud]
//!     service web(browser)[Web app]
//!     service api(gateway)[API] in cloud
//!     service db(aws:rds)[Orders] in cloud
//!     junction hub in cloud
//!     web:R --> L:api
//!     api:B -- T:db
//! ```
//!
//! A link says which side of each end it leaves from (`L`, `R`, `T`, `B`), and so where each
//! end sits beside the other: services are placed on a grid by their links, one after another,
//! and each group is drawn as a box around its own. Icons are WordCraft's own or an installed
//! pack's (see `icons`). Links out of a group's box (`{group}`) are drawn from the service.

use std::collections::{HashMap, HashSet, VecDeque};

use super::icons::{self, IconLookup};
use super::layout::{DiagramDrawing, GROUP_LINE, LINE, LINK, MARGIN, SIZE, dashes, draw_link, measure, path, text, text_w};
use super::{Head, MAX_DEPTH, MAX_EDGES, MAX_NODES, ParseError, Stroke, clip, label};
use crate::graphic::{GraphicItem, PathSeg};
use crate::para::ShapeKind;

/// A side of a service, where a link leaves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn parse(c: char) -> Option<Side> {
        match c.to_ascii_uppercase() {
            'L' => Some(Side::Left),
            'R' => Some(Side::Right),
            'T' => Some(Side::Top),
            'B' => Some(Side::Bottom),
            _ => None,
        }
    }

    /// Which way the side faces, one grid step.
    fn step(self) -> (i32, i32) {
        match self {
            Side::Left => (-1, 0),
            Side::Right => (1, 0),
            Side::Top => (0, -1),
            Side::Bottom => (0, 1),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub icon: Option<String>,
    pub title: String,
    pub parent: Option<usize>,
}

/// A service, or a junction (a point links meet at).
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub id: String,
    pub icon: Option<String>,
    pub title: String,
    pub group: Option<usize>,
    pub junction: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: usize,
    pub from_side: Side,
    pub to: usize,
    pub to_side: Side,
    /// Arrowheads at the start and at the end.
    pub tail: bool,
    pub head: bool,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Architecture {
    pub groups: Vec<Group>,
    pub services: Vec<Service>,
    pub links: Vec<Link>,
}

pub(super) fn parse(lines: impl Iterator<Item = (usize, String)>) -> Result<Architecture, ParseError> {
    let mut a = Architecture::default();
    for (no, line) in lines {
        statement(&mut a, &line).map_err(|message| ParseError { line: no, message })?;
    }
    Ok(a)
}

/// The id at the start of `s`, and what follows.
fn id(s: &str) -> (&str, &str) {
    let n: usize = s.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')).map(char::len_utf8).sum();
    (s.get(..n).unwrap_or(""), s.get(n..).unwrap_or(""))
}

/// `(icon)[title] in parent` after an id: each part optional.
fn parts(rest: &str) -> Result<(Option<String>, Option<String>, Option<String>), String> {
    let mut rest = rest.trim_start();
    let mut icon = None;
    if let Some(r) = rest.strip_prefix('(') {
        let end = r.find(')').ok_or("`(` without `)` around the icon")?;
        icon = Some(r.get(..end).unwrap_or("").trim().to_string()).filter(|i| !i.is_empty());
        rest = r.get(end + 1..).unwrap_or("").trim_start();
    }
    let mut title = None;
    if let Some(r) = rest.strip_prefix('[') {
        let end = r.rfind(']').ok_or("`[` without `]` around the title")?;
        title = Some(label(r.get(..end).unwrap_or("")));
        rest = r.get(end + 1..).unwrap_or("").trim_start();
    }
    let parent = match rest.strip_prefix("in") {
        Some(p) if p.starts_with(char::is_whitespace) => {
            let (pid, after) = id(p.trim_start());
            if pid.is_empty() || !after.trim().is_empty() {
                return Err(format!("expected a group's id after `in`, at `{}`", clip(p)));
            }
            Some(pid.to_string())
        }
        _ if rest.is_empty() => None,
        _ => return Err(format!("unexpected `{}`", clip(rest))),
    };
    Ok((icon, title, parent))
}

fn statement(a: &mut Architecture, line: &str) -> Result<(), String> {
    let (first, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(f, r)| (f, r.trim()));
    let group_of = |a: &Architecture, p: Option<String>| -> Result<Option<usize>, String> {
        match p {
            None => Ok(None),
            Some(p) => a
                .groups
                .iter()
                .position(|g| g.id == p)
                .map(Some)
                .ok_or_else(|| format!("no group `{}` (a group is declared before what is in it)", clip(&p))),
        }
    };
    match first {
        "group" | "service" | "junction" => {
            let (name, after) = id(rest);
            if name.is_empty() {
                return Err(format!("`{first}` needs an id"));
            }
            if a.groups.iter().any(|g| g.id == name) || a.services.iter().any(|s| s.id == name) {
                return Err(format!("`{}` is declared twice", clip(name)));
            }
            if a.groups.len() + a.services.len() >= MAX_NODES {
                return Err(format!("an architecture diagram has at most {MAX_NODES} services and groups"));
            }
            let (icon, title, parent) = parts(after)?;
            let parent = group_of(a, parent)?;
            if first == "group" {
                let depth = std::iter::successors(parent, |g| a.groups.get(*g).and_then(|g| g.parent)).take(MAX_DEPTH + 1).count();
                if depth >= MAX_DEPTH {
                    return Err(format!("groups nest at most {MAX_DEPTH} deep"));
                }
                a.groups.push(Group { id: name.to_string(), icon, title: title.unwrap_or_default(), parent });
            } else {
                let junction = first == "junction";
                a.services.push(Service {
                    id: name.to_string(),
                    icon,
                    title: if junction { String::new() } else { title.unwrap_or_else(|| label(name)) },
                    group: parent,
                    junction,
                });
            }
            Ok(())
        }
        "title" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" => Ok(()),
        _ => link(a, line),
    }
}

/// `a:R --> L:b`, `a{group}:B -- T:b`, `a:R <-[label]-> L:b`.
fn link(a: &mut Architecture, line: &str) -> Result<(), String> {
    let bad = || format!("expected a service, a group or a link (`a:R --> L:b`) at `{}`", clip(line));
    let (left, rest) = line.split_once(':').ok_or_else(bad)?;
    let (right_part, right) = rest.rsplit_once(':').ok_or_else(bad)?;
    let mut chars = right_part.trim().chars();
    let from_side = chars.next().and_then(Side::parse).ok_or_else(bad)?;
    let to_side = chars.next_back().and_then(Side::parse).ok_or_else(bad)?;
    let middle = chars.as_str().trim();
    let tail = middle.starts_with('<');
    let head = middle.ends_with('>');
    let inner = middle.trim_start_matches('<').trim_end_matches('>');
    let inner = inner.strip_prefix('-').and_then(|m| m.strip_suffix('-')).ok_or_else(bad)?;
    let label_text = match inner.strip_prefix('[').and_then(|m| m.strip_suffix(']')) {
        Some(t) => label(t),
        None if inner.chars().all(|c| c == '-') => String::new(),
        None => return Err(bad()),
    };
    let find = |raw: &str| -> Result<usize, String> {
        let name = raw.trim().trim_end_matches("{group}").trim();
        a.services.iter().position(|s| s.id == name).ok_or_else(|| format!("no service or junction `{}`", clip(name)))
    };
    let (from, to) = (find(left)?, find(right)?);
    if a.links.len() >= MAX_EDGES {
        return Err(format!("an architecture diagram has at most {MAX_EDGES} links"));
    }
    a.links.push(Link { from, from_side, to, to_side, tail, head, label: label_text });
    Ok(())
}

/// Size of an icon, points.
const ICON: f32 = 48.0;
/// Space a link leaves its side straight before it turns.
const STUB: f32 = 14.0;
/// Room around a group's members.
const GROUP_PAD: f32 = 14.0;

/// Grid places for the services: each link puts its far end a step beyond the side it leaves
/// from, a place already taken pushing on further that way.
fn grid(a: &Architecture) -> Vec<(i32, i32)> {
    let n = a.services.len();
    let mut at: Vec<Option<(i32, i32)>> = vec![None; n];
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    let mut by: HashMap<usize, Vec<(usize, (i32, i32))>> = HashMap::new();
    for l in &a.links {
        // Where `to` is from `from`: towards the side it leaves, and away from the side it reaches.
        let (fs, ts) = (l.from_side.step(), l.to_side.step());
        let d = ((fs.0 - ts.0).signum(), (fs.1 - ts.1).signum());
        let d = if d == (0, 0) { (0, 1) } else { d };
        by.entry(l.from).or_default().push((l.to, d));
        by.entry(l.to).or_default().push((l.from, (-d.0, -d.1)));
    }
    let bound = i32::try_from(n).unwrap_or(i32::MAX).saturating_mul(2).saturating_add(2);
    let mut next_col = 0i32;
    for root in 0..n {
        if at.get(root).is_some_and(Option::is_some) {
            continue;
        }
        // A further part starts right of everything placed.
        let start = (next_col, 0);
        let place = |i: usize, mut p: (i32, i32), d: (i32, i32), at: &mut Vec<Option<(i32, i32)>>, taken: &mut HashSet<(i32, i32)>| {
            let d = if d == (0, 0) { (1, 0) } else { d };
            let mut tries = 0;
            while taken.contains(&p) && tries < bound {
                p = (p.0 + d.0, p.1 + d.1);
                tries += 1;
            }
            taken.insert(p);
            if let Some(s) = at.get_mut(i) {
                *s = Some(p);
            }
        };
        place(root, start, (1, 0), &mut at, &mut taken);
        let mut queue = VecDeque::from([root]);
        while let Some(i) = queue.pop_front() {
            let Some(p) = at.get(i).copied().flatten() else { continue };
            for &(j, d) in by.get(&i).map(Vec::as_slice).unwrap_or(&[]) {
                if at.get(j).is_some_and(Option::is_none) {
                    place(j, (p.0 + d.0, p.1 + d.1), d, &mut at, &mut taken);
                    queue.push_back(j);
                }
            }
        }
        next_col = taken.iter().map(|p| p.0).max().unwrap_or(0) + 2;
    }
    at.into_iter().map(|p| p.unwrap_or((0, 0))).collect()
}

pub(super) fn draw(a: &Architecture, lookup: IconLookup) -> DiagramDrawing {
    let n = a.services.len();
    if n == 0 {
        return super::layout::message_box(&["Empty architecture diagram", "Add a service, e.g. `service db(database)[Database]`."], None);
    }
    let places = grid(a);
    let (min_c, min_r) = places.iter().fold((i32::MAX, i32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    let cols = places.iter().map(|p| p.0 - min_c).max().unwrap_or(0) + 1;
    let rows = places.iter().map(|p| p.1 - min_r).max().unwrap_or(0) + 1;
    // Each column as wide as its widest title, each row as tall as its tallest.
    let (cols, rows) = (usize::try_from(cols).unwrap_or(1).min(4 * MAX_NODES), usize::try_from(rows).unwrap_or(1).min(4 * MAX_NODES));
    let mut col_w = vec![ICON + 48.0; cols];
    let mut row_h = vec![ICON + 56.0; rows];
    for (s, p) in a.services.iter().zip(&places) {
        let (c, r) = (usize::try_from(p.0 - min_c).unwrap_or(0), usize::try_from(p.1 - min_r).unwrap_or(0));
        let (_, tw, th) = measure(&s.title);
        if let Some(w) = col_w.get_mut(c) {
            *w = w.max(tw + 40.0);
        }
        if let Some(h) = row_h.get_mut(r) {
            *h = h.max(ICON + th + 48.0);
        }
    }
    let starts = |sizes: &[f32]| -> Vec<f32> {
        sizes
            .iter()
            .scan(MARGIN + 40.0, |acc, s| {
                let at = *acc;
                *acc += s;
                Some(at)
            })
            .collect()
    };
    let (xs, ys) = (starts(&col_w), starts(&row_h));
    // Each service's icon box and title box.
    let boxes: Vec<([f32; 4], [f32; 4])> = a
        .services
        .iter()
        .zip(&places)
        .map(|(s, p)| {
            let (c, r) = (usize::try_from(p.0 - min_c).unwrap_or(0), usize::try_from(p.1 - min_r).unwrap_or(0));
            let cx = xs.get(c).copied().unwrap_or(0.0) + col_w.get(c).copied().unwrap_or(0.0) / 2.0;
            let cy = ys.get(r).copied().unwrap_or(0.0) + 30.0 + ICON / 2.0;
            let size = if s.junction { 8.0 } else { ICON };
            let icon = [cx - size / 2.0, cy - size / 2.0, size, size];
            let (_, tw, th) = measure(&s.title);
            let title = [cx - tw / 2.0 - 4.0, cy + ICON / 2.0 + 4.0, tw + 8.0, if s.title.is_empty() { 0.0 } else { th }];
            (icon, title)
        })
        .collect();
    let mut items = Vec::new();
    let mut extent = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    let mut grow = |r: [f32; 4]| {
        extent = [extent[0].min(r[0]), extent[1].min(r[1]), extent[2].max(r[0] + r[2]), extent[3].max(r[1] + r[3])];
    };
    // Groups: deepest first, each around its services and the groups in it; drawn outer first.
    let depth = |g: usize| std::iter::successors(Some(g), |g| a.groups.get(*g).and_then(|x| x.parent)).take(MAX_DEPTH + 1).count();
    let mut order: Vec<usize> = (0..a.groups.len()).collect();
    order.sort_by_key(|g| std::cmp::Reverse(depth(*g)));
    let mut group_box: Vec<Option<[f32; 4]>> = vec![None; a.groups.len()];
    for &g in &order {
        let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        let mut take = |r: [f32; 4]| b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[0] + r[2]), b[3].max(r[1] + r[3])];
        for (s, (icon, title)) in a.services.iter().zip(&boxes) {
            if s.group == Some(g) {
                take(*icon);
                take(*title);
            }
        }
        for (k, inner) in a.groups.iter().enumerate() {
            if inner.parent == Some(g)
                && let Some(Some(r)) = group_box.get(k)
            {
                take(*r);
            }
        }
        if b.iter().all(|v| v.is_finite()) {
            let title_h = SIZE * LINE + 10.0;
            let r = [b[0] - GROUP_PAD, b[1] - GROUP_PAD - title_h, b[2] - b[0] + 2.0 * GROUP_PAD, b[3] - b[1] + 2.0 * GROUP_PAD + title_h];
            if let Some(slot) = group_box.get_mut(g) {
                *slot = Some(r);
            }
        }
    }
    order.reverse();
    for &g in &order {
        let (Some(Some(r)), Some(group)) = (group_box.get(g), a.groups.get(g)) else { continue };
        let r = *r;
        grow(r);
        items.push(GraphicItem::Shape {
            rect: r,
            kind: ShapeKind::Rectangle,
            fill: Some(crate::props::Rgb(0xFB, 0xFC, 0xFE)),
            stroke: None,
            stroke_width: 0.0,
        });
        let corners = [(r[0], r[1]), (r[0] + r[2], r[1]), (r[0] + r[2], r[1] + r[3]), (r[0], r[1] + r[3]), (r[0], r[1])];
        path(&mut items, dashes(&corners, 5.0, 3.0), None, Some(GROUP_LINE), 1.2);
        let icon_at = [r[0] + 6.0, r[1] + 5.0, 16.0, 16.0];
        let mut left = r[0] + 8.0;
        if let Some(icon) = &group.icon {
            icons::draw(&mut items, icon, icon_at, lookup);
            left += 20.0;
        }
        let title = group.title.as_str();
        let tw = text_w(title) + 8.0;
        text(&mut items, [left, r[1] + 4.0, tw, SIZE * LINE + 2.0], title, true);
    }
    // Links: out of each end's side, straight for a little, then a turn to meet the other.
    let side_point = |i: usize, side: Side| -> (f32, f32) {
        let Some((icon, title)) = boxes.get(i) else { return (0.0, 0.0) };
        let (cx, cy) = (icon[0] + icon[2] / 2.0, icon[1] + icon[3] / 2.0);
        if a.services.get(i).is_some_and(|s| s.junction) {
            return (cx, cy);
        }
        match side {
            Side::Left => (icon[0], cy),
            Side::Right => (icon[0] + icon[2], cy),
            Side::Top => (cx, icon[1]),
            Side::Bottom => (cx, (title[1] + title[3]).max(icon[1] + icon[3])),
        }
    };
    for l in &a.links {
        let (p0, p3) = (side_point(l.from, l.from_side), side_point(l.to, l.to_side));
        let (s0, s3) = (l.from_side.step(), l.to_side.step());
        let p1 = (p0.0 + s0.0 as f32 * STUB, p0.1 + s0.1 as f32 * STUB);
        let p2 = (p3.0 + s3.0 as f32 * STUB, p3.1 + s3.1 as f32 * STUB);
        let corner = if s0.0 != 0 { (p2.0, p1.1) } else { (p1.0, p2.1) };
        let mut pts = vec![p0, p1, corner, p2, p3];
        pts.dedup_by(|b, a| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        draw_link(&mut items, &pts, Stroke::Solid, if l.head { Head::Arrow } else { Head::None }, if l.tail { Head::Arrow } else { Head::None });
        if !l.label.is_empty() {
            let mid = ((p1.0 + p2.0) / 2.0, (p1.1 + p2.1) / 2.0);
            let (_, lw, lh) = measure(&l.label);
            let rect = [mid.0 - lw / 2.0 - 3.0, mid.1 - lh - 2.0, lw + 6.0, lh];
            items.push(GraphicItem::Shape { rect, kind: ShapeKind::Rectangle, fill: Some(super::layout::WHITE), stroke: None, stroke_width: 0.0 });
            text(&mut items, rect, &l.label, false);
        }
    }
    // Services over the links' ends.
    for (s, (icon, title)) in a.services.iter().zip(&boxes) {
        grow(*icon);
        if s.junction {
            items.push(GraphicItem::Shape { rect: *icon, kind: ShapeKind::Ellipse, fill: Some(LINK), stroke: Some(LINK), stroke_width: 1.0 });
            continue;
        }
        icons::draw(&mut items, s.icon.as_deref().unwrap_or(""), *icon, lookup);
        if !s.title.is_empty() {
            grow(*title);
            text(&mut items, *title, &s.title, false);
        }
    }
    // Moved so the drawing starts at the margin.
    let (dx, dy) = (MARGIN - extent[0], MARGIN - extent[1]);
    let (dx, dy) = if dx.is_finite() && dy.is_finite() { (dx, dy) } else { (0.0, 0.0) };
    for it in &mut items {
        shift(it, dx, dy);
    }
    let w = (extent[2] - extent[0]).max(1.0) + 2.0 * MARGIN;
    let h = (extent[3] - extent[1]).max(1.0) + 2.0 * MARGIN;
    DiagramDrawing { items, w: if w.is_finite() { w } else { 1.0 }, h: if h.is_finite() { h } else { 1.0 }, error: None }
}

fn shift(it: &mut GraphicItem, dx: f32, dy: f32) {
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
