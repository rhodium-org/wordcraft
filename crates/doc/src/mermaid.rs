//! Diagrams written as Mermaid source (Insert › Diagram): flowcharts, sequence diagrams, state
//! diagrams, class diagrams, mindmaps and architecture diagrams.
//!
//! A diagram object ([`crate::graphic::Graphic`] with `mermaid` set) keeps its source next to the
//! items it is drawn with, as SmartArt keeps its model. WordCraft reads the source with its own
//! parser ([`parse`]) and lays it out with its own algorithms ([`items`]): a layered layout for
//! flowcharts, state and class diagrams, columns and rows for sequence diagrams, and a tree
//! either side of its root for mindmaps. The items are the shapes, lines and text
//! every graphic is drawn with, so the screen, PDF and print show the same.
//!
//! Supported: `flowchart` / `graph` (directions TD, TB, BT, LR, RL; node shapes; solid, dotted
//! and thick links with or without arrowheads and labels; chains and `&`; subgraphs) and
//! `sequenceDiagram` (participants and actors with aliases; messages; notes; `loop`, `alt`,
//! `else`, `opt`, `par`, `and`, `critical`, `break`, `rect` boxes; `autonumber`),
//! `stateDiagram` (states, `[*]` start and end, transitions with labels, descriptions, choice,
//! fork and join, composite states; see `state`), `classDiagram` (classes with attributes,
//! operations and annotations, UML relations with multiplicities and labels, namespaces; see
//! `class`), `mindmap` (an indented tree with node outlines; see `mindmap`) and
//! `architecture-beta` (groups, services, junctions and links between their sides, with
//! WordCraft's own icons or an installed icon pack's; see `architecture` and `icons`). Styling lines
//! (`classDef`, `class`, `style`, `linkStyle`, `click`) are kept in the source and not drawn.
//! Another diagram type is kept as written and drawn as a box saying it isn't supported; a
//! line that can't be read is a [`ParseError`] naming the line.
//!
//! Every value from outside (commands, files) is hostile: the source's length, the number of
//! nodes, links, participants and events, label lengths and nesting are all capped.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub mod architecture;
mod class;
pub mod icons;
mod layout;
mod mindmap;
mod sequence;
mod state;
#[cfg(test)]
mod tests;

pub use layout::{DiagramDrawing, items, items_with};

/// Longest source kept, bytes: it fits a picture's description with room to spare (see
/// [`picture_description`] and `para::MAX_ALT_TEXT`), so a file keeps it whole.
pub const MAX_SOURCE: usize = 8 * 1024;
/// Longest alternative text kept beside the source in a picture's description, characters.
const MAX_DESCRIPTION_ALT: usize = 1_000;
/// Most lines read.
pub const MAX_LINES: usize = 5_000;
/// Most nodes in a flowchart, and participants in a sequence diagram.
pub const MAX_NODES: usize = 500;
/// Most links in a flowchart, and events in a sequence diagram.
pub const MAX_EDGES: usize = 2_000;
/// Longest label, characters.
pub const MAX_LABEL: usize = 200;
/// Deepest nesting of subgraphs or sequence boxes.
pub const MAX_DEPTH: usize = 16;

/// A diagram's model: its Mermaid source, as written.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MermaidSpec {
    pub source: String,
}

impl MermaidSpec {
    /// `source`, cut to [`MAX_SOURCE`] at a character boundary.
    pub fn new(source: &str) -> MermaidSpec {
        let mut end = source.len().min(MAX_SOURCE);
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        MermaidSpec { source: source.get(..end).unwrap_or("").replace("\r\n", "\n") }
    }
}

/// The graphic for `source`, at the size it was laid out for, whatever the source holds: an
/// error or an unsupported kind is drawn as a box saying so.
pub fn graphic(source: &str) -> crate::graphic::Graphic {
    graphic_with(source, &|_| None)
}

