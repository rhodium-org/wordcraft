//! SPIKE (mesh-spike): two sessions kept the same through `collab.pull` and `collab.apply`.

use serde_json::{Value, json};
use wordcraft_doc::{Pos, StoryRef};

use crate::Session;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn texts(s: &Session) -> Vec<String> {
    s.doc.body.iter().filter_map(|b| b.as_para()).map(|p| p.text.clone()).collect()
}

fn ids(s: &mut Session) -> Vec<String> {
    let out = run(s, "collab.pull", json!({}));
    assert_eq!(out["ops"], json!([]), "nothing left to send");
    serde_json::from_value(out["order"].clone()).unwrap()
}

fn caret(s: &mut Session, block: usize, off: usize) {
    run(s, "caret.set", json!({"pos": {"story": "body", "path": [block], "off": off}}));
}

/// What `from` changed goes to `to`, as a host would carry it. Returns how many changes went.
fn ship(from: &mut Session, to: &mut Session) -> usize {
    let out = run(from, "collab.pull", json!({}));
    let mut ops: Vec<Value> = HELD.with(|h| std::mem::take(&mut *h.borrow_mut()));
    ops.extend(out["ops"].as_array().cloned().unwrap_or_default());
    run(to, "collab.apply", json!({"ops": ops, "order": out["order"]}));
    ops.len()
}

/// `a` with the lines given, and `b` joined to it holding the same blocks under the same ids.
fn pair(lines: &[&str]) -> (Session, Session) {
    let mut a = Session::new(wordcraft_doc::Document::new());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            run(&mut a, "text.newParagraph", json!({}));
        }
        run(&mut a, "text.insert", json!({"text": line}));
    }
    let mut b = join(&mut a);
    assert_eq!(a.doc, b.doc, "joined, styles and all");
    assert_eq!(texts(&a), texts(&b), "joined");
    assert_eq!(ids(&mut a), ids(&mut b), "joined under the same ids");
    assert!(!b.can_undo(), "joining is not a step to undo");
    (a, b)
}

/// Someone with a blank document of their own joins `a`'s, as a host would have them.
fn join(a: &mut Session) -> Session {
    let mut b = Session::new(wordcraft_doc::Document::new());
    let own = run(&mut b, "collab.pull", json!({"site": "b"}));
    let all = run(a, "collab.pull", json!({"site": "a", "all": true}));
    let mut ops = Vec::new();
    let mut after = Value::Null;
    for entry in all["blocks"].as_array().unwrap() {
        ops.push(json!({"op": "insert", "id": entry["id"], "after": after, "block": entry["block"]}));
        after = entry["id"].clone();
    }
    for id in own["order"].as_array().unwrap() {
        ops.push(json!({"op": "delete", "id": id}));
    }
    run(&mut b, "collab.apply", json!({"ops": ops, "doc": all["doc"], "docAll": true}));
    b
}

/// Everything `from` changed, in the body and outside it, goes to `to`.
fn ship_all(from: &mut Session, to: &mut Session) {
    let out = run(from, "collab.pull", json!({}));
    run(to, "collab.apply", json!({"ops": out["ops"], "order": out["order"], "doc": out["doc"]}));
}

/// What a reader sees of each paragraph: its words, the kind of list it is in, and its notes.
fn seen(s: &Session) -> Vec<(String, Option<String>, Vec<String>)> {
    let d = &s.doc;
    d.body
        .iter()
        .filter_map(|b| b.as_para())
        .map(|p| {
            let list = p.props.numbering.filter(|n| n.num != 0).map(|n| {
                let num = d.numbering.nums.iter().find(|x| x.id == n.num).expect("the list the paragraph names is here");
                let def = d.numbering.abstracts.iter().find(|a| a.id == num.abstract_id).expect("and its definition");
                format!("{:?}", def.levels[0].format)
            });
            let notes = p
                .objects
                .iter()
                .filter_map(|o| match o {
                    wordcraft_doc::InlineObject::NoteRef { id, .. } => Some(
                        d.parts
                            .get(id)
                            .expect("the note is here")
                            .blocks
                            .iter()
                            .filter_map(|b| b.as_para())
                            .map(|p| p.text.clone())
                            .collect::<String>(),
                    ),
                    _ => None,
                })
                .collect();
            (p.text.clone(), list, notes)
        })
        .collect()
}

#[test]
fn edits_in_different_paragraphs_reach_both() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut a, 0, 5);
    run(&mut a, "text.insert", json!({"text": " by A"}));
    caret(&mut b, 1, 4);
    run(&mut b, "text.insert", json!({"text": " by B"}));
    assert_eq!(ship(&mut a, &mut b), 1, "one paragraph changed, one change sent");
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), ["Alpha by A", "Beta by B"]);
    assert_eq!(texts(&a), texts(&b));
    assert_eq!(ids(&mut a), ids(&mut b));
}

#[test]
fn an_edited_paragraph_keeps_its_id_and_a_split_makes_one_new() {
    let (mut a, _b) = pair(&["Alpha", "Beta"]);
    let before = ids(&mut a);
    caret(&mut a, 0, 3);
    run(&mut a, "text.newParagraph", json!({}));
    let out = run(&mut a, "collab.pull", json!({}));
    let order: Vec<String> = serde_json::from_value(out["order"].clone()).unwrap();
    assert_eq!(texts(&a), ["Alp", "ha", "Beta"]);
    assert_eq!(order.len(), 3);
    assert_eq!(order.first(), before.first(), "the longer half, here the head, keeps the paragraph's id");
    assert_eq!(order.get(2), before.get(1), "the paragraph after is untouched");
    let kinds: Vec<&str> = out["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["set", "insert"]);
}

#[test]
fn the_caret_stays_in_its_paragraph_when_someone_adds_one_above() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut b, 1, 3);
    caret(&mut a, 0, 0);
    run(&mut a, "text.newParagraph", json!({}));
    caret(&mut a, 0, 0);
    run(&mut a, "text.insert", json!({"text": "Top"}));
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), ["Top", "Alpha", "Beta"]);
    assert_eq!(b.sel.focus, Pos::body(2, 3), "still after `Bet`");
    assert!(b.sel.is_collapsed());
    run(&mut b, "text.insert", json!({"text": "!"}));
    assert_eq!(texts(&b), ["Top", "Alpha", "Bet!a"]);
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), texts(&b));
}

#[test]
fn the_caret_survives_someone_changing_or_removing_its_paragraph() {
    let (mut a, mut b) = pair(&["Alpha", "Beta", "Gamma"]);
    caret(&mut b, 1, 4);
    caret(&mut a, 1, 0);
    run(&mut a, "select.range", json!({"anchor": {"story": "body", "path": [1], "off": 1}, "focus": {"story": "body", "path": [1], "off": 4}}));
    run(&mut a, "text.delete", json!({}));
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), ["Alpha", "B", "Gamma"]);
    assert_eq!(b.sel.focus, Pos::body(1, 1), "clamped to the shorter paragraph");
    run(&mut a, "select.range", json!({"anchor": {"story": "body", "path": [0], "off": 5}, "focus": {"story": "body", "path": [1], "off": 1}}));
    run(&mut a, "text.delete", json!({}));
    ship(&mut a, &mut b);
    assert_eq!(texts(&a), ["Alpha", "Gamma"]);
    assert_eq!(texts(&b), texts(&a));
    assert_eq!(b.sel.focus.story, StoryRef::Body);
    run(&mut b, "text.insert", json!({"text": "?"}));
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), texts(&b));
}

