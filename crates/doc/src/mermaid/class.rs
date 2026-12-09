//! `classDiagram`: classes and their relations, laid out as a flowchart.
//!
//! A class is a box with its name (an annotation such as `<<interface>>` above it), its
//! attributes and its operations. Relations take UML's ends: a hollow triangle for inheritance
//! and realisation (`<|--`, `..|>`), a filled diamond for composition (`*--`), a hollow one for
//! aggregation (`o--`), an arrow for association and dependency (`-->`, `..>`); `..` is dashed.
//! Multiplicities (`"1" --> "*"`) are drawn at the ends, a label (`: text`) on the middle. A
//! namespace is a box around its classes. Notes, styling and links are kept and not drawn.

use std::collections::HashMap;

use super::{Direction, Edge, Flow, Head, MAX_DEPTH, MAX_EDGES, MAX_LABEL, MAX_NODES, Node, NodeShape, ParseError, Stroke, Subgraph, clip, label};

/// Most members one class keeps.
const MAX_MEMBERS: usize = 200;

#[derive(Default)]
struct Class {
    id: String,
    name: String,
    annotation: String,
    attributes: Vec<String>,
    operations: Vec<String>,
}

#[derive(Default)]
struct Build {
    flow: Flow,
    classes: Vec<Class>,
    index: HashMap<String, usize>,
    /// The namespaces open now, by index into `flow.subgraphs`.
    open: Vec<usize>,
    /// The class whose `{ … }` body is being read.
    body: Option<usize>,
}

/// `~T~` generics written as `<T>`.
fn generic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut opening = true;
    for c in s.chars() {
        if c == '~' {
            out.push(if opening { '<' } else { '>' });
            opening = !opening;
        } else {
            out.push(c);
        }
    }
    out
}

/// A class id as written: `Name`, `Name~T~`, without `["label"]` or `:::style`.
fn class_id(s: &str) -> Result<(String, Option<String>), String> {
    let s = s.split(":::").next().unwrap_or("").trim();
    let (id, shown) = match (s.find('['), s.ends_with(']')) {
        (Some(at), true) => (s.get(..at).unwrap_or(""), Some(label(s.get(at + 1..s.len() - 1).unwrap_or("")))),
        _ => (s, None),
    };
    let id = id.trim();
    let base = id.split('~').next().unwrap_or("");
    if base.is_empty() || !base.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$')) {
        return Err(format!("expected a class name at `{}`", clip(s)));
    }
    Ok((base.to_string(), shown.or_else(|| (id != base).then(|| label(&generic(id))))))
}

impl Build {
    fn class(&mut self, id: &str, shown: Option<String>) -> Result<usize, String> {
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                if self.classes.len() >= MAX_NODES {
                    return Err(format!("a class diagram has at most {MAX_NODES} classes"));
                }
                self.index.insert(id.to_string(), self.classes.len());
                self.classes.push(Class { id: id.to_string(), name: label(id), ..Class::default() });
                self.classes.len() - 1
            }
        };
        if let (Some(c), Some(shown)) = (self.classes.get_mut(i), shown) {
            c.name = shown;
        }
        for &s in &self.open {
            if let Some(sg) = self.flow.subgraphs.get_mut(s)
                && !sg.nodes.contains(&i)
            {
                sg.nodes.push(i);
            }
        }
        Ok(i)
    }

    fn member(&mut self, i: usize, m: &str) {
        let Some(c) = self.classes.get_mut(i) else { return };
        let m = m.trim();
        if m.is_empty() {
            return;
        }
        if let Some(a) = m.strip_prefix("<<").and_then(|a| a.strip_suffix(">>")) {
            c.annotation = label(a);
            return;
        }
        let text: String = generic(m).chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect();
        let list = if text.contains('(') { &mut c.operations } else { &mut c.attributes };
        if list.len() < MAX_MEMBERS {
            list.push(text);
        }
    }

    fn finish(mut self) -> Flow {
        self.flow.nodes = self
            .classes
            .into_iter()
            .map(|c| {
                let name = if c.annotation.is_empty() { c.name } else { format!("«{}»\n{}", c.annotation, c.name) };
                let mut n = Node::new(&c.id, name, NodeShape::Class);
                n.compartments = vec![c.attributes.join("\n"), c.operations.join("\n")];
                n
            })
            .collect();
        self.flow
    }
}