/// [`graphic`], with the icons of the installed packs: the icons are drawn into the graphic, so
/// whoever is given it sees them, pack or no pack.
pub fn graphic_with(source: &str, icons: icons::IconLookup) -> crate::graphic::Graphic {
    let spec = MermaidSpec::new(source);
    let d = items_with(&spec.source, icons);
    crate::graphic::Graphic {
        kind: crate::graphic::GraphicKind::Diagram,
        items: d.items,
        w: d.w,
        h: d.h,
        source: None,
        chart: None,
        smart_art: None,
        mermaid: Some(std::sync::Arc::new(spec)),
    }
}

/// The keyword of the PNG text chunk (`iTXt`, uncompressed) that holds a diagram's source in the
/// picture standing for it in a file that has no diagrams ([`png_with_source`]). Inside the
/// picture, the source survives a program that changes or clears the picture's description, and
/// screen readers read the description (the diagram's alternative text), not the source.
pub const PNG_KEYWORD: &str = "wordcraft:mermaid";
/// Most chunks looked at in a picture before giving up on finding the source.
const MAX_PNG_CHUNKS: usize = 4_096;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// `png` with `source` in an `iTXt` chunk ([`PNG_KEYWORD`]) after its header chunk, replacing
/// any such chunk it had. `None` when `png` isn't a PNG.
pub fn png_with_source(png: &[u8], source: &str) -> Option<Vec<u8>> {
    let source = MermaidSpec::new(source).source;
    let chunks = png_chunks(png)?;
    let mut data = Vec::with_capacity(PNG_KEYWORD.len() + 5 + source.len());
    data.extend_from_slice(PNG_KEYWORD.as_bytes());
    // Keyword end, not compressed, compression method, no language tag, no translated keyword.
    data.extend_from_slice(&[0, 0, 0, 0, 0]);
    data.extend_from_slice(source.as_bytes());
    let len = u32::try_from(data.len()).ok()?;
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(PNG_SIGNATURE);
    let mut written = false;
    for (kind, body, raw) in &chunks {
        if *kind == b"iTXt" && itxt_source(body).is_some() {
            continue;
        }
        out.extend_from_slice(raw);
        // After the header chunk, which comes first.
        if !written {
            written = true;
            out.extend_from_slice(&len.to_be_bytes());
            let mut crc = Crc::new();
            crc.update(b"iTXt");
            crc.update(&data);
            out.extend_from_slice(b"iTXt");
            out.extend_from_slice(&data);
            out.extend_from_slice(&crc.finish().to_be_bytes());
        }
    }
    Some(out)
}

/// The diagram source a picture holds ([`png_with_source`]), if it is a PNG that holds one.
pub fn source_from_png(png: &[u8]) -> Option<String> {
    png_chunks(png)?.into_iter().find_map(|(kind, body, _)| if kind == b"iTXt" { itxt_source(body) } else { None })
}

/// The source in an `iTXt` chunk's data when its keyword is [`PNG_KEYWORD`] and it is
/// uncompressed UTF-8.
fn itxt_source(body: &[u8]) -> Option<String> {
    let rest = body.strip_prefix(PNG_KEYWORD.as_bytes())?.strip_prefix(&[0u8])?;
    // Compression flag and method: only uncompressed text is read.
    let rest = rest.strip_prefix(&[0u8, 0u8])?;
    let after_lang = rest.get(rest.iter().position(|b| *b == 0)? + 1..)?;
    let text = after_lang.get(after_lang.iter().position(|b| *b == 0)? + 1..)?;
    let text = std::str::from_utf8(text).ok()?;
    Some(MermaidSpec::new(text).source)
}

