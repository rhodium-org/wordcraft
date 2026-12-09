//! `sequenceDiagram`: participants, messages, notes and boxes.

use super::{MAX_DEPTH, MAX_EDGES, MAX_NODES, ParseError, clip, label};

#[derive(Clone, Debug, PartialEq)]
pub struct Participant {
    pub id: String,
    pub name: String,
    pub actor: bool,
}

/// How a message is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    /// `->>` (filled head), `->` (none), `-x` (a cross), `-)` (an open head).
    Filled,
    None,
    Cross,
    Open,
}

/// Where a note sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Over,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Message {
        from: usize,
        to: usize,
        text: String,
        dashed: bool,
        arrow: Arrow,
    },
    Note {
        side: Side,
        a: usize,
        b: usize,
        text: String,
    },
    /// `loop`, `alt`, `opt`, `par`, `critical`, `break` or `rect`, and its text.
    Open {
        kind: String,
        text: String,
    },
    /// `else` or `and` (or `option`): a new part of the open box.
    Part {
        text: String,
    },
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sequence {
    pub participants: Vec<Participant>,
    pub events: Vec<Event>,
    pub autonumber: bool,
}

impl Sequence {
    /// The participant `id`, added when first named.
    fn at(&mut self, id: &str) -> Result<usize, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("a message or note needs a participant".into());
        }
        if let Some(i) = self.participants.iter().position(|p| p.id == id) {
            return Ok(i);
        }
        if self.participants.len() >= MAX_NODES {
            return Err(format!("a sequence diagram has at most {MAX_NODES} participants"));
        }
        self.participants.push(Participant { id: id.to_string(), name: label(id), actor: false });
        Ok(self.participants.len() - 1)
    }

    fn push(&mut self, e: Event) -> Result<(), String> {
        if self.events.len() >= MAX_EDGES {
            return Err(format!("a sequence diagram has at most {MAX_EDGES} messages, notes and boxes"));
        }
        self.events.push(e);
        Ok(())
    }
}

/// The arrows, longest first so that `-->>` is not read as `-->`.
const ARROWS: [(&str, bool, Arrow); 8] = [
    ("-->>", true, Arrow::Filled),
    ("->>", false, Arrow::Filled),
    ("--x", true, Arrow::Cross),
    ("-x", false, Arrow::Cross),
    ("--)", true, Arrow::Open),
    ("-)", false, Arrow::Open),
    ("-->", true, Arrow::None),
    ("->", false, Arrow::None),
];

const BOXES: [&str; 7] = ["loop", "alt", "opt", "par", "critical", "break", "rect"];
const PARTS: [&str; 3] = ["else", "and", "option"];

pub(super) fn parse(lines: impl Iterator<Item = (usize, String)>) -> Result<Sequence, ParseError> {
    let mut s = Sequence::default();
    // The boxes open now: drawn (`loop`, `alt`…) or not (`box`, which groups participants).
    let mut open: Vec<bool> = Vec::new();
    let mut last = 1;
    for (no, line) in lines {
        last = no;
        statement(&mut s, &mut open, &line).map_err(|message| ParseError { line: no, message })?;
    }
    if !open.is_empty() {
        return Err(ParseError { line: last, message: "a box (`loop`, `alt`…) has no `end`".into() });
    }
    Ok(s)
}

fn statement(s: &mut Sequence, open: &mut Vec<bool>, line: &str) -> Result<(), String> {
    let (first, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(a, b)| (a, b.trim()));
    match first {
        "participant" | "actor" => {
            let (id, name) = match rest.split_once(" as ") {
                Some((id, name)) => (id.trim(), label(name)),
                None => (rest, label(rest)),
            };
            let i = s.at(id)?;
            if let Some(p) = s.participants.get_mut(i) {
                p.name = name;
                p.actor = first == "actor";
            }
            Ok(())
        }
        "autonumber" => {
            s.autonumber = true;
            Ok(())
        }
        "activate" | "deactivate" | "title" | "accTitle" | "accDescr" | "accTitle:" | "accDescr:" | "create" | "destroy" | "links" | "link"
        | "properties" | "details" => Ok(()),
        "end" if rest.is_empty() => match open.pop() {
            Some(true) => s.push(Event::Close),
            Some(false) => Ok(()),
            None => Err("`end` without a box to end".into()),
        },
        // A group of participants: kept, not drawn.
        "box" => {
            if open.len() >= MAX_DEPTH {
                return Err(format!("boxes nest at most {MAX_DEPTH} deep"));
            }
            open.push(false);
            Ok(())
        }
        "Note" | "note" => note(s, rest),
        _ if BOXES.contains(&first) => {
            if open.len() >= MAX_DEPTH {
                return Err(format!("boxes nest at most {MAX_DEPTH} deep"));
            }
            open.push(true);
            s.push(Event::Open { kind: first.to_string(), text: label(rest) })
        }
        _ if PARTS.contains(&first) => {
            if open.last() != Some(&true) {
                return Err(format!("`{first}` outside a box"));
            }
            s.push(Event::Part { text: label(rest) })
        }
        _ => message(s, line),
    }
}

/// `Note left of A: text`, `Note right of A: text`, `Note over A,B: text`.
fn note(s: &mut Sequence, rest: &str) -> Result<(), String> {
    let (place, text) = rest.split_once(':').ok_or("a note needs `:` before its text")?;
    let place = place.trim();
    let (side, who) = if let Some(w) = place.strip_prefix("left of") {
        (Side::Left, w)
    } else if let Some(w) = place.strip_prefix("right of") {
        (Side::Right, w)
    } else if let Some(w) = place.strip_prefix("over") {
        (Side::Over, w)
    } else {
        return Err(format!("a note is `left of`, `right of` or `over`, not `{}`", clip(place)));
    };
    let (a, b) = match who.split_once(',') {
        Some((a, b)) => (s.at(a)?, s.at(b)?),
        None => {
            let a = s.at(who)?;
            (a, a)
        }
    };
    s.push(Event::Note { side, a, b, text: label(text) })
}

/// `A->>B: text`, with `+` or `-` before the receiver (activation, not drawn).
fn message(s: &mut Sequence, line: &str) -> Result<(), String> {
    let found = ARROWS
        .iter()
        .filter_map(|(mark, dashed, arrow)| line.find(mark).map(|at| (at, *mark, *dashed, *arrow)))
        .min_by_key(|(at, mark, ..)| (*at, std::cmp::Reverse(mark.len())));
    let Some((at, mark, dashed, arrow)) = found else { return Err(format!("expected a message (`A->>B: text`) at `{}`", clip(line))) };
    let from = line.get(..at).unwrap_or("");
    let after = line.get(at + mark.len()..).unwrap_or("");
    let (to, text) = after.split_once(':').map_or((after, ""), |(a, b)| (a, b));
    let to = to.trim().trim_start_matches(['+', '-']);
    let (from, to) = (s.at(from)?, s.at(to)?);
    s.push(Event::Message { from, to, text: label(text), dashed, arrow })
}