#[test]
fn undo_takes_back_only_this_persons_edit() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut b, 1, 4);
    run(&mut b, "text.insert", json!({"text": "X"}));
    ship(&mut b, &mut a);
    caret(&mut a, 0, 5);
    run(&mut a, "text.insert", json!({"text": " more"}));
    caret(&mut a, 1, 5);
    run(&mut a, "text.newParagraph", json!({}));
    run(&mut a, "text.insert", json!({"text": "Gamma"}));
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), ["Alpha more", "BetaX", "Gamma"]);
    assert!(b.can_undo(), "their changes left B's own step in place");
    run(&mut b, "edit.undo", json!({}));
    assert_eq!(texts(&b), ["Alpha more", "Beta", "Gamma"], "B's X is gone; A's words and paragraph stay");
    assert!(!b.can_undo(), "their changes added no step to B's undo");
    assert_eq!(ship(&mut b, &mut a), 1, "the undo is one changed paragraph");
    assert_eq!(texts(&a), texts(&b));
    run(&mut b, "edit.redo", json!({}));
    assert_eq!(texts(&b), ["Alpha more", "BetaX", "Gamma"], "redo keeps A's changes too");
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), texts(&b));
    assert_eq!(ids(&mut a), ids(&mut b));
}

#[test]
fn formatting_and_a_table_cross_whole() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    run(&mut a, "select.range", json!({"anchor": {"story": "body", "path": [0], "off": 0}, "focus": {"story": "body", "path": [0], "off": 5}}));
    run(&mut a, "format.bold", json!({}));
    caret(&mut a, 1, 4);
    run(&mut a, "insert.table", json!({"rows": 2, "cols": 2}));
    ship(&mut a, &mut b);
    assert_eq!(a.doc.body, b.doc.body, "the same blocks, formatting and table included");
    assert_eq!(ids(&mut a), ids(&mut b));
}

#[test]
fn a_paragraph_split_at_its_start_keeps_its_id_with_its_words() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    let before = ids(&mut a);
    caret(&mut b, 0, 3);
    caret(&mut a, 0, 0);
    run(&mut a, "text.newParagraph", json!({}));
    caret(&mut a, 0, 0);
    run(&mut a, "text.insert", json!({"text": "Top"}));
    let after = ids_after(&mut a);
    assert_eq!(after.get(1), before.first(), "`Alpha` is the paragraph it was");
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), ["Top", "Alpha", "Beta"]);
    assert_eq!(b.sel.focus, Pos::body(1, 3), "B's caret is still after `Alp`");
}

fn ids_after(s: &mut Session) -> Vec<String> {
    // Read-only: the order as of the last pull plus what a pull now would add is what `ids` gives,
    // but `ids` insists nothing is waiting, so the waiting changes are kept for the next `ship`.
    let out = run(s, "collab.pull", json!({}));
    let ops = out["ops"].as_array().cloned().unwrap_or_default();
    HELD.with(|h| h.borrow_mut().extend(ops));
    serde_json::from_value(out["order"].clone()).unwrap()
}

thread_local! {
    static HELD: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[test]
fn undo_past_paragraphs_someone_wrote_between_leaves_theirs_in_place() {
    let (mut a, mut b) = pair(&["Alpha", "Omega"]);
    caret(&mut a, 0, 5);
    run(&mut a, "text.newParagraph", json!({}));
    run(&mut a, "text.insert", json!({"text": "A1"}));
    run(&mut a, "text.newParagraph", json!({}));
    run(&mut a, "text.insert", json!({"text": "A2"}));
    ship(&mut a, &mut b);
    caret(&mut b, 1, 2);
    run(&mut b, "text.newParagraph", json!({}));
    run(&mut b, "text.insert", json!({"text": "B1"}));
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), ["Alpha", "A1", "B1", "A2", "Omega"]);
    let mut undone = 0;
    while texts(&a).len() > 3 {
        run(&mut a, "edit.undo", json!({}));
        undone += 1;
    }
    assert_eq!(texts(&a), ["Alpha", "B1", "Omega"], "A's paragraphs are gone and B's is where it was");
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), texts(&a));
    assert_eq!(ids(&mut a), ids(&mut b));
    for _ in 0..undone {
        run(&mut a, "edit.redo", json!({}));
    }
    ship(&mut a, &mut b);
    assert_eq!(texts(&a), ["Alpha", "A1", "B1", "A2", "Omega"], "redo brings A's back around B's");
    assert_eq!(texts(&b), texts(&a));
    assert_eq!(ids(&mut a), ids(&mut b));
}

#[test]
fn undoing_typing_someone_has_since_changed_takes_their_change_too_and_says_so() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut a, 0, 5);
    run(&mut a, "text.insert", json!({"text": " mine"}));
    caret(&mut a, 1, 4);
    run(&mut a, "text.insert", json!({"text": " also mine"}));
    ship(&mut a, &mut b);
    caret(&mut b, 0, 0);
    run(&mut b, "text.insert", json!({"text": "Theirs "}));
    ship(&mut b, &mut a);
    let first = ids(&mut a).first().cloned().unwrap();
    // The newest step is A's typing in `Beta`, which B never touched: nothing of B's is at stake.
    assert_eq!(run(&mut a, "collab.undoImpact", json!({}))["blocks"], json!([]));
    run(&mut a, "edit.undo", json!({}));
    assert_eq!(texts(&a), ["Theirs Alpha mine", "Beta"], "B's change to the other paragraph stays");
    // The next is A's typing in `Alpha`, which B has changed since.
    assert_eq!(run(&mut a, "collab.undoImpact", json!({}))["blocks"], json!([first]));
    assert!(a.run("edit.undo", &json!({})).is_err(), "Undo itself refuses until they have agreed");
    assert_eq!(texts(&a), ["Theirs Alpha mine", "Beta"]);
    run(&mut a, "collab.grant", json!({}));
    run(&mut a, "edit.undo", json!({}));
    assert_eq!(texts(&a), ["Alpha", "Beta"], "A's typing is undone, and B's change with it");
    ship(&mut a, &mut b);
    assert_eq!(texts(&b), texts(&a));
    assert_eq!(run(&mut a, "collab.undoImpact", json!({"redo": true}))["blocks"], json!([]), "redo puts B's change back: nothing of theirs is lost");
    run(&mut a, "edit.redo", json!({}));
    assert_eq!(texts(&a), ["Theirs Alpha mine", "Beta"]);
    assert!(a.run("edit.undo", &json!({})).is_err(), "and undoing it again asks again");
}

#[test]
fn a_joiner_is_given_the_whole_document() {
    let mut a = Session::new(crate::sample::sample_document());
    let mut b = join(&mut a);
    assert_eq!(a.doc, b.doc, "under the numbers it was written with");
    assert_eq!(a.doc.body, b.doc.body);
    assert_eq!(a.doc.parts.len(), b.doc.parts.len(), "headers and footers");
    assert!(*a.doc.styles == *b.doc.styles, "styles");
    assert!(*a.doc.numbering == *b.doc.numbering, "list numbering");
    assert!(!b.can_undo(), "joining is not a step to undo");
    assert_eq!(ids(&mut a), ids(&mut b));
    caret(&mut b, 0, 0);
    run(&mut b, "text.insert", json!({"text": "B: "}));
    assert_eq!(ship(&mut b, &mut a), 1);
    assert_eq!(a.doc.body, b.doc.body);
}