pub(super) fn parse(lines: impl Iterator<Item = (usize, String)>) -> Result<Flow, ParseError> {
    let mut b = Build::default();
    let mut last = 1;
    for (no, line) in lines {
        last = no;
        statement(&mut b, &line).map_err(|message| ParseError { line: no, message })?;
    }
    if b.body.is_some() || !b.open.is_empty() {
        return Err(ParseError { line: last, message: "a class or namespace has no closing `}`".into() });
    }
    Ok(b.finish())
}

fn statement(b: &mut Build, line: &str) -> Result<(), String> {
    if let Some(i) = b.body {
        // A class's body: members, then `}`.
        let (members, closed) = match line.strip_suffix('}') {
            Some(m) => (m, true),
            None => (line, false),
        };
        b.member(i, members);
        if closed {
            b.body = None;
        }
        return Ok(());
    }
    let first = line.split_whitespace().next().unwrap_or("");
    match first {
        "}" if line == "}" => b.open.pop().map(|_| ()).ok_or_else(|| "`}` without a namespace to close".to_string()),
        "direction" => {
            let d = line.get("direction".len()..).unwrap_or("").trim();
            b.flow.direction = Direction::parse(d).ok_or_else(|| format!("unknown direction `{}`: TB, BT, LR or RL", clip(d)))?;
            Ok(())
        }
        "note" | "cssClass" | "click" | "link" | "callback" | "style" | "classDef" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" => Ok(()),
        "namespace" => {
            let rest = line.get("namespace".len()..).unwrap_or("").trim();
            let name = rest.strip_suffix('{').ok_or("a namespace is `namespace Name {`")?.trim();
            if b.open.len() >= MAX_DEPTH {
                return Err(format!("namespaces nest at most {MAX_DEPTH} deep"));
            }
            b.open.push(b.flow.subgraphs.len());
            b.flow.subgraphs.push(Subgraph { title: label(name), nodes: Vec::new(), depth: b.open.len() - 1 });
            Ok(())
        }
        "class" => {
            let rest = line.get("class".len()..).unwrap_or("").trim();
            let (head, body) = match rest.split_once('{') {
                Some((h, body)) => (h, Some(body)),
                None => (rest, None),
            };
            let (id, shown) = class_id(head)?;
            let i = b.class(&id, shown)?;
            if let Some(body) = body {
                // `class A { +x }` on one line, or the body on the lines that follow.
                match body.strip_suffix('}') {
                    Some(members) => members.split(';').for_each(|m| b.member(i, m)),
                    None => {
                        b.member(i, body);
                        b.body = Some(i);
                    }
                }
            }
            Ok(())
        }
        _ if first.starts_with("<<") => {
            // `<<interface>> Name`
            let (annotation, rest) = line.split_once(">>").ok_or("an annotation is `<<name>> Class`")?;
            let (id, _) = class_id(rest)?;
            let i = b.class(&id, None)?;
            b.member(i, &format!("{annotation}>>"));
            Ok(())
        }
        _ => relation_or_member(b, line),
    }
}

/// Where a relation's ends and its middle are in `line`: the marks of its arrow.
fn arrow_at(line: &str) -> Option<(usize, usize)> {
    // Spaced: the word that holds `--` or `..`.
    let mut at = 0;
    for word in line.split(' ') {
        if (word.contains("--") || word.contains("..")) && word.chars().all(|c| matches!(c, '<' | '>' | '|' | '*' | 'o' | '-' | '.')) {
            return Some((at, at + word.len()));
        }
        at += word.len() + 1;
    }
    // Unspaced (`A<|--B`): the marks either side of the first `--` or `..`.
    let mid = line.find("--").into_iter().chain(line.find("..")).min()?;
    let is_mark = |c: char| matches!(c, '<' | '>' | '|' | '*' | '-' | '.');
    let start = line.get(..mid)?.char_indices().rev().take_while(|(_, c)| is_mark(*c)).last().map_or(mid, |(i, _)| i);
    let end = mid + line.get(mid..)?.chars().take_while(|c| is_mark(*c)).map(char::len_utf8).sum::<usize>();
    Some((start, end))
}

