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
//! end sits beside the other. A group is laid out by itself, from the links among its own
//! members, and then takes one place, as big as everything in it, on the grid of the group it is
//! in (or of the diagram), so a group's box never runs into another's. Icons are WordCraft's own or an installed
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

/// The inside of a group's box.
const GROUP_FILL: crate::props::Rgb = crate::props::Rgb(0xFB, 0xFC, 0xFE);
/// Room between two columns or rows where one of them holds a group: links between groups turn
/// in it, clear of the groups' boxes.
const GUTTER: f32 = 20.0;

/// A thing placed on a container's grid: a service, or a group with everything in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Unit {
    Service(usize),
    Group(usize),
}

/// A container's contents laid out, measured from its own top-left corner: the whole diagram's,
/// or a group's (its box included).
#[derive(Default)]
struct Block {
    w: f32,
    h: f32,
    /// Each service's icon box and title box.
    services: Vec<(usize, [f32; 4], [f32; 4])>,
    /// Each group's box.
    groups: Vec<(usize, [f32; 4])>,
    /// For a link between two units of which one is a group: the line it turns along, between
    /// their columns (an `x`, for a link that leaves sideways) or their rows (a `y`).
    channels: Vec<(usize, f32)>,
}

impl Block {
    fn shift(&mut self, a: &Architecture, dx: f32, dy: f32) {
        for (_, icon, title) in &mut self.services {
            *icon = [icon[0] + dx, icon[1] + dy, icon[2], icon[3]];
            *title = [title[0] + dx, title[1] + dy, title[2], title[3]];
        }
        for (_, r) in &mut self.groups {
            *r = [r[0] + dx, r[1] + dy, r[2], r[3]];
        }
        for (l, at) in &mut self.channels {
            *at += if a.links.get(*l).is_some_and(|l| l.from_side.step().0 == 0) { dy } else { dx };
        }
    }
}

/// What each container (the diagram, `None`, or a group) holds, and the links that join two of
/// its units: each link belongs to the innermost container both its ends are in.
struct Tree {
    services: HashMap<Option<usize>, Vec<usize>>,
    groups: HashMap<Option<usize>, Vec<usize>>,
    links: HashMap<Option<usize>, Vec<(usize, Unit, Unit)>>,
}

impl Tree {
    fn of(a: &Architecture) -> Tree {
        let mut t = Tree { services: HashMap::new(), groups: HashMap::new(), links: HashMap::new() };
        for (i, s) in a.services.iter().enumerate() {
            t.services.entry(s.group).or_default().push(i);
        }
        for (g, group) in a.groups.iter().enumerate() {
            t.groups.entry(group.parent).or_default().push(g);
        }
        // A service's units from the outside in: each group around it, then the service itself.
        let chain = |i: usize| -> Vec<Unit> {
            let first = a.services.get(i).and_then(|s| s.group);
            let mut groups: Vec<Unit> =
                std::iter::successors(first, |g| a.groups.get(*g).and_then(|x| x.parent)).take(MAX_DEPTH + 1).map(Unit::Group).collect();
            groups.reverse();
            groups.push(Unit::Service(i));
            groups
        };
        for (n, l) in a.links.iter().enumerate() {
            let (from, to) = (chain(l.from), chain(l.to));
            let shared = from.iter().zip(&to).take_while(|(x, y)| x == y).count();
            let container = match shared.checked_sub(1).and_then(|k| from.get(k)) {
                Some(Unit::Group(g)) => Some(*g),
                Some(Unit::Service(_)) => continue,
                None => None,
            };
            if let (Some(x), Some(y)) = (from.get(shared), to.get(shared)) {
                t.links.entry(container).or_default().push((n, *x, *y));
            }
        }
        t
    }
}