#[test]
fn the_caret_is_told_by_block_id() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut b, 1, 3);
    let was = run(&mut b, "collab.pull", json!({}))["caret"].clone();
    caret(&mut a, 0, 0);
    run(&mut a, "text.newParagraph", json!({}));
    ship(&mut a, &mut b);
    let now = run(&mut b, "collab.pull", json!({}))["caret"].clone();
    assert_eq!(was, now, "the same block and offset, though the block is now third");
    assert_eq!(now["off"], json!(3));
}

#[test]
fn typing_after_their_change_in_the_same_paragraph_is_a_step_of_its_own() {
    let (mut a, mut b) = pair(&["Alpha"]);
    caret(&mut a, 0, 5);
    run(&mut a, "text.insert", json!({"text": " one"}));
    ship(&mut a, &mut b);
    caret(&mut b, 0, 0);
    run(&mut b, "text.insert", json!({"text": "Theirs "}));
    ship(&mut b, &mut a);
    run(&mut a, "text.insert", json!({"text": " two"}));
    assert_eq!(texts(&a), ["Theirs Alpha one two"]);
    assert_eq!(run(&mut a, "collab.undoImpact", json!({}))["blocks"], json!([]), "undoing ` two` takes nothing of theirs");
    run(&mut a, "edit.undo", json!({}));
    assert_eq!(texts(&a), ["Theirs Alpha one"]);
    assert!(a.run("edit.undo", &json!({})).is_err(), "the step before it is the one they changed after");
}

/// `Alpha beta gamma delta` with `beta` bold, and versions of it as two people would leave it.
fn versions_of(edits: &[(usize, usize, &str)]) -> (Value, Vec<Value>) {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "text.insert", json!({"text": "Alpha beta gamma delta"}));
    run(&mut s, "select.range", json!({"anchor": {"story": "body", "path": [0], "off": 6}, "focus": {"story": "body", "path": [0], "off": 10}}));
    run(&mut s, "format.bold", json!({}));
    let base = serde_json::to_value(&*s.doc.body[0]).unwrap();
    let mut out = Vec::new();
    for (from, to, with) in edits {
        let mut v = Session::new(wordcraft_doc::Document::new());
        v.doc.body = s.doc.body.clone();
        run(
            &mut v,
            "select.range",
            json!({"anchor": {"story": "body", "path": [0], "off": from}, "focus": {"story": "body", "path": [0], "off": to}}),
        );
        run(&mut v, "text.insert", json!({"text": with}));
        out.push(serde_json::to_value(&*v.doc.body[0]).unwrap());
    }
    (base, out)
}

fn bold_words(block: &Value) -> Vec<String> {
    let text = block["text"].as_str().unwrap();
    let mut at = 0;
    let mut out = Vec::new();
    for r in block["runs"].as_array().unwrap() {
        let len = r["len"].as_u64().unwrap() as usize;
        if r["props"]["bold"] == json!(true) {
            out.push(text[at..at + len].to_string());
        }
        at += len;
    }
    out
}

#[test]
fn versions_that_changed_different_parts_make_a_draft_with_formatting_kept() {
    let (base, versions) = versions_of(&[(0, 5, "First"), (17, 22, "last")]);
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "collab.merge", json!({"base": base, "versions": versions}));
    assert_eq!(out["text"], json!("First beta gamma last"));
    assert_eq!(bold_words(&out["draft"]), ["beta"], "the bold word is still bold, and only it");
}

#[test]
fn versions_that_changed_the_same_part_make_no_draft() {
    let (base, versions) = versions_of(&[(11, 16, "GAMMA"), (11, 16, "gamut")]);
    let mut s = Session::new(wordcraft_doc::Document::new());
    assert_eq!(run(&mut s, "collab.merge", json!({"base": base, "versions": versions}))["draft"], Value::Null);
    let (base, versions) = versions_of(&[(0, 0, "A: "), (0, 0, "B: ")]);
    assert_eq!(run(&mut s, "collab.merge", json!({"base": base, "versions": versions}))["draft"], Value::Null, "both added at the same place");
}

#[test]
fn reviewed_words_go_into_the_paragraph_with_formatting_kept() {
    let (base, _) = versions_of(&[]);
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "collab.retext", json!({"block": base, "text": "Alpha beta gamma, then delta at last"}));
    assert_eq!(out["block"]["text"], json!("Alpha beta gamma, then delta at last"));
    assert_eq!(bold_words(&out["block"]), ["beta"]);
    assert_eq!(out["lost"], json!(0));
}

#[test]
fn reviewed_words_changed_either_side_of_a_formatted_word_leave_it_formatted() {
    let (base, _) = versions_of(&[]);
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "collab.retext", json!({"block": base, "text": "First beta gamma and the last delta"}));
    assert_eq!(out["block"]["text"], json!("First beta gamma and the last delta"));
    assert_eq!(bold_words(&out["block"]), ["beta"], "changed before it and after it, and it is still bold, and only it");
    let same = run(&mut s, "collab.retext", json!({"block": base, "text": "Alpha beta gamma delta"}));
    assert_eq!(same["block"], base, "the same words change nothing");
    let all = run(&mut s, "collab.retext", json!({"block": base, "text": "Wholly other"}));
    assert_eq!(all["block"]["text"], json!("Wholly other"));
}

#[test]
fn undo_does_not_take_back_a_style_someone_else_changed() {
    let (mut a, mut b) = pair(&["One", "Two"]);
    caret(&mut b, 1, 3);
    run(&mut b, "text.insert", json!({"text": " more"}));
    run(&mut a, "styles.create", json!({"name": "House"}));
    let out = run(&mut a, "collab.pull", json!({}));
    assert!(out["doc"].as_array().is_some_and(|d| d.iter().any(|op| op["key"] == "style:House")), "the new style is what changed: {}", out["doc"]);
    run(&mut b, "collab.apply", json!({"ops": [], "doc": out["doc"]}));
    assert!(b.doc.styles.styles.iter().any(|s| s.name == "House"));
    run(&mut b, "edit.undo", json!({}));
    assert_eq!(texts(&b), ["One", "Two"], "their own typing is undone");
    assert!(b.doc.styles.styles.iter().any(|s| s.name == "House"), "the other person's style stays");
    assert!(a.doc.styles == b.doc.styles, "both have one style sheet");
    assert_eq!(run(&mut b, "collab.pull", json!({}))["doc"], json!([]), "and nothing of it is sent back");
}

#[test]
fn two_who_each_make_a_list_and_a_note_at_once_both_keep_theirs() {
    let (mut a, mut b) = pair(&["One", "Two"]);
    for (s, at, list, note) in [(&mut a, 0, "para.numbering", "A's note"), (&mut b, 1, "para.bullets", "B's note")] {
        caret(s, at, 0);
        run(s, list, json!({}));
        caret(s, at, 3);
        run(s, "references.footnote", json!({"text": note}));
    }
    // Each gave theirs the same numbers.
    assert_eq!(a.doc.numbering.nums.iter().map(|n| n.id).collect::<Vec<_>>(), b.doc.numbering.nums.iter().map(|n| n.id).collect::<Vec<_>>());
    assert_eq!(a.doc.parts.keys().collect::<Vec<_>>(), b.doc.parts.keys().collect::<Vec<_>>());
    ship_all(&mut a, &mut b);
    ship_all(&mut b, &mut a);
    let both = seen(&a);
    assert_eq!(both, seen(&b));
    assert_eq!(both.len(), 2);
    assert_ne!(both[0].1, both[1].1, "two lists of different kinds: {both:?}");
    assert!(both[0].1.is_some() && both[1].1.is_some());
    assert_eq!((both[0].2.clone(), both[1].2.clone()), (vec!["\u{fffc} A's note".to_string()], vec!["\u{fffc} B's note".to_string()]));
    for s in [&a, &b] {
        assert_eq!(s.doc.numbering.nums.len(), 2);
        assert_eq!(s.doc.parts.len(), 2);
        assert!(s.doc.numbering.nums.iter().all(|n| n.id < 100) && s.doc.parts.keys().all(|id| *id < 100), "numbers stay small");
    }
    // Two lists added at once are in the same order for both.
    let kinds = |s: &Session| {
        let n = &s.doc.numbering;
        n.nums.iter().map(|x| format!("{:?}", n.abstracts.iter().find(|d| d.id == x.abstract_id).unwrap().levels[0].format)).collect::<Vec<_>>()
    };
    assert_eq!(kinds(&a), kinds(&b));
    // Holding the same under different numbers, neither has anything to send.
    for s in [&mut a, &mut b] {
        let out = run(s, "collab.pull", json!({}));
        assert_eq!((&out["ops"], &out["doc"]), (&json!([]), &json!([])));
    }
}

