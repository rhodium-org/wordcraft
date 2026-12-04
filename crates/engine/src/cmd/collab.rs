//! SPIKE (mesh-spike): several people in one document, a block at a time.
//!
//! The body's top-level blocks (paragraphs and whole tables) are given ids that last across
//! edits, which the document itself does not have. A block keeps its id for as long as the same
//! `Arc<Block>` is in the body; a block whose `Arc` was replaced by an edit takes the id of the
//! block it stands in place of. `collab.pull` says what this person changed since the last call
//! as `set`, `insert` and `delete` of whole blocks by id; `collab.apply` puts in the same kind of
//! change made by someone else, into the document and into every undo and redo step, moving the
//! selection with its block and taking no undo step.
//!
//! Who wins when two people change one block, and in what order blocks sit, is decided outside
//! the engine (a CRDT the host holds). Not covered: headers, notes, comments, styles, numbering,
//! sections, tracked-change indexes, and blocks inside table cells (a table is one block).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};
use wordcraft_doc::{Block, Blocks, Pos, StoryRef};

use crate::{CmdError, CmdResult, CommandSpec, Session};

#[derive(Default)]
struct State {
    site: String,
    next: u64,
    /// Every block version seen, by address, with its id. The `Arc` is kept so an address is
    /// never used again for another block.
    known: HashMap<usize, (Arc<Block>, String)>,
    /// The body as of the last pull or apply.
    synced: Vec<(String, Arc<Block>)>,
    /// The blocks that came from someone else, by address.
    theirs: HashSet<usize>,
    /// Block versions an undo or redo step holds that someone else's change has since replaced
    /// in the document: going back to one takes their change back.
    overridden: HashSet<usize>,
    /// What the host has agreed the next Undo or Redo may take back (see `gate`).
    granted: Option<(bool, Vec<String>)>,
    /// Changes of this person's found while applying someone else's, for the next pull.
    pending: Vec<Value>,
}

thread_local! {
    /// By document id. A spike shortcut: the real thing is a field of the document's state.
    static STATES: RefCell<HashMap<u64, State>> = RefCell::new(HashMap::new());
}

/// How much of a paragraph is still in another: the bytes they share at the start and the end.
fn likeness(old: &Block, new: &Block) -> usize {
    let (Some(a), Some(b)) = (old.as_para(), new.as_para()) else { return usize::from(old.as_table().is_some() == new.as_table().is_some()) };
    let (a, b) = (a.text.as_bytes(), b.text.as_bytes());
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let rest = a.len().min(b.len()) - head;
    let tail = a.iter().rev().zip(b.iter().rev()).take(rest).take_while(|(x, y)| x == y).count();
    1 + head + tail
}

/// Where byte `off` of `old` is in `new`: unmoved before the first difference, moved with the
/// text after the last, and at the end of what changed when it was inside it.
fn moved_offset(old: &str, new: &str, off: usize) -> usize {
    let head: usize = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    if off <= head {
        return off;
    }
    let room = old.len().min(new.len()) - head;
    let mut tail = 0;
    for (a, b) in old.chars().rev().zip(new.chars().rev()) {
        if a != b || tail + a.len_utf8() > room {
            break;
        }
        tail += a.len_utf8();
    }
    if off >= old.len() - tail { new.len() - (old.len() - off.min(old.len())) } else { new.len() - tail }
}

fn addr(b: &Arc<Block>) -> usize {
    Arc::as_ptr(b) as usize
}

impl State {
    fn id_of(&self, b: &Arc<Block>) -> Option<&str> {
        self.known.get(&addr(b)).map(|(_, id)| id.as_str())
    }

    fn know(&mut self, b: &Arc<Block>, id: &str) {
        self.known.insert(addr(b), (b.clone(), id.to_string()));
    }

    fn new_id(&mut self) -> String {
        self.next += 1;
        format!("{}-{}", self.site, self.next)
    }

