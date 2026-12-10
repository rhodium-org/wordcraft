//! `stateDiagram` / `stateDiagram-v2`: states and transitions, laid out as a flowchart.
//!
//! A state is a rounded box; `[*]` is the start (a dot) where a transition leaves it and the end
//! (a ringed dot) where one arrives, one of each in every composite state. `<<choice>>` is a
//! diamond, `<<fork>>` and `<<join>>` a bar. A composite state (`state X { … }`) is a box
//! around its states; a transition to or from it goes to its first state. Notes and styling are
//! kept in the source and not drawn.

use std::collections::HashMap;

use super::{Direction, Edge, Flow, Head, MAX_DEPTH, MAX_EDGES, MAX_NODES, Node, NodeShape, ParseError, Stroke, Subgraph, clip, label};

/// The diagram as read, by the ids the source uses; made a [`Flow`] at the end, when it is known
/// which states are composite.
#[derive(Default)]
struct Build {
    direction: Option<Direction>,
    /// States in the order first named: id, label, outline.
    states: Vec<(String, String, NodeShape)>,
    index: HashMap<String, usize>,
    edges: Vec<(String, String, String)>,
    /// Composite states: id, title, and the states inside (nested ones' too).
    composites: Vec<(String, String, Vec<String>)>,
    /// The composites open now, by index into `composites`.
    open: Vec<usize>,
}

impl Build {
    /// The id `[*]` stands for here: the start or end of the composite open now.
    fn star(&self, end: bool) -> String {
        let scope = self.open.last().and_then(|i| self.composites.get(*i)).map_or("", |c| c.0.as_str());
        format!("[*]{}{scope}", if end { "end" } else { "start" })
    }

    fn state(&mut self, id: &str, shape: Option<NodeShape>) -> Result<(), String> {
        if !self.index.contains_key(id) {
            if self.states.len() >= MAX_NODES {
                return Err(format!("a state diagram has at most {MAX_NODES} states"));
            }
            let (text, default) = if id.starts_with("[*]start") {
                (String::new(), NodeShape::Start)
            } else if id.starts_with("[*]end") {
                (String::new(), NodeShape::End)
            } else {
                (label(id), NodeShape::Round)
            };
            self.index.insert(id.to_string(), self.states.len());
            self.states.push((id.to_string(), text, default));
        }
        if let Some(s) = self.index.get(id).and_then(|i| self.states.get_mut(*i))
            && let Some(shape) = shape
        {
            s.2 = shape;
        }
        for &c in &self.open {
            if let Some(comp) = self.composites.get_mut(c)
                && !comp.2.iter().any(|s| s == id)
            {
                comp.2.push(id.to_string());
            }
        }
        Ok(())
    }

    fn describe(&mut self, id: &str, text: String) -> Result<(), String> {
        if let Some(c) = self.composites.iter_mut().find(|c| c.0 == id) {
            c.1 = text;
            return Ok(());
        }
        self.state(id, None)?;
        if let Some(s) = self.index.get(id).and_then(|i| self.states.get_mut(*i)) {
            s.1 = text;
        }
        Ok(())
    }

    fn finish(self) -> Flow {
        let composite = |id: &str| self.composites.iter().position(|c| c.0 == id);
        // A composite is not a state of its own: its box stands for it.
        let mut nodes = Vec::new();
        let mut at: HashMap<&str, usize> = HashMap::new();
        for (id, text, shape) in &self.states {
            if composite(id).is_none() {
                at.insert(id.as_str(), nodes.len());
                nodes.push(Node::new(id, text.clone(), *shape));
            }
        }
        // A transition into a composite goes to its first state, one out of it leaves its last
        // (not its start or end dot, where there are others).
        let resolve = |id: &str, out: bool| -> Option<usize> {
            let Some(c) = composite(id) else { return at.get(id).copied() };
            let inside: Vec<usize> = self.composites.get(c)?.2.iter().filter_map(|s| at.get(s.as_str()).copied()).collect();
            let real = |i: &&usize| nodes.get(**i).is_some_and(|n: &Node| !matches!(n.shape, NodeShape::Start | NodeShape::End));
            if out { inside.iter().rev().find(real).or(inside.last()).copied() } else { inside.first().copied() }
        };
        let edges = self
            .edges
            .iter()
            .filter_map(|(a, b, text)| {
                Some(Edge {
                    from: resolve(a, true)?,
                    to: resolve(b, false)?,
                    label: text.clone(),
                    stroke: Stroke::Solid,
                    head: Head::Arrow,
                    tail: Head::None,
                    tail_label: String::new(),
                    head_label: String::new(),
                })
            })
            .collect();
        // Depth: how many composites hold this one.
        let depth = |id: &str| self.composites.iter().filter(|c| c.0 != id && c.2.iter().any(|s| s == id)).count();
        let subgraphs = self
            .composites
            .iter()
            .map(|(id, title, inside)| Subgraph {
                title: if title.is_empty() { label(id) } else { title.clone() },
                nodes: inside.iter().filter_map(|s| at.get(s.as_str()).copied()).collect(),
                depth: depth(id),
            })
            .collect();
        Flow { direction: self.direction.unwrap_or_default(), nodes, edges, subgraphs }
    }
}