#[test]
fn a_number_is_not_given_to_a_second_list() {
    let (mut a, mut b) = pair(&["One"]);
    run(&mut a, "para.numbering", json!({}));
    let first = run(&mut a, "collab.pull", json!({}));
    let name = |out: &Value| {
        out["doc"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| !op["value"].is_null())
            .filter_map(|op| op["key"].as_str())
            .find(|k| k.starts_with("num:"))
            .map(str::to_string)
    };
    let one = name(&first).expect("the list was sent");
    run(&mut b, "collab.apply", json!({"ops": first["ops"], "order": first["order"], "doc": first["doc"]}));
    run(&mut a, "edit.undo", json!({}));
    run(&mut a, "para.bullets", json!({}));
    let second = run(&mut a, "collab.pull", json!({}));
    let two = name(&second).expect("the second list was sent");
    assert_ne!(one, two, "a list made after another was undone is not the first under its name");
    run(&mut b, "collab.apply", json!({"ops": second["ops"], "order": second["order"], "doc": second["doc"]}));
    assert_eq!(seen(&a), seen(&b));
    assert_eq!(run(&mut b, "collab.pull", json!({}))["doc"], json!([]));
}

#[test]
fn a_paragraph_that_names_a_list_before_the_list_has_come_is_in_it_once_it_has() {
    let (mut a, mut b) = pair(&["One"]);
    run(&mut a, "para.bullets", json!({}));
    let out = run(&mut a, "collab.pull", json!({}));
    // The paragraph first, its list after.
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"]}));
    let named = b.doc.body[0].as_para().unwrap().props.numbering.expect("the paragraph keeps the place of its list").num;
    assert!(!b.doc.numbering.nums.iter().any(|n| n.id == named), "which is not here yet");
    run(&mut b, "collab.apply", json!({"ops": [], "doc": out["doc"]}));
    assert!(b.doc.numbering.nums.iter().any(|n| n.id == named), "and is, once it has come");
    assert_eq!(seen(&a), seen(&b));
}

#[test]
fn nothing_leaves_with_this_persons_numbers_in_it() {
    // Every number here is one no name could be taken for.
    let mut a = Session::new(wordcraft_doc::Document::new());
    run(&mut a, "text.insert", json!({"text": "One"}));
    run(&mut a, "para.numbering", json!({}));
    run(&mut a, "references.footnote", json!({"text": "note"}));
    run(&mut a, "insert.header", json!({"text": "Header"}));
    run(&mut a, "insert.closeHeader", json!({}));
    run(&mut a, "select.all", json!({}));
    run(&mut a, "review.newComment", json!({"text": "a comment"}));
    // And the places a number is held that no command above reaches: a style in a list, a
    // reply to a comment, a section's header named inside a paragraph, a list inside a table.
    run(&mut a, "caret.docEnd", json!({}));
    run(&mut a, "insert.table", json!({"rows": 1, "cols": 1}));
    let shift = |id: u32| id + 48_211;
    let mut doc = a.doc.clone();
    {
        let list = doc.numbering.nums[0].id;
        std::sync::Arc::make_mut(&mut doc.styles).styles[0].para.numbering = Some(wordcraft_doc::props::NumRef { num: list, level: 0 });
        let (first, comment) = doc.comments.iter().next().map(|(id, c)| (*id, c.clone())).expect("a comment");
        doc.comments.insert(first + 1, wordcraft_doc::Comment { parent: Some(first), ..comment });
        let section = doc.last_section.clone();
        let table = doc.body.iter().position(|b| b.as_table().is_some()).expect("a table");
        let wordcraft_doc::Block::Table(t) = std::sync::Arc::make_mut(&mut doc.body[table]) else { panic!("a table") };
        let wordcraft_doc::Block::Para(inner) = std::sync::Arc::make_mut(&mut t.rows[0].cells[0].blocks[0]) else { panic!("a paragraph") };
        inner.props.numbering = Some(wordcraft_doc::props::NumRef { num: list, level: 0 });
        inner.section = Some(Box::new(section));
    }
    {
        use wordcraft_doc::shared_ids::{IdKind, Ids};
        let mut f = |_: IdKind, id: &mut u32| *id = shift(*id);
        doc.body.ids(&mut f);
        doc.last_section.ids(&mut f);
        doc.parts = std::mem::take(&mut doc.parts)
            .into_iter()
            .map(|(id, mut p)| {
                (shift(id), {
                    p.ids(&mut f);
                    p
                })
            })
            .collect();
        doc.comments = std::mem::take(&mut doc.comments)
            .into_iter()
            .map(|(id, mut c)| {
                (shift(id), {
                    c.ids(&mut f);
                    c
                })
            })
            .collect();
        std::sync::Arc::make_mut(&mut doc.styles).styles.iter_mut().for_each(|x| x.ids(&mut f));
        let lists = std::sync::Arc::make_mut(&mut doc.numbering);
        lists.abstracts.iter_mut().for_each(|x| x.ids(&mut f));
        lists.nums.iter_mut().for_each(|x| x.ids(&mut f));
    }
    let mut a = Session::new(doc.clone());
    let all = run(&mut Session::new(doc), "collab.pull", json!({"site": "a", "all": true}));
    let sent = serde_json::to_string(&json!([all["blocks"], all["doc"]])).unwrap();
    for n in 48_211..48_230u32 {
        // Its name may hold it (`a.n48212`); nothing else may.
        let bare = sent.match_indices(&n.to_string()).filter(|(at, _)| !sent[..*at].ends_with(|c: char| c.is_ascii_alphabetic())).count();
        assert_eq!(bare, 0, "{n} left as a number");
    }
    assert!(sent.contains("a.n482") && sent.contains("a.p482") && sent.contains("a.c482") && sent.contains("a.a482"), "each kind was met");
    // And someone who joins has it whole, under numbers of their own choosing or not.
    let b = join(&mut a);
    assert_eq!(seen(&a), seen(&b));
    // Numbers far above the joiner's own are not taken: theirs are small, and name the same things.
    let d = &b.doc;
    let list = d.numbering.nums.first().expect("the list").id;
    assert!(list < 100 && d.parts.keys().all(|id| *id < 100) && d.comments.keys().all(|id| *id < 100));
    assert!(d.numbering.abstracts.iter().any(|x| x.id == d.numbering.nums[0].abstract_id), "the list's definition");
    assert_eq!(d.styles.styles[0].para.numbering.map(|n| n.num), Some(list), "the style in the list");
    assert_eq!(d.comments.len(), 2);
    for c in d.comments.values() {
        assert!(d.parts.contains_key(&c.part), "a comment's words");
        assert!(c.parent.is_none_or(|p| d.comments.contains_key(&p)), "a reply's comment");
    }
    assert_eq!(d.comments.values().filter(|c| c.parent.is_some()).count(), 1);
    let header = d.last_section.headers.default.expect("the header");
    assert!(d.parts.contains_key(&header));
    let inner =
        d.body.iter().find_map(|b| b.as_table()).and_then(|t| t.rows[0].cells[0].blocks[0].as_para().cloned()).expect("the paragraph in the table");
    assert_eq!(inner.props.numbering.map(|n| n.num), Some(list), "the list inside the table");
    assert_eq!(inner.section.as_ref().and_then(|s| s.headers.default), Some(header), "the section's header named inside a paragraph");
}