/// Grid places for `n` units: each link (`from`, `to`, the step from one to the other) puts its
/// far end a step beyond the side it leaves from; where that place is taken, the next free one
/// beside it, so a link does not run through the unit already there.
fn grid(n: usize, edges: &[(usize, usize, (i32, i32))]) -> Vec<(i32, i32)> {
    let mut at: Vec<Option<(i32, i32)>> = vec![None; n];
    let mut taken: HashSet<(i32, i32)> = HashSet::new();
    let mut by: HashMap<usize, Vec<(usize, (i32, i32))>> = HashMap::new();
    for &(from, to, d) in edges {
        by.entry(from).or_default().push((to, d));
        by.entry(to).or_default().push((from, (-d.0, -d.1)));
    }
    let bound = i32::try_from(n).unwrap_or(i32::MAX).saturating_add(2);
    let mut next_col = 0i32;
    for root in 0..n {
        if at.get(root).is_some_and(Option::is_some) {
            continue;
        }
        // A further part starts right of everything placed.
        let start = (next_col, 0);
        let place = |i: usize, p: (i32, i32), d: (i32, i32), at: &mut Vec<Option<(i32, i32)>>, taken: &mut HashSet<(i32, i32)>| {
            // Beside the place wanted: across the way the link runs (right of it, or below it).
            let across = if d.0 == 0 { (1, 0) } else { (0, 1) };
            let p = (0..bound).map(|k| (p.0 + across.0 * k, p.1 + across.1 * k)).find(|q| !taken.contains(q)).unwrap_or(p);
            taken.insert(p);
            if let Some(s) = at.get_mut(i) {
                *s = Some(p);
            }
        };
        place(root, start, (0, 1), &mut at, &mut taken);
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

/// `container`'s units laid out on a grid of their own, each group a unit as big as everything
/// in it, so a group's box holds its own members and no one else's. `None` for a group with
/// nothing to draw in it.
fn lay(a: &Architecture, tree: &Tree, container: Option<usize>, depth: usize) -> Option<Block> {
    if depth > MAX_DEPTH + 1 {
        return None;
    }
    // The units, each with its own block: a service's is its cell.
    let mut units: Vec<(Unit, Block)> = Vec::new();
    for &i in tree.services.get(&container).map(Vec::as_slice).unwrap_or(&[]) {
        let Some(s) = a.services.get(i) else { continue };
        let (_, tw, th) = measure(&s.title);
        units.push((Unit::Service(i), Block { w: (ICON + 48.0).max(tw + 40.0), h: (ICON + 56.0).max(ICON + th + 48.0), ..Block::default() }));
    }
    for &g in tree.groups.get(&container).map(Vec::as_slice).unwrap_or(&[]) {
        if let Some(b) = lay(a, tree, Some(g), depth + 1) {
            units.push((Unit::Group(g), b));
        }
    }
    if units.is_empty() {
        return None;
    }
    let index: HashMap<Unit, usize> = units.iter().enumerate().map(|(k, (u, _))| (*u, k)).collect();
    let links = tree.links.get(&container).map(Vec::as_slice).unwrap_or(&[]);
    let edges: Vec<(usize, usize, (i32, i32))> = links
        .iter()
        .filter_map(|(n, from, to)| {
            let l = a.links.get(*n)?;
            // Where `to` is from `from`: towards the side it leaves, and away from the side it reaches.
            let (fs, ts) = (l.from_side.step(), l.to_side.step());
            let d = ((fs.0 - ts.0).signum(), (fs.1 - ts.1).signum());
            Some((*index.get(from)?, *index.get(to)?, if d == (0, 0) { (0, 1) } else { d }))
        })
        .collect();
    let places = grid(units.len(), &edges);
    let (min_c, min_r) = places.iter().fold((i32::MAX, i32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    let cell = |p: &(i32, i32)| (usize::try_from(p.0 - min_c).unwrap_or(0), usize::try_from(p.1 - min_r).unwrap_or(0));
    let cols = places.iter().map(|p| cell(p).0).max().unwrap_or(0).min(4 * MAX_NODES) + 1;
    let rows = places.iter().map(|p| cell(p).1).max().unwrap_or(0).min(4 * MAX_NODES) + 1;
    // Each column as wide as its widest unit, each row as tall as its tallest.
    let mut col_w = vec![ICON + 48.0; cols];
    let mut row_h = vec![ICON + 56.0; rows];
    let (mut col_group, mut row_group) = (vec![false; cols], vec![false; rows]);
    for ((unit, block), p) in units.iter().zip(&places) {
        let (c, r) = cell(p);
        if let Some(w) = col_w.get_mut(c) {
            *w = w.max(block.w);
        }
        if let Some(h) = row_h.get_mut(r) {
            *h = h.max(block.h);
        }
        if matches!(unit, Unit::Group(_)) {
            if let Some(x) = col_group.get_mut(c) {
                *x = true;
            }
            if let Some(x) = row_group.get_mut(r) {
                *x = true;
            }
        }
    }
    // Where each column and row starts, with a gutter beside one that holds a group.
    let starts = |sizes: &[f32], group: &[bool]| -> Vec<f32> {
        let mut at = Vec::with_capacity(sizes.len());
        let mut acc = 0.0;
        for (k, s) in sizes.iter().enumerate() {
            if k > 0 && (group.get(k) == Some(&true) || group.get(k - 1) == Some(&true)) {
                acc += GUTTER;
            }
            at.push(acc);
            acc += s;
        }
        at
    };
    let (xs, ys) = (starts(&col_w, &col_group), starts(&row_h, &row_group));
    let mut out = Block::default();
    let mut cells: HashMap<Unit, (usize, usize)> = HashMap::new();
    for ((unit, mut block), p) in units.into_iter().zip(&places) {
        let (c, r) = cell(p);
        cells.insert(unit, (c, r));
        let (x, y) = (xs.get(c).copied().unwrap_or(0.0), ys.get(r).copied().unwrap_or(0.0));
        let w = col_w.get(c).copied().unwrap_or(0.0);
        match unit {
            Unit::Service(i) => {
                let Some(s) = a.services.get(i) else { continue };
                let (cx, cy) = (x + w / 2.0, y + 30.0 + ICON / 2.0);
                let size = if s.junction { 8.0 } else { ICON };
                let icon = [cx - size / 2.0, cy - size / 2.0, size, size];
                let (_, tw, th) = measure(&s.title);
                let title = [cx - tw / 2.0 - 4.0, cy + ICON / 2.0 + 4.0, tw + 8.0, if s.title.is_empty() { 0.0 } else { th }];
                out.services.push((i, icon, title));
            }
            Unit::Group(_) => {
                // In the middle of its column, at the top of its row.
                block.shift(a, x + (w - block.w) / 2.0, y);
                out.services.append(&mut block.services);
                out.groups.append(&mut block.groups);
                out.channels.append(&mut block.channels);
            }
        }
    }
    // A link to or from a group turns in the gutter beside the unit it leaves.
    for (n, from, to) in links {
        if !matches!(from, Unit::Group(_)) && !matches!(to, Unit::Group(_)) {
            continue;
        }
        let (Some(l), Some(&(c, r))) = (a.links.get(*n), cells.get(from)) else { continue };
        let (x, y) = (xs.get(c).copied().unwrap_or(0.0), ys.get(r).copied().unwrap_or(0.0));
        let (w, h) = (col_w.get(c).copied().unwrap_or(0.0), row_h.get(r).copied().unwrap_or(0.0));
        out.channels.push((
            *n,
            match l.from_side {
                Side::Left => x - GUTTER / 2.0,
                Side::Right => x + w + GUTTER / 2.0,
                Side::Top => y - GUTTER / 2.0,
                Side::Bottom => y + h + GUTTER / 2.0,
            },
        ));
    }
    out.w = xs.last().copied().unwrap_or(0.0) + col_w.last().copied().unwrap_or(0.0);
    out.h = ys.last().copied().unwrap_or(0.0) + row_h.last().copied().unwrap_or(0.0);
    let Some(g) = container else { return Some(out) };
    // A group: its box around what is in it, with room for its title, and the block is the box.
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    let mut take = |r: &[f32; 4]| b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[0] + r[2]), b[3].max(r[1] + r[3])];
    for (_, icon, title) in &out.services {
        take(icon);
        take(title);
    }
    for (_, r) in &out.groups {
        take(r);
    }
    if !b.iter().all(|v| v.is_finite()) {
        return None;
    }
    let group = a.groups.get(g)?;
    let title_h = SIZE * LINE + 10.0;
    let title_w = text_w(&group.title) + 24.0 + if group.icon.is_some() { 20.0 } else { 0.0 };
    let w = (b[2] - b[0] + 2.0 * GROUP_PAD).max(title_w);
    let h = b[3] - b[1] + 2.0 * GROUP_PAD + title_h;
    // The contents in the middle of a box widened for its title.
    let left = b[0] - (w - (b[2] - b[0])) / 2.0;
    out.shift(a, -left, -(b[1] - GROUP_PAD - title_h));
    out.groups.push((g, [0.0, 0.0, w, h]));
    out.w = w;
    out.h = h;
    Some(out)
}

pub(super) fn draw(a: &Architecture, lookup: IconLookup) -> DiagramDrawing {
    let n = a.services.len();
    if n == 0 {
        return super::layout::message_box(&["Empty architecture diagram", "Add a service, e.g. `service db(database)[Database]`."], None);
    }
    let tree = Tree::of(a);
    let placed = lay(a, &tree, None, 0).unwrap_or_default();
    // Each service's icon box and title box.
    let mut boxes: Vec<([f32; 4], [f32; 4])> = vec![([0.0; 4], [0.0; 4]); n];
    for (i, icon, title) in &placed.services {
        if let Some(slot) = boxes.get_mut(*i) {
            *slot = (*icon, *title);
        }
    }
    let channels: HashMap<usize, f32> = placed.channels.iter().copied().collect();
    let mut items = Vec::new();
    let mut extent = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    let mut grow = |r: [f32; 4]| {
        extent = [extent[0].min(r[0]), extent[1].min(r[1]), extent[2].max(r[0] + r[2]), extent[3].max(r[1] + r[3])];
    };
    // Groups, outer first.
    let depth = |g: usize| std::iter::successors(Some(g), |g| a.groups.get(*g).and_then(|x| x.parent)).take(MAX_DEPTH + 1).count();
    let mut group_boxes = placed.groups.clone();
    group_boxes.sort_by_key(|(g, _)| depth(*g));
    for (g, r) in &group_boxes {
        if a.groups.get(*g).is_none() {
            continue;
        }
        let r = *r;
        grow(r);
        items.push(GraphicItem::Shape { rect: r, kind: ShapeKind::Rectangle, fill: Some(GROUP_FILL), stroke: None, stroke_width: 0.0 });
        let corners = [(r[0], r[1]), (r[0] + r[2], r[1]), (r[0] + r[2], r[1] + r[3]), (r[0], r[1] + r[3]), (r[0], r[1])];
        path(&mut items, dashes(&corners, 5.0, 3.0), None, Some(GROUP_LINE), 1.2);
    }
    // Each group's title, drawn after the links on a patch of the box's own colour: a link that
    // comes in from above passes behind the title, not through its letters.
    let titles = |items: &mut Vec<GraphicItem>| {
        for (g, r) in &group_boxes {
            let Some(group) = a.groups.get(*g) else { continue };
            let mut left = r[0] + 8.0;
            let tw = text_w(&group.title) + 8.0;
            let patch = [r[0] + 4.0, r[1] + 3.0, tw + 6.0 + if group.icon.is_some() { 20.0 } else { 0.0 }, SIZE * LINE + 4.0];
            items.push(GraphicItem::Shape { rect: patch, kind: ShapeKind::Rectangle, fill: Some(GROUP_FILL), stroke: None, stroke_width: 0.0 });
            if let Some(icon) = &group.icon {
                icons::draw(items, icon, [r[0] + 6.0, r[1] + 5.0, 16.0, 16.0], lookup);
                left += 20.0;
            }
            text(items, [left, r[1] + 4.0, tw, SIZE * LINE + 2.0], &group.title, true);
        }
    };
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
    // A link's line for the sides it leaves and enters by, and the long run its label sits on.
    let route = |n: usize, l: &Link, from_side: Side, to_side: Side| -> (Vec<(f32, f32)>, (f32, f32), (f32, f32)) {
        let (p0, p3) = (side_point(l.from, from_side), side_point(l.to, to_side));
        let (s0, s3) = (from_side.step(), to_side.step());
        let p1 = (p0.0 + s0.0 as f32 * STUB, p0.1 + s0.1 as f32 * STUB);
        let p2 = (p3.0 + s3.0 as f32 * STUB, p3.1 + s3.1 as f32 * STUB);
        match channels.get(&n) {
            // To or from a group: straight out to the gutter, along it, then in to the other end.
            Some(&at) => {
                let (run0, run1) = if s0.0 == 0 { ((p0.0, at), (p2.0, at)) } else { ((at, p0.1), (at, p2.1)) };
                (vec![p0, run0, run1, p2, p3], run0, run1)
            }
            None => {
                let corner = if s0.0 != 0 { (p2.0, p1.1) } else { (p1.0, p2.1) };
                (vec![p0, p1, corner, p2, p3], p1, p2)
            }
        }
    };
    // True where the line runs through a service that is not one of the link's ends.
    let blocked = |l: &Link, pts: &[(f32, f32)]| -> bool {
        pts.windows(2).any(|w| {
            let [(ax, ay), (bx, by)] = [w.first().copied().unwrap_or_default(), w.get(1).copied().unwrap_or_default()];
            let (x0, x1, y0, y1) = (ax.min(bx), ax.max(bx), ay.min(by), ay.max(by));
            boxes.iter().enumerate().any(|(k, (icon, title))| {
                k != l.from
                    && k != l.to
                    && [icon, title]
                        .iter()
                        .any(|r| r[2] > 0.0 && r[3] > 0.0 && x1 > r[0] + 1.0 && x0 < r[0] + r[2] - 1.0 && y1 > r[1] + 1.0 && y0 < r[1] + r[3] - 1.0)
            })
        })
    };
    const SIDES: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];
    for (n, l) in a.links.iter().enumerate() {
        // By the sides written, where that line is clear; else by another side of the end it
        // enters, then of the end it leaves (a link that turns in a gutter keeps the side it
        // leaves by, which is where its gutter is), so no link runs through a service.
        let mut tries = vec![(l.from_side, l.to_side)];
        tries.extend(SIDES.iter().filter(|s| **s != l.to_side).map(|s| (l.from_side, *s)));
        if !channels.contains_key(&n) {
            tries.extend(SIDES.iter().filter(|s| **s != l.from_side).flat_map(|f| SIDES.iter().map(move |t| (*f, *t))));
        }
        let written = route(n, l, l.from_side, l.to_side);
        let (mut pts, run0, run1) = tries.into_iter().map(|(f, t)| route(n, l, f, t)).find(|(pts, ..)| !blocked(l, pts)).unwrap_or(written);
        pts.dedup_by(|b, a| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        draw_link(&mut items, &pts, Stroke::Solid, if l.head { Head::Arrow } else { Head::None }, if l.tail { Head::Arrow } else { Head::None });
        if !l.label.is_empty() {
            let mid = ((run0.0 + run1.0) / 2.0, (run0.1 + run1.1) / 2.0);
            let (_, lw, lh) = measure(&l.label);
            let rect = [mid.0 - lw / 2.0 - 3.0, mid.1 - lh - 2.0, lw + 6.0, lh];
            items.push(GraphicItem::Shape { rect, kind: ShapeKind::Rectangle, fill: Some(super::layout::WHITE), stroke: None, stroke_width: 0.0 });
            text(&mut items, rect, &l.label, false);
        }
    }
    titles(&mut items);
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