    /// Gives every block of `body` its id and returns what changed since the last call.
    fn diff(&mut self, body: &Blocks) -> Vec<Value> {
        let synced = std::mem::take(&mut self.synced);
        let mut used: HashSet<String> = HashSet::new();
        let mut ids: Vec<Option<String>> = Vec::with_capacity(body.len());
        for b in body {
            let id = self.id_of(b).filter(|id| !used.contains(*id)).map(str::to_string);
            if let Some(id) = &id {
                used.insert(id.clone());
            }
            ids.push(id);
        }
        let place: HashMap<&str, usize> = synced.iter().enumerate().map(|(i, (id, _))| (id.as_str(), i)).collect();
        // A run of blocks not seen before takes, in order, the ids of the blocks that were
        // between the same neighbours and are gone: an edited paragraph keeps its id.
        let mut given: Vec<(usize, String)> = Vec::new();
        let mut i = 0;
        while i < ids.len() {
            if ids.get(i).is_some_and(Option::is_some) {
                i += 1;
                continue;
            }
            let start = i;
            while i < ids.len() && ids.get(i).is_some_and(Option::is_none) {
                i += 1;
            }
            let left = start.checked_sub(1).and_then(|l| ids.get(l)).and_then(|id| id.as_deref()).and_then(|id| place.get(id)).map(|p| p + 1);
            let right = ids.get(i).and_then(|id| id.as_deref()).and_then(|id| place.get(id)).copied();
            let from = if start == 0 { Some(0) } else { left };
            let to = if i == ids.len() { Some(synced.len()) } else { right };
            let free: Vec<(String, Arc<Block>)> = match (from, to) {
                (Some(f), Some(t)) if f <= t => synced.get(f..t).unwrap_or(&[]).iter().filter(|(id, _)| !used.contains(id)).cloned().collect(),
                _ => Vec::new(),
            };
            // Each goes to the new block most like it, in order: a paragraph split in two leaves
            // its id with the half that holds more of its words, wherever the split was.
            let mut from_at = start;
            for (id, old) in free {
                let mut best: Option<(usize, usize)> = None;
                for at in from_at..i {
                    let score = body.get(at).map_or(0, |b| likeness(&old, b));
                    if best.is_none_or(|(_, s)| score > s) {
                        best = Some((at, score));
                    }
                }
                let Some((at, _)) = best else { break };
                used.insert(id.clone());
                given.push((at, id));
                from_at = at + 1;
            }
        }
        for (at, id) in given {
            if let Some(slot) = ids.get_mut(at) {
                *slot = Some(id);
            }
        }
        let mut ops = Vec::new();
        let mut now: Vec<(String, Arc<Block>)> = Vec::with_capacity(body.len());
        for (b, id) in body.iter().zip(ids) {
            let was = id.as_deref().and_then(|id| place.get(id)).and_then(|p| synced.get(*p)).map(|(_, old)| old.clone());
            let id = match id {
                Some(id) => id,
                None => {
                    let id = self.new_id();
                    used.insert(id.clone());
                    id
                }
            };
            let block = || serde_json::to_value(&**b).unwrap_or(Value::Null);
            match was {
                Some(old) if Arc::ptr_eq(&old, b) || *old == **b => {}
                Some(_) => ops.push(json!({"op": "set", "id": id, "block": block()})),
                None => ops.push(json!({"op": "insert", "id": id, "after": now.last().map(|(p, _)| p.clone()), "block": block()})),
            }
            self.know(b, &id);
            now.push((id, b.clone()));
        }
        for (id, _) in &synced {
            if !used.contains(id) {
                ops.push(json!({"op": "delete", "id": id}));
            }
        }
        self.synced = now;
        ops
    }

    fn index(&self, body: &Blocks, id: &str) -> Option<usize> {
        body.iter().position(|b| self.id_of(b) == Some(id))
    }
}

/// One change from someone else, its block already made.
struct Remote {
    id: String,
    after: Option<String>,
    before: Option<String>,
    /// `None` takes the block away.
    block: Option<Arc<Block>>,
    /// Put in if it is not there (`insert`), or only replace (`set`).
    insert: bool,
}

fn put(state: &State, body: &mut Blocks, r: &Remote, order: Option<&[String]>) {
    let at = state.index(body, &r.id);
    match (&r.block, at) {
        (Some(b), Some(i)) => {
            if let Some(slot) = body.get_mut(i) {
                *slot = b.clone();
            }
        }
        (Some(b), None) if r.insert && order.is_some_and(|o| o.contains(&r.id)) => {
            // After the nearest block before it, in everyone's order, that this body has: a body
            // from an older undo step, which lacks its neighbours, still gets it in its place.
            let order = order.unwrap_or(&[]);
            let at = order.iter().position(|id| *id == r.id).unwrap_or(0);
            let i = order.get(..at).unwrap_or(&[]).iter().rev().find_map(|id| state.index(body, id)).map_or(0, |i| i + 1);
            body.insert(i.min(body.len()), b.clone());
        }
        (Some(b), None) if r.insert => {
            let after = r.after.as_deref().and_then(|a| state.index(body, a)).map(|i| i + 1);
            let before = r.before.as_deref().and_then(|a| state.index(body, a));
            let i = match (after, before) {
                (Some(i), _) | (None, Some(i)) => i,
                (None, None) if r.after.is_none() => 0,
                (None, None) => body.len(),
            };
            body.insert(i.min(body.len()), b.clone());
        }
        (Some(_), None) => {}
        (None, Some(i)) => {
            body.remove(i);
        }
        (None, None) => {}
    }
}