#[test]
fn joining_a_document_that_has_sent_no_styles_yet_leaves_the_joiners_own() {
    let mut b = Session::new(wordcraft_doc::Document::new());
    run(&mut b, "collab.pull", json!({"site": "b"}));
    let had = b.doc.styles.styles.len();
    run(&mut b, "collab.apply", json!({"ops": [], "doc": [], "docAll": true}));
    assert_eq!(b.doc.styles.styles.len(), had);
}

#[test]
fn a_style_changed_here_and_not_yet_sent_is_not_lost_to_theirs_and_undo_keeps_what_they_added() {
    let (mut a, mut b) = pair(&["One"]);
    run(&mut a, "styles.create", json!({"name": "House"}));
    let made = run(&mut a, "collab.pull", json!({}));
    run(&mut b, "collab.apply", json!({"ops": [], "doc": made["doc"]}));
    // B changes the style and has not sent it when A's change to the same style, and a new
    // style of A's, arrive.
    run(&mut b, "styles.modify", json!({"style": "House", "chr": {"italic": true}}));
    run(&mut a, "styles.modify", json!({"style": "House", "chr": {"bold": true}}));
    run(&mut a, "styles.create", json!({"name": "Other"}));
    let theirs = run(&mut a, "collab.pull", json!({}));
    run(&mut b, "collab.apply", json!({"ops": [], "doc": theirs["doc"]}));
    let house = |s: &Session| s.doc.styles.styles.iter().find(|st| st.name == "House").cloned().unwrap();
    assert_eq!(house(&b).chr.italic, Some(true), "B's own change is still here");
    assert!(b.doc.styles.styles.iter().any(|st| st.name == "Other"), "A's new style came");
    let mine = run(&mut b, "collab.pull", json!({}));
    assert!(mine["doc"].as_array().is_some_and(|d| d.iter().any(|op| op["key"] == "style:House")), "and is sent: {}", mine["doc"]);
    run(&mut a, "collab.apply", json!({"ops": [], "doc": mine["doc"]}));
    assert!(a.doc.styles == b.doc.styles, "both have B's");
    // B's undo step holds a style sheet of its own: A's new style is put into it too.
    run(&mut b, "edit.undo", json!({}));
    assert_eq!(house(&b).chr.italic, None, "B's change is undone");
    assert!(b.doc.styles.styles.iter().any(|st| st.name == "Other"), "A's style stays");
}

#[test]
fn a_paragraph_taken_away_from_above_leaves_the_one_after_its_own_id() {
    let (mut a, mut b) = pair(&["First", "Second paragraph", "Third"]);
    let before = ids(&mut a);
    // Selected from the start of the first to the start of the second, and deleted: what is
    // left in their place has the second's words, and so the second's id.
    run(&mut a, "select.range", json!({"anchor": {"story": "body", "path": [0], "off": 0}, "focus": {"story": "body", "path": [1], "off": 0}}));
    run(&mut a, "text.delete", json!({}));
    assert_eq!(texts(&a), ["Second paragraph", "Third"]);
    let out = run(&mut a, "collab.pull", json!({}));
    let order: Vec<String> = serde_json::from_value(out["order"].clone()).unwrap();
    assert_eq!(order, before[1..], "the second and third keep their ids, and the first's is gone");
    assert!(out["ops"].as_array().unwrap().iter().any(|o| o["op"] == "delete" && o["id"] == json!(before[0])));
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"]}));
    assert_eq!(texts(&b), texts(&a));
    assert_eq!(ids(&mut b), order);
}

/// Where `b` is, as `a`'s host would hear it: `collab.pull`'s caret, given to `a` under a name.
fn others_from(a: &mut Session, b: &mut Session) {
    let at = run(b, "collab.pull", json!({}))["caret"].clone();
    run(a, "collab.setOtherCarets", json!({"carets": [{"member": "b", "label": "Bea", "colour": "#1f6feb", "block": at["id"], "off": at["off"]}]}));
}

fn placed(s: &Session) -> Vec<(String, Pos)> {
    super::others::placed(s).into_iter().map(|c| (c.member, c.pos)).collect()
}

/// Several writing one document at once: the host says where the others are by block id, and
/// the engine finds each again whenever it is drawn, through the others' changes and this
/// person's own, with nobody's caret moved and nothing sent or undone for it.
#[test]
fn the_others_carets_are_found_by_block_id_and_follow_the_text() {
    let (mut a, mut b) = pair(&["Alpha", "Beta", "Gamma"]);
    caret(&mut a, 0, 2);
    caret(&mut b, 1, 3);
    others_from(&mut a, &mut b);
    assert_eq!(placed(&a), [("b".to_string(), Pos::body(1, 3))]);
    let shown = super::others::placed(&a);
    assert_eq!((shown[0].label.as_str(), shown[0].colour), ("Bea", wordcraft_doc::props::Rgb(0x1f, 0x6f, 0xeb)));

    // Someone else puts a paragraph above it: their change moves the caret down with its block.
    let mut c = join(&mut a);
    caret(&mut c, 0, 0);
    run(&mut c, "text.newParagraph", json!({}));
    ship(&mut c, &mut a);
    assert_eq!(texts(&a), ["", "Alpha", "Beta", "Gamma"]);
    assert_eq!(placed(&a), [("b".to_string(), Pos::body(2, 3))], "still after `Bet`, one paragraph down");

    // This person puts one above it and types in its paragraph, and has not pulled since: the
    // caret is still found, in the same paragraph.
    caret(&mut a, 0, 0);
    run(&mut a, "text.newParagraph", json!({}));
    caret(&mut a, 3, 4);
    run(&mut a, "text.insert", json!({"text": "!"}));
    assert_eq!(texts(&a), ["", "", "Alpha", "Beta!", "Gamma"]);
    assert_eq!(placed(&a), [("b".to_string(), Pos::body(3, 3))]);
    // And what this person changed still goes to the others, once.
    let out = run(&mut a, "collab.pull", json!({}));
    let kinds: Vec<&str> = out["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["insert", "set"]);

    // An offset past the end, or inside a character, is kept in the paragraph at a character.
    run(&mut a, "text.insert", json!({"text": "é"}));
    let id = run(&mut a, "collab.pull", json!({}))["caret"]["id"].clone();
    run(
        &mut a,
        "collab.setOtherCarets",
        json!({"carets": [{"member": "b", "label": "Bea", "colour": "hsl(200 70% 40%)", "block": id, "off": 6}, {"member": "d", "label": "Dee", "colour": "red", "block": id, "off": 99}]}),
    );
    assert_eq!(placed(&a), [("b".to_string(), Pos::body(3, 5)), ("d".to_string(), Pos::body(3, 7))]);

    // A block that is not here is not drawn; each call replaces the set; [] clears it.
    run(&mut a, "collab.setOtherCarets", json!({"carets": [{"member": "b", "label": "Bea", "colour": "#000", "block": "zz-404", "off": 0}]}));
    assert_eq!(placed(&a), []);
    run(&mut a, "collab.setOtherCarets", json!({"carets": []}));
    assert_eq!(placed(&a), []);
}

#[test]
fn the_others_carets_never_touch_this_persons_caret_document_undo_or_pull() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut a, 0, 2);
    run(&mut a, "text.insert", json!({"text": "x"}));
    run(&mut a, "collab.pull", json!({}));
    caret(&mut b, 1, 1);
    let (sel, doc, depth, dirty) = (a.sel.clone(), a.doc.clone(), a.undo_depth(), a.dirty);
    others_from(&mut a, &mut b);
    assert_eq!(placed(&a).len(), 1);
    assert_eq!(a.sel, sel, "this person's caret and selection stay");
    assert_eq!(a.doc, doc, "the document is unchanged");
    assert_eq!((a.undo_depth(), a.dirty), (depth, dirty), "no undo step and nothing unsaved");
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(out["ops"], json!([]), "nothing to send");
    assert_eq!(out["caret"], json!({"id": ids(&mut a)[0], "off": 3}), "this person's own caret is still the one pulled");
    assert!(!out.to_string().contains("Bea"), "the others' carets are not in the pull: {out}");
    run(&mut a, "edit.undo", json!({}));
    assert_eq!(texts(&a), ["Alpha", "Beta"], "Undo takes back this person's typing, not the carets");
    assert_eq!(placed(&a).len(), 1, "and leaves them drawn");
}

