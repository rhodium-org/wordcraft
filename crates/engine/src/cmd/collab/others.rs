//! SPIKE (mesh-spike): the other members' carets and selections, drawn by the front end in its
//! own paint pass.
//!
//! The host says where everyone else is, by block id and offset as `collab.pull` reports this
//! person's own caret (`caret: {id, off}`, and `anchor` for the selection's other end), and each
//! call replaces the whole set. The places are
//! kept by id and found again whenever the front end draws them, so a caret follows the others'
//! changes, this person's own, scrolling, zoom and reflow with no round trip to the host. They are
//! never part of the document, its undo steps, the selection or `collab.pull`.

use std::collections::HashMap;

use serde_json::{Value, json};
use wordcraft_doc::props::Rgb;
use wordcraft_doc::{Path, Pos, StoryRef};

use super::with_state;
use crate::{CmdError, CmdResult, Session};

pub(super) const PARAMS: &str = r##"{"carets": [{member: string, label: string, colour: string (CSS: "#rrggbb", "#rgb", "rgb(…)", "hsl(…)" or a basic name), block: id (a block id as collab.pull reports it), off: number (byte offset in that paragraph, as collab.pull's caret.off), anchor?: {block: id, off: number} | null (the other end of their selection, as collab.pull's anchor; shaded in their colour from it to the caret)}]} → {carets: number} (replaces every caret and selection drawn for the others; [] clears them. One whose block is not here, or is a table, is not drawn; a selection whose anchor's block is not here is not shaded.)"##;

/// More than any group writing one document at once; a host sending more is wrong.
const MAX_CARETS: usize = 256;
/// A name label longer than this is cut, at a character.
const MAX_LABEL_CHARS: usize = 64;
/// Ids and member names are short; one longer than this is not one.
const MAX_ID_BYTES: usize = 256;

/// Another member's caret, as the host gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct OtherCaret {
    pub member: String,
    pub label: String,
    pub colour: Rgb,
    pub block: String,
    pub off: usize,
    /// The other end of their selection, by block id and offset; none when nothing is selected.
    pub anchor: Option<(String, usize)>,
}

/// Another member's caret found in this document: where it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCaret {
    pub member: String,
    pub label: String,
    pub colour: Rgb,
    pub pos: Pos,
    /// The other end of their selection, when they have one and its paragraph is here.
    pub anchor: Option<Pos>,
}

fn text<'a>(c: &'a Value, key: &str, at: usize) -> Result<&'a str, CmdError> {
    let v =
        c.get(key).and_then(Value::as_str).ok_or_else(|| CmdError::Params(format!("collab.setOtherCarets: carets[{at}].{key} must be a string")))?;
    if v.len() > MAX_ID_BYTES {
        return Err(CmdError::Params(format!("collab.setOtherCarets: carets[{at}].{key} is longer than {MAX_ID_BYTES} bytes")));
    }
    Ok(v)
}

fn offset(c: &Value, what: &str) -> Result<usize, CmdError> {
    let off =
        c.get("off").and_then(Value::as_u64).ok_or_else(|| CmdError::Params(format!("collab.setOtherCarets: {what}.off must be a whole number")))?;
    Ok(usize::try_from(off).unwrap_or(usize::MAX))
}

fn parse(c: &Value, at: usize) -> Result<OtherCaret, CmdError> {
    let member = text(c, "member", at)?.to_string();
    let block = text(c, "block", at)?.to_string();
    let label: String = c
        .get("label")
        .and_then(Value::as_str)
        .ok_or_else(|| CmdError::Params(format!("collab.setOtherCarets: carets[{at}].label must be a string")))?
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect();
    let colour = text(c, "colour", at)?;
    let colour = wordcraft_formats::model::parse_color(colour)
        .ok_or_else(|| CmdError::Params(format!("collab.setOtherCarets: carets[{at}].colour `{colour}` is not a colour")))?;
    let off = offset(c, &format!("carets[{at}]"))?;
    let anchor = match c.get("anchor") {
        None | Some(Value::Null) => None,
        Some(a) => Some((text(a, "block", at)?.to_string(), offset(a, &format!("carets[{at}].anchor"))?)),
    };
    Ok(OtherCaret { member, label, colour, block, off, anchor })
}

pub(super) fn set(s: &mut Session, v: &Value) -> CmdResult {
    let list = v.get("carets").and_then(Value::as_array).ok_or_else(|| CmdError::Params("collab.setOtherCarets: carets must be a list".into()))?;
    if list.len() > MAX_CARETS {
        return Err(CmdError::Params(format!("collab.setOtherCarets: at most {MAX_CARETS} carets")));
    }
    let carets = list.iter().enumerate().map(|(at, c)| parse(c, at)).collect::<Result<Vec<_>, _>>()?;
    let n = carets.len();
    with_state(s, |state| state.others = carets);
    Ok(json!({"carets": n}))
}

/// The other members' carets that are in this document now, each at its place: a paragraph of
/// the body found by its id, the offset kept inside it at a character. One whose block is not
/// here, or is a table (whose inner place the id does not say), is left out.
pub fn placed(s: &Session) -> Vec<PlacedCaret> {
    let body = s.doc.body.clone();
    with_state(s, |state| {
        if state.others.is_empty() || state.site.is_empty() {
            return Vec::new();
        }
        let index = |state: &super::State| -> HashMap<String, usize> {
            body.iter().enumerate().filter_map(|(i, b)| state.id_of(b).map(|id| (id.to_string(), i))).collect()
        };
        let mut at = index(state);
        // A paragraph this person changed since the last pull is a new block not yet given its
        // id. It is given it now, as `collab.apply` does, and what changed goes on the next pull:
        // otherwise someone's caret in the paragraph being typed in would go at each key.
        let unplaced = |id: &String| !at.contains_key(id) && state.synced.iter().any(|(s, _)| s == id);
        let stale = state.others.iter().any(|c| unplaced(&c.block) || c.anchor.as_ref().is_some_and(|(id, _)| unplaced(id)));
        if stale {
            state.names.see(&s.doc);
            let mine = state.diff(&body);
            state.pending.extend(mine);
            at = index(state);
        }
        state
            .others
            .iter()
            .filter_map(|c| {
                let place = |block: &String, off: usize| -> Option<Pos> {
                    let i = *at.get(block)?;
                    let para = body.get(i)?.as_para()?;
                    Some(Pos { story: StoryRef::Body, path: Path::top(i), off: para.clamp(off) })
                };
                let pos = place(&c.block, c.off)?;
                let anchor = c.anchor.as_ref().and_then(|(block, off)| place(block, *off));
                Some(PlacedCaret { member: c.member.clone(), label: c.label.clone(), colour: c.colour, pos, anchor })
            })
            .collect()
    })
}