/// Where a body position's block is by id, to find it again after the blocks moved.
fn hold(state: &State, body: &Blocks, p: &Pos) -> Option<String> {
    if p.story != StoryRef::Body {
        return None;
    }
    let i = *p.path.0.first()? as usize;
    body.get(i).and_then(|b| state.id_of(b)).map(str::to_string)
}

fn find(state: &State, body: &Blocks, p: &mut Pos, held: Option<String>) -> bool {
    let Some(id) = held else { return false };
    let Some(i) = state.index(body, &id) else { return false };
    let Some(first) = p.path.0.first_mut() else { return false };
    let moved = *first as usize != i;
    *first = i as u32;
    moved
}

fn with_state<T>(s: &Session, f: impl FnOnce(&mut State) -> T) -> T {
    STATES.with(|all| f(all.borrow_mut().entry(s.document_id()).or_default()))
}

fn pull(s: &mut Session, v: &Value) -> CmdResult {
    let body = s.doc.body.clone();
    let s_focus = s.sel.focus.clone();
    // The whole document, for someone joining: styles, numbering, headers, footers, notes, settings.
    let document = (v.get("all").and_then(Value::as_bool) == Some(true)).then(|| serde_json::to_value(&s.doc).unwrap_or(Value::Null));
    with_state(s, |state| {
        if state.site.is_empty() {
            let site = v.get("site").and_then(Value::as_str).unwrap_or("").trim();
            if site.is_empty() {
                return Err(CmdError::Params("collab.pull: the first call names this person's site".into()));
            }
            state.site = site.to_string();
        }
        let mut ops = std::mem::take(&mut state.pending);
        ops.extend(state.diff(&body));
        let order: Vec<&str> = state.synced.iter().map(|(id, _)| id.as_str()).collect();
        // Where this person is, by block id, so it means the same in everyone's document.
        let caret = hold(state, &body, &s_focus).map(|id| json!({"id": id, "off": s_focus.off}));
        let mut out = json!({"site": state.site, "ops": ops, "order": order, "caret": caret});
        if v.get("all").and_then(Value::as_bool) == Some(true) {
            let blocks: Vec<Value> =
                state.synced.iter().map(|(id, b)| json!({"id": id, "block": serde_json::to_value(&**b).unwrap_or(Value::Null)})).collect();
            if let Some(o) = out.as_object_mut() {
                o.insert("blocks".into(), Value::Array(blocks));
                o.insert("document".into(), document.unwrap_or(Value::Null));
            }
        }
        Ok(out)
    })
}