#[test]
fn a_caret_in_a_table_or_before_any_pull_is_not_drawn_and_bad_carets_are_refused() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let one = |block: &str| json!({"carets": [{"member": "b", "label": "Bea", "colour": "#123456", "block": block, "off": 0}]});
    run(&mut s, "collab.setOtherCarets", one("a-1"));
    assert_eq!(placed(&s), [], "no ids before the first pull");
    run(&mut s, "insert.table", json!({"rows": 2, "cols": 2}));
    let order: Vec<String> = serde_json::from_value(run(&mut s, "collab.pull", json!({"site": "a"}))["order"].clone()).unwrap();
    let table = s.doc.body.iter().position(|b| b.as_table().is_some()).unwrap();
    run(&mut s, "collab.setOtherCarets", one(&order[table]));
    assert_eq!(placed(&s), [], "a table's id does not say where in it");
    for bad in [
        json!({}),
        json!([]),
        json!({"carets": {}}),
        json!({"carets": [{"label": "Bea", "colour": "#123456", "block": "a-1", "off": 0}]}),
        json!({"carets": [{"member": "b", "label": "Bea", "colour": "not a colour", "block": "a-1", "off": 0}]}),
        json!({"carets": [{"member": "b", "label": "Bea", "colour": "#123456", "block": "a-1", "off": -1}]}),
        json!({"carets": [{"member": "b", "label": 7, "colour": "#123456", "block": "a-1", "off": 0}]}),
        json!({"carets": vec![json!({"member": "b", "label": "", "colour": "#000", "block": "a-1", "off": 0}); 257]}),
    ] {
        assert!(s.run("collab.setOtherCarets", &bad).is_err(), "{bad}");
    }
    let long = "ü".repeat(100);
    let para = s.doc.body.iter().position(|b| b.as_para().is_some()).unwrap();
    run(&mut s, "collab.setOtherCarets", json!({"carets": [{"member": "b", "label": long, "colour": "#000", "block": order[para], "off": 0}]}));
    assert_eq!(super::others::placed(&s)[0].label.chars().count(), 64, "a long name is cut at a character");
}

fn select(s: &mut Session, anchor: (usize, usize), focus: (usize, usize)) {
    let pos = |(b, o): (usize, usize)| json!({"story": "body", "path": [b], "off": o});
    run(s, "select.range", json!({"anchor": pos(anchor), "focus": pos(focus)}));
}

/// Everyone sees what the others have selected: `collab.pull` says where this person's selection
/// starts (`anchor`) beside where the caret is (`caret`, its focus), by block id, and says none
/// when nothing is selected.
#[test]
fn the_pull_says_where_the_selection_is_by_block_id() {
    let (mut a, _b) = pair(&["Alpha", "Beta", "Gamma"]);
    let order = run(&mut a, "collab.pull", json!({}))["order"].clone();
    caret(&mut a, 1, 2);
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(out["caret"], json!({"id": order[1], "off": 2}));
    assert_eq!(out["anchor"], Value::Null, "nothing selected, no anchor");

    // Selected backwards across paragraphs: the anchor is where it began, the caret where it is.
    select(&mut a, (2, 3), (0, 1));
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(out["caret"], json!({"id": order[0], "off": 1}));
    assert_eq!(out["anchor"], json!({"id": order[2], "off": 3}));
    assert!(out["ops"].as_array().unwrap().is_empty(), "a selection is not a change to the document");
}