/// A PNG's chunks up to its end chunk: (type, data, whole chunk), at most [`MAX_PNG_CHUNKS`].
/// `None` when it isn't a PNG or a chunk runs past the end.
fn png_chunks(png: &[u8]) -> Option<Vec<(&[u8], &[u8], &[u8])>> {
    let mut at = PNG_SIGNATURE.len();
    if png.get(..at)? != PNG_SIGNATURE {
        return None;
    }
    let mut out = Vec::new();
    while at < png.len() && out.len() < MAX_PNG_CHUNKS {
        let len = usize::try_from(u32::from_be_bytes(png.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok()?;
        let end = at.checked_add(12)?.checked_add(len)?;
        let raw = png.get(at..end)?;
        let kind = raw.get(4..8)?;
        let body = raw.get(8..8 + len)?;
        out.push((kind, body, raw));
        at = end;
        if kind == b"IEND" {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

/// CRC-32 as PNG chunks use it (ISO 3309).
struct Crc(u32);

impl Crc {
    fn new() -> Crc {
        Crc(0xFFFF_FFFF)
    }
    fn update(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u32::from(*b);
            for _ in 0..8 {
                self.0 = if self.0 & 1 == 1 { 0xEDB8_8320 ^ (self.0 >> 1) } else { self.0 >> 1 };
            }
        }
    }
    fn finish(&self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

/// What began the description of a picture that stood for a diagram, in files saved before the
/// source went into the picture itself ([`png_with_source`]): the rest is its source (and, on a
/// line of its own, its alternative text). Such files still open as diagrams.
pub const PICTURE_MARK: &str = "%% wordcraft:mermaid";
const ALT_MARK: &str = "%% alt: ";

/// The description of a picture standing for a diagram with `source` and `alt` text, as files
/// saved before [`png_with_source`] held it.
pub fn picture_description(source: &str, alt: &str) -> String {
    let alt: String = alt.chars().take(MAX_DESCRIPTION_ALT).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if alt.trim().is_empty() { format!("{PICTURE_MARK}\n{source}") } else { format!("{PICTURE_MARK}\n{ALT_MARK}{}\n{source}", alt.trim()) }
}

/// The source and alternative text a picture's description holds, if it stands for a diagram.
pub fn from_picture_description(description: &str) -> Option<(String, String)> {
    let rest = description.replace("\r\n", "\n");
    let rest = rest.strip_prefix(PICTURE_MARK)?.strip_prefix('\n')?;
    match rest.strip_prefix(ALT_MARK) {
        Some(more) => {
            let (alt, source) = more.split_once('\n').unwrap_or((more, ""));
            Some((source.to_string(), alt.to_string()))
        }
        None => Some((rest.to_string(), String::new())),
    }
}

/// Why a line of a supported diagram couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based.
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// A diagram as read.
#[derive(Clone, Debug, PartialEq)]
pub enum Diagram {
    Flow(Flow),
    /// `stateDiagram`: states and transitions, laid out as a flowchart.
    State(Flow),
    /// `classDiagram`: classes and relations, laid out as a flowchart.
    Class(Flow),
    /// `architecture-beta`: services, groups and the links between their sides.
    Architecture(architecture::Architecture),
    Sequence(sequence::Sequence),
    Mindmap(mindmap::Mindmap),
    /// Another kind of Mermaid diagram (its first word), or no diagram at all (empty).
    Unsupported(String),
}

/// Which way a flowchart runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// Top to bottom (TD, TB).
    #[default]
    Down,
    /// Bottom to top (BT).
    Up,
    /// Left to right (LR).
    Right,
    /// Right to left (RL).
    Left,
}

impl Direction {
    fn parse(s: &str) -> Option<Direction> {
        match s.to_ascii_uppercase().as_str() {
            "TD" | "TB" => Some(Direction::Down),
            "BT" => Some(Direction::Up),
            "LR" => Some(Direction::Right),
            "RL" => Some(Direction::Left),
            _ => None,
        }
    }
}

/// A flowchart node's outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeShape {
    /// `[text]`
    #[default]
    Rect,
    /// `(text)`
    Round,
    /// `([text])`
    Stadium,
    /// `[[text]]`
    Subroutine,
    /// `[(text)]`
    Cylinder,
    /// `((text))`
    Circle,
    /// `>text]`
    Flag,
    /// `{text}`
    Diamond,
    /// `{{text}}`
    Hexagon,
    /// `[/text/]`, `[\text\]` and the trapezoids
    Slanted,
    /// A state diagram's start (`[*]` before a transition): a filled dot.
    Start,
    /// A state diagram's end (`[*]` after a transition): a ringed dot.
    End,
    /// A state diagram's fork or join: a bar.
    Bar,
    /// A class: its name, then its compartments (attributes, operations).
    Class,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    /// A class's compartments under its name, one line per member: attributes, then operations.
    pub compartments: Vec<String>,
}

impl Node {
    pub(crate) fn new(id: &str, label: String, shape: NodeShape) -> Node {
        Node { id: id.to_string(), label, shape, compartments: Vec::new() }
    }
}

/// How a link is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stroke {
    #[default]
    Solid,
    Dotted,
    Thick,
}

/// The end of a link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Head {
    #[default]
    None,
    Arrow,
    Cross,
    Circle,
    /// A hollow triangle: inheritance and realisation (`<|--`, `..|>`).
    Triangle,
    /// A filled diamond: composition (`*--`).
    Diamond,
    /// A hollow diamond: aggregation (`o--`).
    OpenDiamond,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub stroke: Stroke,
    pub head: Head,
    /// An arrowhead at the start too (`<-->`).
    pub tail: Head,
    /// Text at the start and the end (a class diagram's multiplicities: `"1" --> "*"`).
    pub tail_label: String,
    pub head_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Subgraph {
    pub title: String,
    /// Its nodes, by index, nested subgraphs' included.
    pub nodes: Vec<usize>,
    /// How many subgraphs it is inside.
    pub depth: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub subgraphs: Vec<Subgraph>,
}

/// The source's statements, each with its 1-based line: comments and blank lines are left out,
/// and `;` ends a statement as a new line does (outside quotes).
fn statements(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, line) in src.lines().take(MAX_LINES).enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("%%") {
            continue;
        }
        let mut cur = String::new();
        let mut quoted = false;
        for c in t.chars() {
            match c {
                '"' => {
                    quoted = !quoted;
                    cur.push(c);
                }
                ';' if !quoted => {
                    if !cur.trim().is_empty() {
                        out.push((i + 1, cur.trim().to_string()));
                    }
                    cur.clear();
                }
                _ => cur.push(c),
            }
        }
        if !cur.trim().is_empty() {
            out.push((i + 1, cur.trim().to_string()));
        }
    }
    out
}

/// Reads `src`. A diagram of another kind is [`Diagram::Unsupported`], never an error.
pub fn parse(src: &str) -> Result<Diagram, ParseError> {
    let spec = MermaidSpec::new(src);
    let mut lines = statements(&spec.source).into_iter();
    // A front matter block (`---` … `---`) is skipped.
    let mut first = lines.next();
    if first.as_ref().is_some_and(|(_, l)| l == "---") {
        for (_, l) in lines.by_ref() {
            if l == "---" {
                break;
            }
        }
        first = lines.next();
    }
    let Some((no, head)) = first else { return Ok(Diagram::Unsupported(String::new())) };
    let mut words = head.split_whitespace();
    let kind = words.next().unwrap_or("");
    match kind {
        "flowchart" | "graph" => {
            let direction = match words.next() {
                None => Direction::Down,
                Some(d) => Direction::parse(d)
                    .ok_or_else(|| ParseError { line: no, message: format!("unknown direction `{}`: TD, TB, BT, LR or RL", clip(d)) })?,
            };
            flow(direction, lines).map(Diagram::Flow)
        }
        "sequenceDiagram" => sequence::parse(lines).map(Diagram::Sequence),
        "stateDiagram" | "stateDiagram-v2" => state::parse(lines).map(Diagram::State),
        "classDiagram" | "classDiagram-v2" => class::parse(lines).map(Diagram::Class),
        // Read from the lines as written: their indentation is the tree.
        "mindmap" => mindmap::parse(&spec.source, no).map(Diagram::Mindmap),
        "architecture-beta" | "architecture" => architecture::parse(lines).map(Diagram::Architecture),
        other => Ok(Diagram::Unsupported(clip(other))),
    }
}

/// `s`, cut to [`MAX_LABEL`] characters, with `<br>` as a line break and its quotes taken off.
pub(crate) fn label(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
    let s = s.replace("<br/>", "\n").replace("<br />", "\n").replace("<br>", "\n");
    s.chars().filter(|c| *c == '\n' || !c.is_control()).take(MAX_LABEL).collect()
}

/// A word from the source, short enough to quote in a message.
fn clip(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

fn is_id_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length of the node id at the start of `s`: letters, digits and `_`, with `-` and `.`
/// between them (where they can't begin a link).
fn id_len(s: &str) -> usize {
    let mut end = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let ok = is_id_char(c) || (matches!(c, '-' | '.') && end > 0 && it.peek().is_some_and(|(_, n)| is_id_char(*n)));
        if !ok {
            break;
        }
        end = i + c.len_utf8();
    }
    end
}

/// A flowchart's body.
fn flow(direction: Direction, lines: impl Iterator<Item = (usize, String)>) -> Result<Flow, ParseError> {
    let mut f = Flow { direction, ..Flow::default() };
    let mut index: HashMap<String, usize> = HashMap::new();
    // The subgraphs open now, by index into `f.subgraphs`.
    let mut open: Vec<usize> = Vec::new();
    let mut last = 1;
    for (no, line) in lines {
        last = no;
        let err = |message: String| ParseError { line: no, message };
        let first = line.split_whitespace().next().unwrap_or("");
        match first {
            "subgraph" => {
                if open.len() >= MAX_DEPTH {
                    return Err(err(format!("subgraphs nest at most {MAX_DEPTH} deep")));
                }
                let rest = line.get("subgraph".len()..).unwrap_or("").trim();
                // `subgraph id [title]`, `subgraph "title"` or `subgraph some words`.
                let title = match (rest.find('['), rest.ends_with(']')) {
                    (Some(at), true) => label(rest.get(at + 1..rest.len() - 1).unwrap_or("")),
                    _ => label(rest),
                };
                open.push(f.subgraphs.len());
                f.subgraphs.push(Subgraph { title, nodes: Vec::new(), depth: open.len() - 1 });
            }
            "end" if line == "end" => {
                if open.pop().is_none() {
                    return Err(err("`end` without a `subgraph`".into()));
                }
            }
            "direction" | "classDef" | "class" | "style" | "linkStyle" | "click" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" => {}
            _ => chain(&mut f, &mut index, &open, &line).map_err(err)?,
        }
    }
    if !open.is_empty() {
        return Err(ParseError { line: last, message: "a `subgraph` has no `end`".into() });
    }
    Ok(f)
}

/// What a link token reads as.
struct Link {
    stroke: Stroke,
    head: Head,
    tail: Head,
    label: String,
}

/// `A --> B & C -- text --> D` and the like.
fn chain(f: &mut Flow, index: &mut HashMap<String, usize>, open: &[usize], line: &str) -> Result<(), String> {
    let mut rest = line;
    let mut prev: Vec<usize> = Vec::new();
    let mut pending: Option<Link> = None;
    loop {
        // One or more nodes joined by `&`.
        let mut group = Vec::new();
        loop {
            let (node, after) = node(f, index, rest)?;
            group.push(node);
            let t = after.trim_start();
            match t.strip_prefix('&') {
                Some(more) => rest = more.trim_start(),
                None => {
                    rest = t;
                    break;
                }
            }
        }
        for &n in &group {
            for &s in open {
                if let Some(sg) = f.subgraphs.get_mut(s)
                    && !sg.nodes.contains(&n)
                {
                    sg.nodes.push(n);
                }
            }
        }
        if let Some(link) = pending.take() {
            for &a in &prev {
                for &b in &group {
                    if f.edges.len() >= MAX_EDGES {
                        return Err(format!("a flowchart has at most {MAX_EDGES} links"));
                    }
                    f.edges.push(Edge {
                        from: a,
                        to: b,
                        label: link.label.clone(),
                        stroke: link.stroke,
                        head: link.head,
                        tail: link.tail,
                        tail_label: String::new(),
                        head_label: String::new(),
                    });
                }
            }
        }
        prev = group;
        if rest.is_empty() {
            return Ok(());
        }
        let (link, after) = link(rest)?;
        pending = Some(link);
        rest = after.trim_start();
        if rest.is_empty() {
            return Err("a link with nothing after it".into());
        }
    }
}

/// The closing marks of each node shape, by opening marks, longest first.
const SHAPES: [(&str, &str, NodeShape); 14] = [
    ("(((", ")))", NodeShape::Circle),
    ("([", "])", NodeShape::Stadium),
    ("[[", "]]", NodeShape::Subroutine),
    ("[(", ")]", NodeShape::Cylinder),
    ("((", "))", NodeShape::Circle),
    ("{{", "}}", NodeShape::Hexagon),
    ("[/", "/]", NodeShape::Slanted),
    ("[\\", "\\]", NodeShape::Slanted),
    ("[/", "\\]", NodeShape::Slanted),
    ("[\\", "/]", NodeShape::Slanted),
    (">", "]", NodeShape::Flag),
    ("[", "]", NodeShape::Rect),
    ("(", ")", NodeShape::Round),
    ("{", "}", NodeShape::Diamond),
];

/// A node at the start of `s`, made or found; and what follows it.
fn node<'a>(f: &mut Flow, index: &mut HashMap<String, usize>, s: &'a str) -> Result<(usize, &'a str), String> {
    let end = id_len(s);
    if end == 0 {
        return Err(format!("expected a node at `{}`", clip(s)));
    }
    let id = s.get(..end).unwrap_or("").to_string();
    let mut rest = s.get(end..).unwrap_or("");
    let mut shaped: Option<(String, NodeShape)> = None;
    for (open, close, shape) in SHAPES {
        let Some(inner) = rest.strip_prefix(open) else { continue };
        // A quoted label may hold the closing marks.
        let at = if inner.trim_start().starts_with('"') {
            let q = inner.find('"').unwrap_or(0);
            inner
                .get(q + 1..)
                .and_then(|r| r.find('"'))
                .and_then(|e| inner.get(q + 1 + e + 1..).and_then(|r| r.find(close)).map(|c| q + 1 + e + 1 + c))
        } else {
            inner.find(close)
        };
        let Some(at) = at else { return Err(format!("`{open}` without `{close}` after node `{}`", clip(&id))) };
        shaped = Some((label(inner.get(..at).unwrap_or("")), shape));
        rest = inner.get(at + close.len()..).unwrap_or("");
        break;
    }
    // `:::className` is styling.
    if let Some(after) = rest.strip_prefix(":::") {
        let n: usize = after.chars().take_while(|c| is_id_char(*c) || *c == '-').map(char::len_utf8).sum();
        rest = after.get(n..).unwrap_or("");
    }
    let i = match index.get(&id) {
        Some(&i) => i,
        None => {
            if f.nodes.len() >= MAX_NODES {
                return Err(format!("a flowchart has at most {MAX_NODES} nodes"));
            }
            index.insert(id.clone(), f.nodes.len());
            f.nodes.push(Node::new(&id, label(&id), NodeShape::Rect));
            f.nodes.len() - 1
        }
    };
    if let (Some((text, shape)), Some(n)) = (shaped, f.nodes.get_mut(i)) {
        n.label = text;
        n.shape = shape;
    }
    Ok((i, rest))
}