fn apply(s: &mut Session, v: &Value) -> CmdResult {
    let list = v.get("ops").and_then(Value::as_array).ok_or_else(|| CmdError::Params("collab.apply: ops".into()))?;
    let mut remote = Vec::with_capacity(list.len());
    for op in list {
        let kind = op.get("op").and_then(Value::as_str).unwrap_or("");
        let id = op.get("id").and_then(Value::as_str).ok_or_else(|| CmdError::Params("collab.apply: an op without an id".into()))?.to_string();
        let text = |k: &str| op.get(k).and_then(Value::as_str).map(str::to_string);
        let block = match kind {
            "delete" => None,
            "set" | "insert" => {
                let b: Block = serde_json::from_value(op.get("block").cloned().unwrap_or(Value::Null))
                    .map_err(|e| CmdError::Params(format!("collab.apply: block {id}: {e}")))?;
                Some(Arc::new(b))
            }
            other => return Err(CmdError::Params(format!("collab.apply: unknown op `{other}`"))),
        };
        remote.push(Remote { id, after: text("after"), before: text("before"), block, insert: kind == "insert" });
    }
    let order: Option<Vec<String>> = v.get("order").and_then(|o| serde_json::from_value(o.clone()).ok());
    let order = order.as_deref();
    let mut body = s.doc.body.clone();
    let mut sel = s.sel.clone();
    // Each changed block as it was here just before.
    let mut before: HashMap<String, Arc<Block>> = HashMap::new();
    let (moved, typed_in) = with_state(s, |state| {
        if state.site.is_empty() {
            return Err(CmdError::Failed("collab.apply: collab.pull has not been called for this document".into()));
        }
        // What this person changed and has not said yet is found first, so every block has its id.
        let mine = state.diff(&body);
        state.pending.extend(mine);
        for r in &remote {
            if let Some(b) = &r.block {
                state.know(b, &r.id);
                state.theirs.insert(addr(b));
            }
            if let Some(i) = state.index(&body, &r.id)
                && let Some(old) = body.get(i)
            {
                before.insert(r.id.clone(), old.clone());
            }
        }
        let anchor = hold(state, &body, &sel.anchor);
        let focus = hold(state, &body, &sel.focus);
        for r in &remote {
            put(state, &mut body, r, order);
        }
        // Their change in the paragraph this person is typing in ends the typing step, so what is
        // typed next is a step of its own, undone without taking their change back.
        let typed_in = focus.as_ref().is_some_and(|id| remote.iter().any(|r| r.id == *id));
        let a = find(state, &body, &mut sel.anchor, anchor.clone());
        let f = find(state, &body, &mut sel.focus, focus.clone());
        // In a paragraph they changed, the caret keeps its place among the words that are still there.
        for (pos, held) in [(&mut sel.anchor, &anchor), (&mut sel.focus, &focus)] {
            if pos.path.0.len() == 1
                && let Some(id) = held
                && let Some(old) = before.get(id).and_then(|b| b.as_para())
                && let Some(new) = state.index(&body, id).and_then(|i| body.get(i)).and_then(|b| b.as_para())
            {
                pos.off = moved_offset(&old.text, &new.text, pos.off);
            }
        }
        Ok((a || f, typed_in))
    })?;
    s.collab_each_step(|doc, sel| {
        with_state_by(|state| {
            let anchor = hold(state, &doc.body, &sel.anchor);
            let focus = hold(state, &doc.body, &sel.focus);
            for r in &remote {
                // A step that holds an older version of the block than the one being replaced
                // keeps it: this person changed the block since, and undoing to that step takes
                // their own change back, and with it the other person's (see `collab.undoImpact`).
                if r.block.is_some()
                    && let Some(i) = state.index(&doc.body, &r.id)
                    && let (Some(held), Some(old)) = (doc.body.get(i), before.get(&r.id))
                    && !(Arc::ptr_eq(held, old) || **held == **old)
                {
                    state.overridden.insert(addr(held));
                    continue;
                }
                put(state, &mut doc.body, r, order);
            }
            find(state, &doc.body, &mut sel.anchor, anchor);
            find(state, &doc.body, &mut sel.focus, focus);
        });
        doc.ensure_nonempty();
        sel.anchor = doc.clamp(&sel.anchor);
        sel.focus = doc.clamp(&sel.focus);
    });
    s.doc.body = body;
    s.doc.ensure_nonempty();
    s.sel = sel;
    s.collab_after_remote(moved, typed_in);
    let body = s.doc.body.clone();
    with_state(s, |state| {
        // A paragraph `ensure_nonempty` added is this person's: the next pull says so.
        let synced: Vec<(String, Arc<Block>)> =
            body.iter().filter_map(|b| state.id_of(b).map(|id| (id.to_string(), b.clone()))).collect();
        state.synced = synced;
    });
    Ok(json!({"applied": remote.len()}))
}

/// The blocks Undo (or Redo) would change that hold someone else's change: taking the step takes
/// their change back too, so the host asks them first.
fn impact(s: &Session, redo: bool) -> Vec<String> {
    let Some(step) = s.collab_step_body(redo) else { return Vec::new() };
    with_state(s, |state| {
        let mut blocks = Vec::new();
        for b in &s.doc.body {
            if !state.theirs.contains(&addr(b)) {
                continue;
            }
            let Some(id) = state.id_of(b) else { continue };
            if let Some(i) = state.index(&step, id)
                && let Some(held) = step.get(i)
                && state.overridden.contains(&addr(held))
                && !(Arc::ptr_eq(held, b) || **held == **b)
            {
                blocks.push(id.to_string());
            }
        }
        blocks
    })
}

fn undo_impact(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"blocks": impact(s, v.get("redo").and_then(Value::as_bool) == Some(true))}))
}