/// The others' selections are found by block id at each frame like their carets, and follow
/// the text; one whose anchor's paragraph has gone is not shaded, while its caret still shows.
#[test]
fn the_others_selections_are_found_by_block_id_and_follow_the_text() {
    let (mut a, mut b) = pair(&["Alpha", "Beta", "Gamma"]);
    select(&mut b, (0, 2), (1, 3));
    let out = run(&mut b, "collab.pull", json!({}));
    let (at, from) = (out["caret"].clone(), out["anchor"].clone());
    let set = |a: &mut Session, from: &Value| {
        let carets = json!({"carets": [{"member": "b", "label": "Bea", "colour": "#1f6feb", "block": at["id"], "off": at["off"], "anchor": {"block": from["id"], "off": from["off"]}}]});
        run(a, "collab.setOtherCarets", carets);
    };
    set(&mut a, &from);
    let shown = super::others::placed(&a);
    assert_eq!((shown[0].pos.clone(), shown[0].anchor.clone()), (Pos::body(1, 3), Some(Pos::body(0, 2))));

    // A paragraph put in above both ends, here and not yet pulled: the selection moves down with
    // them, nothing of this person's moves, and nothing is sent or undone for it.
    caret(&mut a, 0, 0);
    run(&mut a, "text.newParagraph", json!({}));
    let shown = super::others::placed(&a);
    assert_eq!((shown[0].pos.clone(), shown[0].anchor.clone()), (Pos::body(2, 3), Some(Pos::body(1, 2))));
    assert_eq!(a.sel.focus, Pos::body(1, 0), "this person's caret is where their own typing put it");

    // The anchor's paragraph is not here: the caret still shows, the selection is not shaded.
    set(&mut a, &json!({"id": "zz-404", "off": 0}));
    let shown = super::others::placed(&a);
    assert_eq!((shown[0].pos.clone(), shown[0].anchor.clone()), (Pos::body(2, 3), None));

    // A bad anchor is refused like a bad caret.
    let bad = json!({"carets": [{"member": "b", "label": "Bea", "colour": "#1f6feb", "block": at["id"], "off": 1, "anchor": {"block": at["id"]}}]});
    assert!(a.run("collab.setOtherCarets", &bad).is_err());
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A small picture of one colour, as PNG.
fn png(rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(8, 6, image::Rgb(rgb));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// The bytes of every picture the body shows, in order: what a reader sees, whatever the keys.
fn pictures(s: &Session) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for p in s.doc.body.iter().filter_map(|b| b.as_para()) {
        for o in &p.objects {
            if let wordcraft_doc::InlineObject::Image { media, .. } = o {
                out.push(s.doc.media.get(media).map(|b| b.to_vec()).unwrap_or_default());
            }
        }
    }
    out
}

/// Page 1 as exported, its pixels.
fn page_pixels(s: &Session) -> Vec<u8> {
    let l = s.export_layout();
    wordcraft_render::render_page(&s.doc, &l.pages[0], 1.0, &Default::default()).pixels
}

/// The picture entries of a pull's `doc`.
fn picture_entries(out: &Value) -> Vec<Value> {
    out["doc"].as_array().unwrap().iter().filter(|e| e["key"].as_str().unwrap().starts_with("media:")).cloned().collect()
}

#[test]
fn an_icon_reaches_the_other_and_looks_the_same() {
    let (mut a, mut b) = pair(&["Sun: "]);
    caret(&mut a, 0, 5);
    run(&mut a, "insert.icon", json!({"id": "sun"}));
    let out = run(&mut a, "collab.pull", json!({}));
    let entries = picture_entries(&out);
    assert_eq!(entries.len(), 1, "the icon goes with its block");
    // The size of one default (72 pt) icon's entry, as it leaves.
    let raw = a.doc.media.values().next().unwrap().len();
    eprintln!("insert.icon 72 pt: {raw} bytes of PNG; entry {} bytes as JSON", serde_json::to_string(&entries[0]).unwrap().len());
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"], "doc": out["doc"]}));
    assert_eq!(pictures(&b), pictures(&a));
    assert!(!pictures(&b)[0].is_empty(), "the bytes came");
    assert_eq!(page_pixels(&b), page_pixels(&a), "and it looks the same");
    assert_eq!(picture_entries(&run(&mut a, "collab.pull", json!({}))), Vec::<Value>::new(), "sent once");
}

#[test]
fn a_picture_reaches_the_other_and_looks_the_same() {
    let (mut a, mut b) = pair(&["A picture: "]);
    caret(&mut a, 0, 11);
    run(&mut a, "insert.picture", json!({"data": b64(&png([200, 30, 30])), "width": 60}));
    ship_all(&mut a, &mut b);
    assert_eq!(pictures(&b), vec![png([200, 30, 30])]);
    assert_eq!(page_pixels(&b), page_pixels(&a));
    // Its block, changed by the other, comes back naming the picture this person holds.
    caret(&mut b, 0, 0);
    run(&mut b, "text.insert", json!({"text": "Here. "}));
    ship_all(&mut b, &mut a);
    assert_eq!(texts(&a), texts(&b));
    assert_eq!(pictures(&a), vec![png([200, 30, 30])]);
    assert_eq!(a.doc.media.len(), 1, "held once, not again under its name");
}

#[test]
fn a_shape_reaches_the_other_and_looks_the_same() {
    let (mut a, mut b) = pair(&["A star: "]);
    caret(&mut a, 0, 8);
    run(&mut a, "insert.shape", json!({"kind": "star", "width": 60, "height": 60}));
    ship_all(&mut a, &mut b);
    assert_eq!(b.doc.body, a.doc.body);
    assert_eq!(page_pixels(&b), page_pixels(&a));
}

#[test]
fn two_who_each_insert_a_picture_at_once_both_keep_theirs() {
    let (mut a, mut b) = pair(&["One", "Two"]);
    caret(&mut a, 0, 3);
    caret(&mut b, 1, 3);
    let data = |c| b64(&png(c));
    run(&mut a, "insert.picture", json!({"data": data([255, 0, 0])}));
    run(&mut b, "insert.picture", json!({"data": data([0, 0, 255])}));
    // Each holds theirs under the same key of their own.
    assert_eq!(a.doc.media.keys().collect::<Vec<_>>(), b.doc.media.keys().collect::<Vec<_>>());
    let (from_a, from_b) = (run(&mut a, "collab.pull", json!({})), run(&mut b, "collab.pull", json!({})));
    run(&mut b, "collab.apply", json!({"ops": from_a["ops"], "order": from_a["order"], "doc": from_a["doc"]}));
    run(&mut a, "collab.apply", json!({"ops": from_b["ops"], "order": from_b["order"], "doc": from_b["doc"]}));
    assert_eq!(pictures(&a), vec![png([255, 0, 0]), png([0, 0, 255])]);
    assert_eq!(pictures(&b), pictures(&a));
}

#[test]
fn a_block_that_comes_before_its_picture_shows_it_once_it_has() {
    let (mut a, mut b) = pair(&["x"]);
    run(&mut a, "insert.picture", json!({"data": b64(&png([0, 160, 0]))}));
    let out = run(&mut a, "collab.pull", json!({}));
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"]}));
    assert_eq!(pictures(&b), vec![Vec::<u8>::new()], "named, not here yet");
    run(&mut b, "collab.apply", json!({"ops": [], "doc": out["doc"]}));
    assert_eq!(pictures(&b), vec![png([0, 160, 0])]);
    assert_eq!(page_pixels(&b), page_pixels(&a));
}

#[test]
fn undo_after_their_picture_came_leaves_it_showing() {
    let (mut a, mut b) = pair(&["One", "Two"]);
    caret(&mut b, 1, 3);
    run(&mut b, "text.insert", json!({"text": " more"}));
    caret(&mut a, 0, 0);
    run(&mut a, "insert.picture", json!({"data": b64(&png([9, 9, 200]))}));
    ship_all(&mut a, &mut b);
    run(&mut b, "edit.undo", json!({}));
    assert_eq!(texts(&b)[1], "Two", "their own typing went");
    assert_eq!(pictures(&b), vec![png([9, 9, 200])], "their picture stays, bytes and all");
    run(&mut b, "edit.redo", json!({}));
    assert_eq!(pictures(&b), vec![png([9, 9, 200])]);
}

#[test]
fn a_joiner_is_given_every_picture_the_document_shows() {
    let mut a = Session::new(wordcraft_doc::Document::new());
    run(&mut a, "collab.pull", json!({"site": "a"}));
    run(&mut a, "insert.icon", json!({"id": "sun"}));
    run(&mut a, "collab.pull", json!({}));
    // Long after the icon went out, someone joins from a pull of everything.
    let b = join(&mut a);
    assert_eq!(pictures(&b), pictures(&a));
    assert!(!pictures(&b)[0].is_empty());
}

#[test]
fn a_picture_whose_bytes_are_not_its_name_is_refused() {
    let (_, mut b) = pair(&["x"]);
    let bytes = png([1, 2, 3]);
    let name = format!("{}.png", "0".repeat(64));
    let data = b64(&bytes);
    for (key, value) in [
        (format!("media:{name}"), json!(data)),
        ("media:image1.png".to_string(), json!(data)),
        (format!("media:{name}"), json!("not base64!")),
        (format!("media:{name}"), Value::Null),
    ] {
        let e = b.run("collab.apply", &json!({"ops": [], "doc": [{"key": key, "value": value}]})).unwrap_err();
        assert!(e.to_string().contains("media:"), "{e}");
    }
    assert!(b.doc.media.is_empty());
}

#[test]
fn two_who_each_give_a_shape_a_drawing_id_at_once_both_keep_theirs_glued() {
    use wordcraft_doc::InlineObject;
    let (mut a, mut b) = pair(&["One", "Two"]);
    // Each glues a connector to a shape of their own, both given drawing id 1 here.
    for (s, at) in [(&mut a, 0usize), (&mut b, 1usize)] {
        caret(s, at, 3);
        run(s, "insert.shape", json!({"kind": "rectangle"}));
        run(s, "insert.shape", json!({"kind": "straightConnector"}));
        let block = std::sync::Arc::make_mut(&mut s.doc.body[at]);
        let wordcraft_doc::Block::Para(p) = block else { panic!("a paragraph") };
        let mut shapes = p.objects.iter_mut().filter_map(|o| match o {
            InlineObject::Shape { extra, .. } => Some(extra),
            _ => None,
        });
        shapes.next().unwrap().id = 1;
        shapes.next().unwrap().start = Some(wordcraft_doc::connector::ConnEnd { id: 1, site: 0 });
        p.touch();
    }
    let (from_a, from_b) = (run(&mut a, "collab.pull", json!({})), run(&mut b, "collab.pull", json!({})));
    run(&mut b, "collab.apply", json!({"ops": from_a["ops"], "order": from_a["order"], "doc": from_a["doc"]}));
    run(&mut a, "collab.apply", json!({"ops": from_b["ops"], "order": from_b["order"], "doc": from_b["doc"]}));
    for s in [&a, &b] {
        // Per paragraph: the shape's id and what its connector is glued to.
        let glue: Vec<(u32, u32)> = s
            .doc
            .body
            .iter()
            .filter_map(|b| b.as_para())
            .map(|p| {
                let extras: Vec<_> =
                    p.objects.iter().filter_map(|o| if let InlineObject::Shape { extra, .. } = o { Some(extra) } else { None }).collect();
                (extras[0].id, extras[1].start.unwrap().id)
            })
            .collect();
        assert_eq!(glue[0].0, glue[0].1, "each connector is glued to the shape beside it");
        assert_eq!(glue[1].0, glue[1].1);
        assert_ne!(glue[0].0, glue[1].0, "and the two shapes have ids of their own");
    }
}

/// The front end says where this person is as soon as the caret moves ([`super::own_caret`],
/// the web app's `wordcraft:caret`), the same way `collab.pull` says it, and takes nothing that
/// leaves with the pull.
#[test]
fn the_own_caret_is_said_as_the_pull_says_it_and_takes_nothing_from_it() {
    let alone = Session::new(wordcraft_doc::Document::new());
    assert_eq!(super::own_caret(&alone), None, "nothing before the first pull gives the blocks their ids");

    let (mut a, _b) = pair(&["Alpha", "Beta"]);
    let order = ids(&mut a);
    caret(&mut a, 1, 2);
    assert_eq!(super::own_caret(&a), Some(json!({"caret": {"id": order[1], "off": 2}, "anchor": null})));

    // A selection: its other end too, as the pull says it.
    select(&mut a, (0, 1), (1, 3));
    let said = super::own_caret(&a).unwrap();
    assert_eq!(said, json!({"caret": {"id": order[1], "off": 3}, "anchor": {"id": order[0], "off": 1}}));
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(json!({"caret": out["caret"], "anchor": out["anchor"]}), said);

    // Typing makes the paragraph a new block with no id yet: the caret still has its place, and
    // the next pull says the same place and carries the change, once.
    caret(&mut a, 1, 4);
    run(&mut a, "text.insert", json!({"text": "!"}));
    let said = super::own_caret(&a).unwrap();
    assert_eq!(said["caret"], json!({"id": order[1], "off": 5}));
    assert_eq!(super::own_caret(&a).unwrap(), said, "asked again, the same");
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(json!({"caret": out["caret"], "anchor": out["anchor"]}), said);
    assert_eq!(
        out["ops"].as_array().map(|o| o.iter().map(|o| (o["op"].clone(), o["id"].clone())).collect::<Vec<_>>()),
        Some(vec![(json!("set"), json!(order[1]))])
    );
    assert_eq!(run(&mut a, "collab.pull", json!({}))["ops"], json!([]), "nothing goes twice");

    // A new paragraph the others have not been sent: nothing is said, since their side could
    // not find the place, and the pull says it with the paragraph. Typed in, the same.
    run(&mut a, "text.newParagraph", json!({}));
    assert_eq!(super::own_caret(&a), None, "a paragraph not yet sent has no place to say");
    run(&mut a, "text.insert", json!({"text": "x"}));
    assert_eq!(super::own_caret(&a), None);
    let out = run(&mut a, "collab.pull", json!({}));
    let id = out["caret"]["id"].clone();
    assert!(!order.contains(&id.as_str().unwrap().to_string()), "a new id: {out}");
    assert!(out["ops"].as_array().unwrap().iter().any(|o| o["op"] == "insert" && o["id"] == id), "{out}");
    assert_eq!(super::own_caret(&a), Some(json!({"caret": out["caret"], "anchor": null})), "sent, it is said");
}

/// Where this person is, said at once, is found on the other side: in a paragraph both have,
/// though this person has typed in it since the last pull; a new paragraph is not said early.
#[test]
fn the_own_caret_said_at_once_is_found_by_the_others() {
    let (mut a, mut b) = pair(&["Alpha", "Beta"]);
    caret(&mut a, 1, 2);
    run(&mut a, "text.insert", json!({"text": "!"}));
    let at = super::own_caret(&a).unwrap();
    run(
        &mut b,
        "collab.setOtherCarets",
        json!({"carets": [{"member": "a", "label": "Ana", "colour": "#123456", "block": at["caret"]["id"], "off": at["caret"]["off"]}]}),
    );
    assert_eq!(placed(&b), [("a".to_string(), Pos::body(1, 3))], "found before the typing has gone");
    run(&mut a, "text.newParagraph", json!({}));
    assert_eq!(super::own_caret(&a), None);
    ship(&mut a, &mut b);
    let at = super::own_caret(&a).unwrap();
    run(
        &mut b,
        "collab.setOtherCarets",
        json!({"carets": [{"member": "a", "label": "Ana", "colour": "#123456", "block": at["caret"]["id"], "off": at["caret"]["off"]}]}),
    );
    assert_eq!(placed(&b), [("a".to_string(), Pos::body(2, 0))], "the new paragraph, once sent");
}

/// A code block reaches the other person line by line: each line a block of its own with the
/// block's language and its leading tab, the Code style with them; and a line two people change
/// at once is that line only.
#[test]
fn a_code_block_goes_across_a_line_per_block_with_its_language() {
    let (mut a, mut b) = pair(&["intro"]);
    run(&mut a, "insert.codeBlock", json!({"language": "rust", "text": "fn main() {\n\tlet n = 42;\n}"}));
    let out = run(&mut a, "collab.pull", json!({}));
    let ops = out["ops"].as_array().unwrap();
    let lines: Vec<&Value> = ops.iter().filter_map(|o| o["block"].get("Para").or(Some(&o["block"]))).filter(|b| b["text"].is_string()).collect();
    let code: Vec<(&str, &str)> = lines
        .iter()
        .filter(|b| b["props"]["codeLanguage"].is_string())
        .map(|b| (b["text"].as_str().unwrap(), b["props"]["codeLanguage"].as_str().unwrap()))
        .collect();
    assert_eq!(code, [("fn main() {", "rust"), ("\tlet n = 42;", "rust"), ("}", "rust")], "{ops:?}");
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"], "doc": out["doc"]}));
    assert_eq!(a.doc.body, b.doc.body);
    assert!(b.doc.styles.get(wordcraft_doc::code::CODE_STYLE).is_some(), "the Code style came too");
    // Both change a different line: each change stays on its own line.
    caret(&mut a, 1, 0);
    run(&mut a, "text.insert", json!({"text": "pub "}));
    caret(&mut b, 3, 0);
    run(&mut b, "text.insert", json!({"text": "  "}));
    ship(&mut a, &mut b);
    ship(&mut b, &mut a);
    assert_eq!(texts(&a), ["intro", "pub fn main() {", "\tlet n = 42;", "  }"]);
    assert_eq!(texts(&a), texts(&b));
}