/// The ends of an arrow: (tail, stroke, head).
fn ends(arrow: &str) -> Result<(Head, Stroke, Head), String> {
    let bad = || format!("`{}` is not a relation: `<|--`, `*--`, `o--`, `-->`, `--`, `..>`, `..|>` or `..`", clip(arrow));
    let (tail, rest) = if let Some(r) = arrow.strip_prefix("<|") {
        (Head::Triangle, r)
    } else if let Some(r) = arrow.strip_prefix('*') {
        (Head::Diamond, r)
    } else if let Some(r) = arrow.strip_prefix('o') {
        (Head::OpenDiamond, r)
    } else if let Some(r) = arrow.strip_prefix('<') {
        (Head::Arrow, r)
    } else {
        (Head::None, arrow)
    };
    let (head, body) = if let Some(r) = rest.strip_suffix("|>") {
        (Head::Triangle, r)
    } else if let Some(r) = rest.strip_suffix('*') {
        (Head::Diamond, r)
    } else if let Some(r) = rest.strip_suffix('o') {
        (Head::OpenDiamond, r)
    } else if let Some(r) = rest.strip_suffix('>') {
        (Head::Arrow, r)
    } else {
        (Head::None, rest)
    };
    let stroke = match body {
        "--" => Stroke::Solid,
        ".." => Stroke::Dotted,
        _ => return Err(bad()),
    };
    Ok((tail, stroke, head))
}

/// `"1"` at the end of `s` (before the arrow) or its start (after it), and the rest.
fn multiplicity(s: &str, before: bool) -> (String, String) {
    let t = s.trim();
    let quoted = if before {
        t.strip_suffix('"').and_then(|r| r.rfind('"').map(|q| (q, r)))
    } else {
        t.strip_prefix('"').and_then(|r| r.find('"').map(|q| (q, r)))
    };
    match quoted {
        Some((q, r)) if before => (label(r.get(q + 1..).unwrap_or("")), r.get(..q).unwrap_or("").to_string()),
        Some((q, r)) => (label(r.get(..q).unwrap_or("")), r.get(q + 1..).unwrap_or("").to_string()),
        None => (String::new(), t.to_string()),
    }
}

fn relation_or_member(b: &mut Build, line: &str) -> Result<(), String> {
    let Some((start, end)) = arrow_at(line) else {
        // `Name : member`, or a class named alone.
        return match line.split_once(':') {
            Some((id, member)) => {
                let (id, _) = class_id(id)?;
                let i = b.class(&id, None)?;
                b.member(i, member);
                Ok(())
            }
            None => b.class(&class_id(line)?.0, None).map(|_| ()),
        };
    };
    let (tail, stroke, head) = ends(line.get(start..end).unwrap_or(""))?;
    let left = line.get(..start).unwrap_or("");
    let right = line.get(end..).unwrap_or("");
    let (right, text) = match right.rfind(':').filter(|at| !right.get(..*at).unwrap_or("").ends_with(':')) {
        Some(at) => (right.get(..at).unwrap_or(""), label(right.get(at + 1..).unwrap_or(""))),
        None => (right, String::new()),
    };
    let (tail_label, left) = multiplicity(left, true);
    let (head_label, right) = multiplicity(right, false);
    let from = b.class(&class_id(&left)?.0, None)?;
    let to = b.class(&class_id(&right)?.0, None)?;
    if b.flow.edges.len() >= MAX_EDGES {
        return Err(format!("a class diagram has at most {MAX_EDGES} relations"));
    }
    b.flow.edges.push(Edge { from, to, label: text, stroke, head, tail, tail_label, head_label });
    Ok(())
}