/// The host says the people whose changes the next Undo (or Redo) takes back have agreed.
fn grant(s: &mut Session, v: &Value) -> CmdResult {
    let redo = v.get("redo").and_then(Value::as_bool) == Some(true);
    let blocks = impact(s, redo);
    with_state(s, |state| state.granted = Some((redo, blocks.clone())));
    Ok(json!({"blocks": blocks}))
}

/// Asked by Undo and Redo themselves, however they were reached (a key, the toolbar, a command):
/// a step that takes back someone else's change is refused until the host has their agreement
/// for exactly those blocks.
pub(crate) fn gate(s: &Session, redo: bool, id: &str) -> Result<(), CmdError> {
    let blocks = impact(s, redo);
    let granted = with_state(s, |state| state.granted.take());
    if blocks.is_empty() || granted == Some((redo, blocks)) {
        return Ok(());
    }
    Err(CmdError::Disabled(format!("{id}: this would take back a change someone else made; they are asked first")))
}

/// Joining: the whole document someone else holds replaces this one, its blocks under their ids.
/// Nothing of the document before is kept, and there is no step to undo.
fn adopt(s: &mut Session, v: &Value) -> CmdResult {
    let doc: wordcraft_doc::Document =
        serde_json::from_value(v.get("document").cloned().unwrap_or(Value::Null)).map_err(|e| CmdError::Params(format!("collab.adopt: document: {e}")))?;
    let ids: Vec<String> = v.get("ids").and_then(|i| serde_json::from_value(i.clone()).ok()).ok_or_else(|| CmdError::Params("collab.adopt: ids".into()))?;
    if ids.len() != doc.body.len() {
        return Err(CmdError::Params(format!("collab.adopt: {} ids for {} blocks", ids.len(), doc.body.len())));
    }
    let site = with_state(s, |state| state.site.clone());
    let site = v.get("site").and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty()).unwrap_or(site);
    if site.is_empty() {
        return Err(CmdError::Params("collab.adopt: site".into()));
    }
    STATES.with(|all| all.borrow_mut().remove(&s.document_id()));
    s.set_document(doc);
    let body = s.doc.body.clone();
    with_state(s, |state| {
        state.site = site;
        for (b, id) in body.iter().zip(&ids) {
            state.know(b, id);
            state.theirs.insert(addr(b));
        }
        state.synced = body.iter().zip(&ids).map(|(b, id)| (id.clone(), b.clone())).collect();
    });
    Ok(json!({"blocks": ids.len()}))
}

thread_local! {
    /// The document `collab_each_step` is running for (its closure cannot borrow the session).
    static CURRENT: RefCell<u64> = const { RefCell::new(0) };
}

fn with_state_by<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let id = CURRENT.with(|c| *c.borrow());
    STATES.with(|all| f(all.borrow_mut().entry(id).or_default()))
}

fn apply_cmd(s: &mut Session, v: &Value) -> CmdResult {
    CURRENT.with(|c| *c.borrow_mut() = s.document_id());
    apply(s, v)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("collab.pull", "Shared Editing: My Changes", "Host", pull)
            .params(r#"{"site"?: string (this person's id prefix; needed on the first call), "all"?: bool} → {site, ops: [{op: "set"|"insert"|"delete", id, after?, block?}], order: [id], caret: {id, off} | null, blocks?: [{id, block}], document?}"#)
            .pure(),
        // Not `pure` in truth: it changes the document, but takes no undo step of its own.
        CommandSpec::new("collab.apply", "Shared Editing: Their Changes", "Host", apply_cmd)
            .params(r#"{"ops": [{op: "set"|"insert"|"delete", id, after?: id, before?: id, block?}], "order"?: [id] (every block in everyone's order; places an insert where its neighbours are missing)} → {applied}"#)
            .pure(),
        CommandSpec::new("collab.undoImpact", "Shared Editing: What Undo Takes Back of Theirs", "Host", undo_impact)
            .params(r#"{"redo"?: bool} → {blocks: [id]} (blocks the next Undo, or Redo, would change that hold someone else's change)"#)
            .pure(),
        CommandSpec::new("collab.grant", "Shared Editing: They Agreed to the Undo", "Host", grant)
            .params(r#"{"redo"?: bool} → {blocks: [id]} (the next Undo, or Redo, may take back these blocks' changes by others)"#)
            .pure(),
        CommandSpec::new("collab.adopt", "Shared Editing: Join", "Host", adopt)
            .params(r#"{"document": the whole document as collab.pull {all} gives it, "ids": [id] (its body blocks' ids, in order), "site"?: string} → {blocks}"#)
            .pure(),
    ]
}

#[cfg(test)]
mod tests;
