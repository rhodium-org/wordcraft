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
//! the engine (a CRDT the host holds). Styles, lists, headers, notes, comments and settings go as
//! whole entries (see `rest`); one changed by two people at once is one person's, not both.
//! Lists, parts, comments and drawing ids go by names unique everywhere, never by this person's
//! numbers for them, and pictures by names made from their bytes (see `names`). A picture goes
//! out as an entry of its own with the first value that names it (see `media`).
//! Not covered: parts kept from the file as they were (an OLE object's or a chart's own parts),
//! tracked changes two people make at once (the list of them is one entry), and blocks inside
//! table cells (a table is one block).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};
use wordcraft_doc::{Block, Blocks, Paragraph, Pos, StoryRef};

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
    /// What lists, parts and comments go by between people (see `names`).
    names: names::Names,
    /// Everything but the body, as entries, as the others have it too.
    rest: std::collections::BTreeMap<String, Value>,
    /// The place of each style and list among the others.
    rank: std::collections::BTreeMap<String, u64>,
    seen: Option<rest::Seen>,
    /// This person's changes outside the body found while applying someone else's, for the next
    /// pull.
    pending_rest: Vec<Value>,
    /// The other members' carets the host last gave (`collab.setOtherCarets`), drawn by the
    /// front end and kept out of the document, its undo steps and `collab.pull`.
    others: Vec<others::OtherCaret>,
}

/// While it lives, a new list, part or comment takes a number never used in the shared document
/// the command runs in.
pub(crate) struct Ids(Option<(u32, u32)>);

pub(crate) fn ids(s: &Session) -> Ids {
    let range = STATES.with(|all| {
        all.borrow_mut().get_mut(&s.document_id()).filter(|st| !st.site.is_empty()).map(|st| {
            st.names.see(&s.doc);
            (st.names.floor(), u32::MAX)
        })
    });
    Ids(wordcraft_doc::set_id_range(range))
}

