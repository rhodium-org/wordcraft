//! `mindmap`: a tree written by indentation, the root in the middle and its branches either side.
//!
//! Each line is a node, under the nearest line above it that is indented less. A node is plain
//! text, or text in an outline: `[square]`, `(rounded)`, `((circle))`, `))bang((`, `)cloud(` or
//! `{{hexagon}}`, optionally after an id. Icons (`::icon(…)`) and styling (`:::class`) are kept
//! and not drawn. A mindmap has one root.

use super::{MAX_LINES, MAX_NODES, ParseError, clip, label};

/// Deepest a node may be under the root.
const MAX_MIND_DEPTH: usize = 32;

/// A node's outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MindShape {
    /// Text alone, underlined.
    #[default]
    Plain,
    Square,
    Round,
    Circle,
    Bang,
    Cloud,
    Hexagon,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MindNode {
    pub label: String,
    pub shape: MindShape,
    pub children: Vec<usize>,
    /// 0 for the root.
    pub depth: usize,
}

/// The nodes, the root first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mindmap {
    pub nodes: Vec<MindNode>,
}

/// The outlines by their marks, the ones that begin with another's marks first.
const SHAPES: [(&str, &str, MindShape); 6] = [
    ("((", "))", MindShape::Circle),
    ("))", "((", MindShape::Bang),
    ("{{", "}}", MindShape::Hexagon),
    (")", "(", MindShape::Cloud),
    ("(", ")", MindShape::Round),
    ("[", "]", MindShape::Square),
];

/// A node's text and outline from its line.
fn node(t: &str) -> (String, MindShape) {
    let t = t.split(":::").next().unwrap_or("").trim();
    for (open, close, shape) in SHAPES {
        let Some(at) = t.find(open) else { continue };
        let inner_start = at + open.len();
        let id = t.get(..at).unwrap_or("");
        if !t.ends_with(close) || t.len() < inner_start + close.len() || id.contains(char::is_whitespace) {
            continue;
        }
        return (label(t.get(inner_start..t.len() - close.len()).unwrap_or("")), shape);
    }
    (label(t), MindShape::Plain)
}

/// Reads the lines of `src` after the header on line `header` (1-based).
pub(super) fn parse(src: &str, header: usize) -> Result<Mindmap, ParseError> {
    let mut m = Mindmap::default();
    // The nodes still open to children: their indentation and index.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for (i, line) in src.lines().enumerate().take(MAX_LINES).skip(header) {
        let no = i + 1;
        let err = |message: String| ParseError { line: no, message };
        let text = line.trim();
        if text.is_empty() || text.starts_with("%%") || text.starts_with("::icon(") {
            continue;
        }
        let indent: usize = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum();
        while stack.last().is_some_and(|(at, _)| *at >= indent) {
            stack.pop();
        }
        let parent = stack.last().map(|(_, p)| *p);
        if parent.is_none() && !m.nodes.is_empty() {
            return Err(err(format!("a mindmap has one root: `{}` is indented no more than it", clip(text))));
        }
        if stack.len() > MAX_MIND_DEPTH {
            return Err(err(format!("a mindmap is at most {MAX_MIND_DEPTH} levels deep")));
        }
        if m.nodes.len() >= MAX_NODES {
            return Err(err(format!("a mindmap has at most {MAX_NODES} nodes")));
        }
        let (label, shape) = node(text);
        let me = m.nodes.len();
        m.nodes.push(MindNode { label, shape, children: Vec::new(), depth: stack.len() });
        if let Some(p) = parent.and_then(|p| m.nodes.get_mut(p)) {
            p.children.push(me);
        }
        stack.push((indent, me));
    }
    Ok(m)
}
