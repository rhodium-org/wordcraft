//! SPIKE (mesh-spike): the names lists, parts and comments go by between people.
//!
//! A document names a list, a list definition, a part and a comment by a number, and two people
//! who each make one at once give theirs the same number. So nothing leaves with a number in
//! it. Each is given a name made here and unique everywhere (this person's site, what it is and
//! the number it had here when it was first sent), and a value that leaves has its numbers
//! changed for 1, 2, 3… in the order they are met, with the names they stand for listed beside
//! it under `sharedIds`. The same content is so written the same by whoever writes it. A value
//! that arrives has each name changed for this person's own number for it: the one it already
//! has, or a new one kept for it from then on, whether or not what it names has come yet.
//!
//! A number is never given to a second thing while the document is shared: new ones are above
//! every number seen (`floor`, which `wordcraft_doc::free_id` is held to).

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use wordcraft_doc::Document;
use wordcraft_doc::shared_ids::{IdKind, Ids};

const KINDS: [(IdKind, &str); 4] = [(IdKind::Part, "p"), (IdKind::Num, "n"), (IdKind::Abstract, "a"), (IdKind::Comment, "c")];
/// Beside a value: the names its numbers stand for, by kind.
pub(super) const FIELD: &str = "sharedIds";
/// A value that is not an object (a list of things) is put under this, beside `sharedIds`.
const INNER: &str = "sharedValue";

/// How far above this person's own numbers a maker's number may be and still be taken.
const NEAR: u32 = 4096;

fn letter(k: IdKind) -> &'static str {
    KINDS.iter().find(|(kind, _)| *kind == k).map_or("", |(_, l)| l)
}

fn slot(k: IdKind) -> usize {
    KINDS.iter().position(|(kind, _)| *kind == k).unwrap_or(0)
}

#[derive(Default)]
pub(super) struct Names {
    name: HashMap<(IdKind, u32), String>,
    number: HashMap<(IdKind, String), u32>,
    /// The first number never yet used here, for each kind.
    next: [u32; 4],
}

impl Names {
    /// Every number the document uses now is one not to give again.
    pub(super) fn see(&mut self, doc: &Document) {
        let seen = [
            (IdKind::Part, doc.parts.keys().next_back().copied()),
            (IdKind::Num, doc.numbering.nums.iter().map(|n| n.id).max()),
            (IdKind::Abstract, doc.numbering.abstracts.iter().map(|a| a.id).max()),
            (IdKind::Comment, doc.comments.keys().next_back().copied()),
        ];
        for (k, largest) in seen {
            if let Some(l) = largest {
                self.used(k, l);
            }
        }
    }

    fn used(&mut self, k: IdKind, n: u32) {
        if let Some(next) = self.next.get_mut(slot(k)) {
            *next = (*next).max(n.saturating_add(1));
        }
    }

    /// New numbers of any kind are this or more.
    pub(super) fn floor(&self) -> u32 {
        self.next.iter().copied().max().unwrap_or(0)
    }

    /// The name of this person's number `n`, made now if it has none.
    pub(super) fn name_of(&mut self, site: &str, k: IdKind, n: u32) -> String {
        if let Some(name) = self.name.get(&(k, n)) {
            return name.clone();
        }
        let name = format!("{site}.{}{n}", letter(k));
        self.name.insert((k, n), name.clone());
        self.number.insert((k, name.clone()), n);
        self.used(k, n);
        name
    }

    /// This person's number for `name`: the one it has, or one kept for it from now on. The
    /// number its maker had for it is taken where that has never been used here, so that
    /// someone who joins a document holds it under the numbers it was written with.
    pub(super) fn number_of(&mut self, k: IdKind, name: &str) -> u32 {
        if let Some(n) = self.number.get(&(k, name.to_string())) {
            return *n;
        }
        let next = self.next.get(slot(k)).copied().unwrap_or(0).max(u32::from(k == IdKind::Num));
        let theirs = name.rsplit_once('.').and_then(|(_, tail)| tail.strip_prefix(letter(k))).and_then(|n| n.parse::<u32>().ok());
        // Not one far above this person's own: a single large number from a file somebody
        // opened would lift everyone's numbers to it.
        let n = theirs.filter(|n| *n >= next && *n - next <= NEAR).unwrap_or(next);
        self.name.insert((k, n), name.to_string());
        self.number.insert((k, name.to_string()), n);
        self.used(k, n);
        n
    }

    /// `t` as it leaves: numbers in the order met, and the names they stand for beside it.
    pub(super) fn encode<T: serde::Serialize + Ids + Clone>(&mut self, site: &str, t: &T) -> Value {
        let mut t = t.clone();
        let mut tables: [Vec<String>; 4] = Default::default();
        t.ids(&mut |k, id| {
            // u32::MAX names nothing, here or anywhere.
            if *id == u32::MAX {
                return;
            }
            let name = self.name_of(site, k, *id);
            let Some(table) = tables.get_mut(slot(k)) else { return };
            let at = table.iter().position(|n| *n == name).unwrap_or_else(|| {
                table.push(name);
                table.len() - 1
            });
            *id = u32::try_from(at + 1).unwrap_or(u32::MAX);
        });
        let value = serde_json::to_value(&t).unwrap_or(Value::Null);
        if tables.iter().all(Vec::is_empty) {
            return value;
        }
        let mut names = Map::new();
        for ((_, l), table) in KINDS.iter().zip(tables) {
            if !table.is_empty() {
                names.insert((*l).to_string(), json!(table));
            }
        }
        match value {
            Value::Object(mut o) => {
                o.insert(FIELD.into(), Value::Object(names));
                Value::Object(o)
            }
            other => json!({FIELD: names, INNER: other}),
        }
    }

    /// `v` as it arrived, with this person's numbers.
    pub(super) fn decode<T: serde::de::DeserializeOwned + Ids>(&mut self, v: &Value) -> Result<T, String> {
        let names = v.get(FIELD);
        let inner = v.get(INNER).filter(|_| names.is_some()).unwrap_or(v);
        let mut t: T = serde_json::from_value(inner.clone()).map_err(|e| e.to_string())?;
        let mut missing = None;
        t.ids(&mut |k, id| {
            if *id == u32::MAX {
                return;
            }
            let name = (*id as usize).checked_sub(1).and_then(|at| names?.get(letter(k))?.get(at)?.as_str());
            match name {
                Some(name) => *id = self.number_of(k, name),
                None => missing = Some((k, *id)),
            }
        });
        match missing {
            Some((k, id)) => Err(format!("{} {id} has no name under `{FIELD}`", letter(k))),
            None => Ok(t),
        }
    }
}