/// The marks a link is made of.
fn is_link_char(c: char) -> bool {
    matches!(c, '-' | '=' | '.' | '<' | '>')
}

/// How a run of link marks reads.
fn link_kind(marks: &str) -> (Stroke, Head, Head) {
    let stroke = if marks.contains('=') {
        Stroke::Thick
    } else if marks.contains('.') {
        Stroke::Dotted
    } else {
        Stroke::Solid
    };
    let end = |c: Option<char>| match c {
        Some('>' | '<') => Head::Arrow,
        Some('x') => Head::Cross,
        Some('o') => Head::Circle,
        _ => Head::None,
    };
    (stroke, end(marks.chars().last()), end(marks.chars().next()))
}

/// A link at the start of `s`, and what follows it.
fn link(s: &str) -> Result<(Link, &str), String> {
    let bad = || format!("expected a link (`-->`, `---`, `-.->`, `==>`…) at `{}`", clip(s));
    // An `x` or `o` before the marks is a head (`x--x`, `o--o`) only when marks follow.
    let (tail_mark, body) = match s.chars().next() {
        Some(c @ ('x' | 'o')) if s.get(1..).is_some_and(|r| r.starts_with("--") || r.starts_with("==") || r.starts_with("-.")) => {
            (Some(c), s.get(1..).unwrap_or(""))
        }
        _ => (None, s),
    };
    let n: usize = body.chars().take_while(|c| is_link_char(*c)).map(char::len_utf8).sum();
    if n < 2 {
        return Err(bad());
    }
    let marks = body.get(..n).unwrap_or("");
    let mut rest = body.get(n..).unwrap_or("");
    // A head of `x` or `o` right after the marks, before a space, `|` or a node.
    let mut head_mark = None;
    if let Some(c @ ('x' | 'o')) = rest.chars().next()
        && rest.get(1..).is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace) || r.starts_with('|'))
    {
        head_mark = Some(c);
        rest = rest.get(1..).unwrap_or("");
    }
    let finished = marks.ends_with('>') || marks.ends_with("---") || marks.ends_with("===") || marks.ends_with(".-") || head_mark.is_some();
    let (mut stroke, mut head, mut tail) = link_kind(marks);
    let mut text = String::new();
    if !finished {
        // `-- text -->`, `-. text .->`, `== text ==>`: the text runs to the closing marks.
        let closers = ["-->", "---", ".->", ".-", "==>", "===", "--x", "--o", "==x", "==o"];
        let found = closers.iter().filter_map(|c| rest.find(c).map(|at| (at, *c))).min_by_key(|(at, c)| (*at, std::cmp::Reverse(c.len())));
        let Some((at, closer)) = found else { return Err(bad()) };
        text = label(rest.get(..at).unwrap_or(""));
        let close_n: usize =
            rest.get(at..).unwrap_or("").chars().take_while(|c| is_link_char(*c)).map(char::len_utf8).sum::<usize>().max(closer.len().min(2));
        let close = rest.get(at..at + close_n).unwrap_or(closer);
        (stroke, head, _) = link_kind(&format!("{marks}{close}"));
        rest = rest.get(at + close_n..).unwrap_or("");
        if let Some(c @ ('x' | 'o')) = rest.chars().next() {
            head = link_kind(&c.to_string()).1;
            rest = rest.get(1..).unwrap_or("");
        }
        tail = link_kind(marks).2;
    }
    if let Some(c) = head_mark {
        head = link_kind(&c.to_string()).1;
    }
    if let Some(c) = tail_mark {
        tail = link_kind(&c.to_string()).2;
    }
    // `-->|text|`
    let t = rest.trim_start();
    if let Some(inner) = t.strip_prefix('|') {
        let Some(at) = inner.find('|') else { return Err(format!("`|` without a closing `|` at `{}`", clip(s))) };
        text = label(inner.get(..at).unwrap_or(""));
        rest = inner.get(at + 1..).unwrap_or("");
    }
    if stroke == Stroke::Solid && marks.contains('.') {
        stroke = Stroke::Dotted;
    }
    Ok((Link { stroke, head, tail, label: text }, rest))
}