impl Drop for Ids {
    fn drop(&mut self) {
        wordcraft_doc::set_id_range(self.0);
    }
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
            // Old and new are paired in order so that the pairs are, together, as alike as can
            // be: a paragraph split in two leaves its id with the half that holds more of its
            // words, and two paragraphs made one leave it the id of the one whose words it has.
            let (m, n) = (free.len(), i - start);
            if m.saturating_mul(n) > 40_000 {
                // Too many to weigh (a whole document replaced): in order, one for one.
                given.extend(free.into_iter().take(n).enumerate().map(|(k, (id, _))| (start + k, id)));
            } else {
                let score: Vec<Vec<usize>> =
                    free.iter().map(|(_, old)| (start..i).map(|at| body.get(at).map_or(0, |b| likeness(old, b))).collect()).collect();
                let cell = |t: &[Vec<usize>], a: usize, b: usize| t.get(a).and_then(|r| r.get(b)).copied().unwrap_or(0);
                let mut best = vec![vec![0usize; n + 1]; m + 1];
                for a in 1..=m {
                    for b in 1..=n {
                        let v = (cell(&best, a - 1, b - 1) + cell(&score, a - 1, b - 1)).max(cell(&best, a - 1, b)).max(cell(&best, a, b - 1));
                        if let Some(c) = best.get_mut(a).and_then(|r| r.get_mut(b)) {
                            *c = v;
                        }
                    }
                }
                let (mut a, mut b) = (m, n);
                while a > 0 && b > 0 {
                    let here = cell(&best, a, b);
                    if here == cell(&best, a - 1, b) {
                        a -= 1;
                    } else if here == cell(&best, a, b - 1) {
                        b -= 1;
                    } else {
                        if let Some((id, _)) = free.get(a - 1) {
                            used.insert(id.clone());
                            given.push((start + b - 1, id.clone()));
                        }
                        a -= 1;
                        b -= 1;
                    }
                }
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
            let site = self.site.clone();
            match was {
                Some(old) if Arc::ptr_eq(&old, b) || *old == **b => {}
                Some(_) => ops.push(json!({"op": "set", "id": id, "block": self.names.encode(&site, &**b)})),
                None => {
                    ops.push(json!({"op": "insert", "id": id, "after": now.last().map(|(p, _)| p.clone()), "block": self.names.encode(&site, &**b)}))
                }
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

/// Where this person is, by block id, so it means the same in everyone's document: the caret
/// (the selection's focus) and the selection's other end, the same way; `None` for a place
/// outside the body's top-level blocks, and no anchor without a caret.
fn place(state: &State, body: &Blocks, focus: &Pos, anchor: Option<&Pos>) -> (Option<Value>, Option<Value>) {
    let caret = hold(state, body, focus).map(|id| json!({"id": id, "off": focus.off}));
    let anchor = caret.as_ref().and(anchor).and_then(|a| hold(state, body, a).map(|id| json!({"id": id, "off": a.off})));
    (caret, anchor)
}

/// Where this person is now, as `collab.pull` would say it (`{caret, anchor}`), without taking
/// anything that leaves with the pull: for the front end to tell the host as soon as the caret
/// moves (the web app's `wordcraft:caret`), rather than when the host next pulls. `None` before
/// the first `collab.pull` of this document, which gives this person's blocks their ids, and
/// while the caret or the selection's other end is in a paragraph not yet sent to the others (a
/// new one): the next pull says that place, with the paragraph.
///
/// A paragraph this person changed since the last pull is a new block not yet given its id. It
/// is given it now, as `collab.apply` and [`others::placed`] do, and what changed goes on the
/// next pull: otherwise the caret in the paragraph being typed in would have no place at each
/// key. The next pull then says the same place, so a host that says each place once says it
/// once.
pub fn own_caret(s: &Session) -> Option<Value> {
    let body = &s.doc.body;
    let focus = &s.sel.focus;
    let anchor = if s.sel.is_collapsed() { None } else { Some(&s.sel.anchor) };
    with_state(s, |state| {
        if state.site.is_empty() {
            return None;
        }
        let unplaced =
            |p: &Pos| p.story == StoryRef::Body && p.path.0.first().and_then(|i| body.get(*i as usize)).is_some_and(|b| state.id_of(b).is_none());
        if unplaced(focus) || anchor.is_some_and(unplaced) {
            state.names.see(&s.doc);
            let mine = state.diff(body);
            state.pending.extend(mine);
        }
        let (caret, anchor) = place(state, body, focus, anchor);
        // A paragraph the others have not been sent yet (a new one, whose `insert` waits for the
        // next pull): a place in it would not be found on their side until then, so nothing is
        // said, and the pull says it with the paragraph.
        let unsent = |at: &Option<Value>| {
            at.as_ref()
                .and_then(|a| a.get("id"))
                .is_some_and(|id| state.pending.iter().any(|o| o.get("op") == Some(&json!("insert")) && o.get("id") == Some(id)))
        };
        if unsent(&caret) || unsent(&anchor) {
            return None;
        }
        Some(json!({"caret": caret, "anchor": anchor}))
    })
}

fn with_state<T>(s: &Session, f: impl FnOnce(&mut State) -> T) -> T {
    STATES.with(|all| f(all.borrow_mut().entry(s.document_id()).or_default()))
}

fn pull(s: &mut Session, v: &Value) -> CmdResult {
    let body = s.doc.body.clone();
    let s_focus = s.sel.focus.clone();
    // The other end of this person's selection; none when nothing is selected.
    let s_anchor = if s.sel.is_collapsed() { None } else { Some(s.sel.anchor.clone()) };
    let whole = &s.doc;
    with_state(s, |state| {
        if state.site.is_empty() {
            let site = v.get("site").and_then(Value::as_str).unwrap_or("").trim();
            if site.is_empty() {
                return Err(CmdError::Params("collab.pull: the first call names this person's site".into()));
            }
            state.site = site.to_string();
        }
        state.names.see(whole);
        let mut rest = std::mem::take(&mut state.pending_rest);
        rest.extend(state.pull_rest(whole));
        let mut ops = std::mem::take(&mut state.pending);
        ops.extend(state.diff(&body));
        let order: Vec<&str> = state.synced.iter().map(|(id, _)| id.as_str()).collect();
        let (caret, anchor) = place(state, &body, &s_focus, s_anchor.as_ref());
        let all = v.get("all").and_then(Value::as_bool) == Some(true);
        let blocks: Option<Vec<Value>> = all.then(|| {
            let (site, synced) = (state.site.clone(), state.synced.clone());
            synced.iter().map(|(id, b)| json!({"id": id, "block": state.names.encode(&site, &**b)})).collect()
        });
        // The pictures what leaves names, that have not gone out yet (with `all`, every one the
        // blocks name): last, once everything that leaves has been written.
        rest.extend(media::entries(state.names.take_met(all)));
        let mut out = json!({"site": state.site, "ops": ops, "order": order, "caret": caret, "anchor": anchor, "doc": rest});
        if let (Some(blocks), Some(o)) = (blocks, out.as_object_mut()) {
            o.insert("blocks".into(), Value::Array(blocks));
        }
        Ok(out)
    })
}

fn apply(s: &mut Session, v: &Value) -> CmdResult {
    let list = v.get("ops").and_then(Value::as_array).ok_or_else(|| CmdError::Params("collab.apply: ops".into()))?;
    // Their pictures first, so that each block of theirs is read with this person's key for the
    // pictures it names.
    let pictures = media::parse(v)?;
    let whole = &s.doc;
    with_state(s, |state| state.names.see(whole));
    let new: Vec<(String, Arc<Vec<u8>>)> = with_state(s, |state| {
        pictures
            .into_iter()
            .filter(|(name, _)| {
                let here = state.names.picture_key(name).is_some();
                if here {
                    state.names.sent(name);
                }
                !here
            })
            .collect()
    });
    if !new.is_empty() {
        for (name, bytes) in &new {
            s.doc.media.insert(name.clone(), bytes.clone());
        }
        // Every step holds them too: an Undo never takes away a picture someone else's block shows.
        s.collab_each_step(|doc, _| {
            for (name, bytes) in &new {
                doc.media.entry(name.clone()).or_insert_with(|| bytes.clone());
            }
        });
        with_state(s, |state| new.iter().for_each(|(name, bytes)| state.names.received(name, bytes)));
    }
    let mut remote = Vec::with_capacity(list.len());
    for op in list {
        let kind = op.get("op").and_then(Value::as_str).unwrap_or("");
        let id = op.get("id").and_then(Value::as_str).ok_or_else(|| CmdError::Params("collab.apply: an op without an id".into()))?.to_string();
        let text = |k: &str| op.get(k).and_then(Value::as_str).map(str::to_string);
        let block = match kind {
            "delete" => None,
            "set" | "insert" => {
                let b: Block = with_state(s, |state| state.names.decode(op.get("block").unwrap_or(&Value::Null)))
                    .map_err(|e| CmdError::Params(format!("collab.apply: block {id}: {e}")))?;
                Some(Arc::new(b))
            }
            other => return Err(CmdError::Params(format!("collab.apply: unknown op `{other}`"))),
        };
        remote.push(Remote { id, after: text("after"), before: text("before"), block, insert: kind == "insert" });
    }
    let order: Option<Vec<String>> = v.get("order").and_then(|o| serde_json::from_value(o.clone()).ok());
    let order = order.as_deref();
    // What they changed outside the body goes in first, so no block of theirs names a style, a
    // list or a note that is not here yet. It goes into every undo step too: Undo never takes
    // back someone else's style or header.
    let mut rest = rest::parse(v)?;
    let all = v.get("docAll").and_then(Value::as_bool) == Some(true);
    if !rest.is_empty() || all {
        let (rest, rank) = with_state(s, |state| {
            if !all {
                // What this person changed and has not sent stays theirs: it is sent on the next
                // pull, after the other person's, and so stands for everyone.
                let mine = state.pull_rest(&s.doc);
                rest.retain(|(k, _, _)| !mine.iter().any(|m| m.get("key").and_then(Value::as_str) == Some(k)));
                state.pending_rest.extend(mine);
            }
            state.take_rest(&s.doc, &mut rest, all);
            // From here on by this person's own numbers.
            state.own(&rest)
        })?;
        let (old_styles, old_lists) = (s.doc.styles.clone(), s.doc.numbering.clone());
        let mut doc = s.doc.clone();
        rest::patch_styles(&mut doc.styles, &rest, &rank)?;
        rest::patch_lists(&mut doc.numbering, &rest, &rank)?;
        rest::patch_other(&mut doc, &rest)?;
        let (styles, lists) = (doc.styles.clone(), doc.numbering.clone());
        s.doc = doc;
        s.collab_each_step(|doc, _| {
            // A step that shares the style sheet goes on sharing it.
            if Arc::ptr_eq(&doc.styles, &old_styles) {
                doc.styles = styles.clone();
            } else {
                let _ = rest::patch_styles(&mut doc.styles, &rest, &rank);
            }
            if Arc::ptr_eq(&doc.numbering, &old_lists) {
                doc.numbering = lists.clone();
            } else {
                let _ = rest::patch_lists(&mut doc.numbering, &rest, &rank);
            }
            let _ = rest::patch_other(doc, &rest);
        });
    }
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
        let synced: Vec<(String, Arc<Block>)> = body.iter().filter_map(|b| state.id_of(b).map(|id| (id.to_string(), b.clone()))).collect();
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

/// The part of `old` that `new` changed, as byte ranges: `(start, end in old, end in new)`. One
/// range, from the first difference to the last.
fn changed(old: &str, new: &str) -> (usize, usize, usize) {
    let head: usize = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let room = old.len().min(new.len()) - head;
    let mut tail = 0;
    for (a, b) in old.chars().rev().zip(new.chars().rev()) {
        if a != b || tail + a.len_utf8() > room {
            break;
        }
        tail += a.len_utf8();
    }
    (head, old.len() - tail, new.len() - tail)
}

/// The same, found from the end first: where the words either side of the change repeat, the two
/// place it differently (`A: ` before `Alpha` is at 0 this way and after the `A` the other).
fn changed_from_end(old: &str, new: &str) -> (usize, usize, usize) {
    let tail: usize = old.chars().rev().zip(new.chars().rev()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let room = old.len().min(new.len()) - tail;
    let mut head = 0;
    for (a, b) in old.chars().zip(new.chars()) {
        if a != b || head + a.len_utf8() > room {
            break;
        }
        head += a.len_utf8();
    }
    (head, old.len() - tail, new.len() - tail)
}

/// `from..to` of a paragraph, with its formatting and objects.
fn piece(p: &Paragraph, from: usize, to: usize) -> Result<Paragraph, CmdError> {
    let mut head = p.clone();
    let mut rest = head.split_off(from)?;
    rest.split_off(to - from)?;
    Ok(rest)
}

/// Two versions of a paragraph put together where they changed different parts of it. `None`
/// where they changed the same part, or one changed only formatting the other also touched.
/// This looks at characters alone: what it makes can still be at odds in meaning or in tone,
/// so it is a draft for a reviewer and is never adopted as it stands.
fn merged(base: &Paragraph, a: &Paragraph, b: &Paragraph) -> Result<Option<Paragraph>, CmdError> {
    if a == base {
        return Ok(Some(b.clone()));
    }
    if b == base || a == b {
        return Ok(Some(a.clone()));
    }
    if a.text == base.text || b.text == base.text {
        return Ok(None);
    }
    let props = match (a.props == base.props, b.props == base.props) {
        (_, true) => a.props.clone(),
        (true, false) => b.props.clone(),
        (false, false) if a.props == b.props => a.props.clone(),
        (false, false) => return Ok(None),
    };
    let (ca, cb) = (changed(&base.text, &a.text), changed(&base.text, &b.text));
    let ((first, f), (second, s)) = if ca.0 <= cb.0 { ((a, ca), (b, cb)) } else { ((b, cb), (a, ca)) };
    // Apart: the first ends before the second starts, or they touch and both replaced something.
    let apart = |f: (usize, usize, usize), s: (usize, usize, usize)| f.1 < s.0 || (f.1 == s.0 && f.0 < f.1 && s.0 < s.1);
    // However each change is placed, they must be apart, and the same way round.
    let (fe, se) = (changed_from_end(&base.text, &first.text), changed_from_end(&base.text, &second.text));
    if !(apart(f, s) && apart(fe, se) && apart(f, se) && apart(fe, s)) {
        return Ok(None);
    }
    let mut out = piece(first, 0, f.2)?;
    out.append(piece(base, f.1, s.0)?);
    out.append(piece(second, s.0, second.text.len())?);
    out.props = props;
    out.mark = if first.mark == base.mark { second.mark.clone() } else { first.mark.clone() };
    out.section = base.section.clone();
    Ok(Some(out))
}

/// A block as it leaves, by the names lists, notes and comments go by between people.
fn wire(s: &Session, b: Block) -> Value {
    with_state(s, |state| {
        state.names.see(&s.doc);
        let site = state.site.clone();
        state.names.encode(&site, &b)
    })
}

fn para_of(s: &Session, v: &Value, what: &str) -> Result<Paragraph, CmdError> {
    match with_state(s, |state| state.names.decode::<Block>(v)) {
        Ok(Block::Para(p)) => Ok(p),
        Ok(Block::Table(_)) => Err(CmdError::Params(format!("collab: {what} is a table"))),
        Err(e) => Err(CmdError::Params(format!("collab: {what}: {e}"))),
    }
}

/// A draft of several versions of one paragraph as one, for a reviewer to judge.
fn merge(s: &mut Session, v: &Value) -> CmdResult {
    let base = para_of(s, v.get("base").unwrap_or(&Value::Null), "base")?;
    let versions = v.get("versions").and_then(Value::as_array).ok_or_else(|| CmdError::Params("collab.merge: versions".into()))?;
    let mut so_far = base.clone();
    for (i, version) in versions.iter().enumerate() {
        let next = para_of(s, version, "a version")?;
        // Each further version is put together with what the ones before it made.
        let Some(m) = (if i == 0 { Some(next) } else { merged(&base, &so_far, &next)? }) else { return Ok(json!({"draft": null})) };
        so_far = m;
    }
    Ok(json!({"draft": wire(s, Block::Para(so_far.clone())), "text": so_far.text}))
}

/// The parts of `old` to replace to make it `new`, word by word: `(from, to in old, the words)`,
/// in order. Words that are in both, in the same order, are left alone.
fn word_changes<'a>(old: &str, new: &'a str) -> Vec<(usize, usize, &'a str)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split_inclusive(char::is_whitespace).collect(), new.split_inclusive(char::is_whitespace).collect());
    // Too long to line up word by word: one change, from the first difference to the last.
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        let (from, to, new_to) = changed(old, new);
        return vec![(from, to, new.get(from..new_to).unwrap_or(""))];
    }
    // The longest run of words common to both, by the usual table, read from the end.
    let width = b.len() + 1;
    let mut table = vec![0u32; (a.len() + 1) * width];
    let at = |i: usize, j: usize| i * width + j;
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let v = if a.get(i) == b.get(j) {
                table.get(at(i + 1, j + 1)).copied().unwrap_or(0) + 1
            } else {
                table.get(at(i + 1, j)).copied().unwrap_or(0).max(table.get(at(i, j + 1)).copied().unwrap_or(0))
            };
            if let Some(slot) = table.get_mut(at(i, j)) {
                *slot = v;
            }
        }
    }
    let mut out: Vec<(usize, usize, &str)> = Vec::new();
    let (mut i, mut j, mut off_a, mut off_b) = (0, 0, 0, 0);
    let mut open: Option<(usize, usize)> = None;
    loop {
        let same = i < a.len() && j < b.len() && a.get(i) == b.get(j);
        if same || (i == a.len() && j == b.len()) {
            if let Some((from_a, from_b)) = open.take() {
                out.push((from_a, off_a, new.get(from_b..off_b).unwrap_or("")));
            }
            if !same {
                break;
            }
            off_a += a.get(i).map_or(0, |w| w.len());
            off_b += b.get(j).map_or(0, |w| w.len());
            i += 1;
            j += 1;
            continue;
        }
        open.get_or_insert((off_a, off_b));
        let drop_old =
            j == b.len() || (i < a.len() && table.get(at(i + 1, j)).copied().unwrap_or(0) >= table.get(at(i, j + 1)).copied().unwrap_or(0));
        if drop_old {
            off_a += a.get(i).map_or(0, |w| w.len());
            i += 1;
        } else {
            off_b += b.get(j).map_or(0, |w| w.len());
            j += 1;
        }
    }
    out
}

/// A paragraph with its words made `text`: only the words that differ are replaced, so the
/// formatting and objects of the rest stay. `lost` counts objects that were among the replaced.
fn retext(s: &mut Session, v: &Value) -> CmdResult {
    let mut p = para_of(s, v.get("block").unwrap_or(&Value::Null), "block")?;
    let text = v.get("text").and_then(Value::as_str).ok_or_else(|| CmdError::Params("collab.retext: text".into()))?;
    let old = p.text.clone();
    let mut lost = 0;
    // From the end, so the places before it stay where they were.
    for (from, to, with) in word_changes(&old, text).into_iter().rev() {
        lost += old.get(from..to).map_or(0, |gone| gone.chars().filter(|c| *c == wordcraft_doc::para::OBJ).count());
        let props = p.props_at(if from < to { from + 1 } else { from }.min(p.text.len())).clone();
        p.delete(from, to)?;
        p.insert_text(from, with, &props)?;
    }
    Ok(json!({"block": wire(s, Block::Para(p)), "lost": lost}))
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
            .params(r#"{"site"?: string (begins every id this person gives a paragraph, a list, a note or a comment; needed on the first call, and never to be used again by another session, this person's own later ones included), "all"?: bool} → {site, doc: [{key, value | null, at?}] (a picture: key `media:<sha256 hex>.<ext>`, value its bytes in base64, sent once, with the first value naming it, and with every `all`), ops: [{op: "set"|"insert"|"delete", id, after?, block?}], order: [id], caret: {id, off} | null (where this person's caret is: the selection's focus), anchor: {id, off} | null (the selection's other end; null when nothing is selected), blocks?: [{id, block}], document?}"#)
            .pure(),
        // Not `pure` in truth: it changes the document, but takes no undo step of its own.
        CommandSpec::new("collab.apply", "Shared Editing: Their Changes", "Host", apply_cmd)
            .params(r#"{"ops": [{op: "set"|"insert"|"delete", id, after?: id, before?: id, block?}], "order"?: [id] (every block in everyone's order; places an insert where its neighbours are missing), "doc"?: [{key, value | null, at?}] (styles, lists, parts, settings and pictures as collab.pull gives them; a picture whose bytes are not the ones its name was made from is refused), "docAll"?: bool (joining: what is here and not in `doc` goes), "slot"?: number} → {applied}"#)
            .pure(),
        CommandSpec::new("collab.undoImpact", "Shared Editing: What Undo Takes Back of Theirs", "Host", undo_impact)
            .params(r#"{"redo"?: bool} → {blocks: [id]} (blocks the next Undo, or Redo, would change that hold someone else's change)"#)
            .pure(),
        CommandSpec::new("collab.merge", "Shared Editing: Draft of Versions as One", "Host", merge)
            .params(r#"{"base": block, "versions": [block]} → {draft: block | null, text?} (the versions put together where they changed different parts of the paragraph; null where they changed the same part; a draft for a reviewer, who also judges meaning and tone)"#)
            .pure(),
        CommandSpec::new("collab.retext", "Shared Editing: A Paragraph with Reviewed Words", "Host", retext)
            .params(r#"{"block": block, "text": string} → {block, lost} (the paragraph with its words made `text`, formatting kept outside the part that differs)"#)
            .pure(),
        CommandSpec::new("collab.setOtherCarets", "Shared Editing: Where the Others Are", "Host", others::set)
            .params(others::PARAMS)
            .pure(),
        CommandSpec::new("collab.grant", "Shared Editing: They Agreed to the Undo", "Host", grant)
            .params(r#"{"redo"?: bool} → {blocks: [id]} (the next Undo, or Redo, may take back these blocks' changes by others)"#)
            .pure(),
    ]
}

mod media;
mod names;
pub mod others;
mod rest;
#[cfg(test)]
mod tests;