/// `"Description" as Id`, or `Id`.
fn named(s: &str) -> (String, Option<String>) {
    match s.split_once(" as ") {
        Some((desc, id)) if desc.trim().starts_with('"') => (id.trim().to_string(), Some(label(desc))),
        _ => (s.trim().to_string(), None),
    }
}

/// An id as written, without styling (`:::class`).
fn id_of(s: &str) -> Result<String, String> {
    let s = s.split(":::").next().unwrap_or("").trim();
    if s.is_empty() || s.contains(char::is_whitespace) || s.chars().any(char::is_control) {
        return Err(format!("expected a state at `{}`", clip(s)));
    }
    Ok(s.to_string())
}

pub(super) fn parse(lines: impl Iterator<Item = (usize, String)>) -> Result<Flow, ParseError> {
    let mut b = Build::default();
    let mut in_note = false;
    let mut last = 1;
    for (no, line) in lines {
        last = no;
        if in_note {
            in_note = line != "end note";
            continue;
        }
        statement(&mut b, &mut in_note, &line).map_err(|message| ParseError { line: no, message })?;
    }
    if !b.open.is_empty() {
        return Err(ParseError { line: last, message: "a composite state has no closing `}`".into() });
    }
    Ok(b.finish())
}

fn statement(b: &mut Build, in_note: &mut bool, line: &str) -> Result<(), String> {
    let first = line.split_whitespace().next().unwrap_or("");
    match first {
        "}" if line == "}" => b.open.pop().map(|_| ()).ok_or_else(|| "`}` without a composite state to close".to_string()),
        "--" if line == "--" => Ok(()),
        "direction" => {
            let d = line.get("direction".len()..).unwrap_or("").trim();
            b.direction = Some(Direction::parse(d).ok_or_else(|| format!("unknown direction `{}`: TB, BT, LR or RL", clip(d)))?);
            Ok(())
        }
        "note" => {
            // `note right of S : text` is one line; without `:` the note runs to `end note`.
            *in_note = !line.contains(':');
            Ok(())
        }
        "classDef" | "class" | "style" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" | "hide" | "scale" => Ok(()),
        "state" => {
            let rest = line.get("state".len()..).unwrap_or("").trim();
            if let Some(inner) = rest.strip_suffix('{') {
                if b.open.len() >= MAX_DEPTH {
                    return Err(format!("composite states nest at most {MAX_DEPTH} deep"));
                }
                let (id, desc) = named(inner);
                let id = id_of(&id)?;
                // It is inside the ones open now.
                for &c in &b.open {
                    if let Some(comp) = b.composites.get_mut(c) {
                        comp.2.push(id.clone());
                    }
                }
                b.composites.push((id, desc.unwrap_or_default(), Vec::new()));
                b.open.push(b.composites.len() - 1);
                return Ok(());
            }
            if let Some((id, kind)) = rest.split_once("<<") {
                let shape = match kind.trim_end_matches(">>").trim() {
                    "choice" => NodeShape::Diamond,
                    "fork" | "join" => NodeShape::Bar,
                    other => return Err(format!("unknown kind of state `<<{}>>`: choice, fork or join", clip(other))),
                };
                let id = id_of(id)?;
                b.state(&id, Some(shape))?;
                return b.describe(&id, String::new());
            }
            let (id, desc) = named(rest);
            let id = id_of(&id)?;
            b.state(&id, None)?;
            match desc {
                Some(d) => b.describe(&id, d),
                None => Ok(()),
            }
        }
        _ => transition_or_state(b, line),
    }
}

fn transition_or_state(b: &mut Build, line: &str) -> Result<(), String> {
    if let Some((left, right)) = line.split_once("-->") {
        let (right, text) = right.split_once(':').map_or((right, ""), |(r, t)| (r, t));
        let from = match left.trim() {
            "[*]" => b.star(false),
            s => id_of(s)?,
        };
        let to = match right.trim() {
            "[*]" => b.star(true),
            s => id_of(s)?,
        };
        for id in [&from, &to] {
            if b.composites.iter().all(|c| c.0 != *id) {
                b.state(id, None)?;
            }
        }
        if b.edges.len() >= MAX_EDGES {
            return Err(format!("a state diagram has at most {MAX_EDGES} transitions"));
        }
        b.edges.push((from, to, label(text)));
        return Ok(());
    }
    if let Some((id, desc)) = line.split_once(':') {
        let id = id_of(id)?;
        return b.describe(&id, label(desc));
    }
    let id = id_of(line)?;
    b.state(&id, None)
}
