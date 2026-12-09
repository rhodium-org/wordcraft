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
//! every number seen (`floor`, which `wordcraft_doc::free_id` is held to). A shape's drawing id,
//! which a connector's ends are glued to, goes the same way.
//!
//! A picture goes by a name made from its bytes (`<SHA-256 in hex>.<extension>`), never by this
//! person's key for it (`image1.png`): two people who each insert a picture at once give theirs
//! the same key, and the same picture is given the same name by everyone. A value that leaves
//! has each key changed for its picture's name, and the picture is noted to go out with it (see
//! `media`); a value that arrives has each name changed for this person's key for those bytes,
//! or kept as the key the bytes will be stored under when they have not come yet.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use wordcraft_doc::Document;
use wordcraft_doc::shared_ids::{IdKind, Ids};

const KINDS: [(IdKind, &str); 5] = [(IdKind::Part, "p"), (IdKind::Num, "n"), (IdKind::Abstract, "a"), (IdKind::Comment, "c"), (IdKind::Drawing, "d")];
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

/// The extension a picture's name keeps from this person's key for it: what follows the last
/// dot, if it is a short run of letters and digits.
fn extension(key: &str) -> String {
    let ext = key.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    if (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) { ext } else { "bin".into() }
}

/// The name a picture goes by between people: its bytes' SHA-256 in hex, and an extension.
pub(super) fn picture_name(bytes: &[u8], ext: &str) -> String {
    let mut name: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    name.push('.');
    name.push_str(ext);
    name
}

#[derive(Default)]
struct Pictures {
    /// This person's key → its bytes and the picture's name. The bytes are kept to find a key
    /// given other bytes, without hashing again what was hashed already.
    out: HashMap<String, (Arc<Vec<u8>>, String)>,
    /// A picture's name → this person's key for those bytes.
    back: HashMap<String, String>,
    /// Pictures a value named as it left since they were last taken (`take_met`).
    met: BTreeMap<String, Arc<Vec<u8>>>,
    /// Pictures that went out from here or came in: they need not go out again.
    sent: HashSet<String>,
}

#[derive(Default)]
pub(super) struct Names {
    name: HashMap<(IdKind, u32), String>,
    number: HashMap<(IdKind, String), u32>,
    /// The first number never yet used here, for each kind.
    next: [u32; 5],
    pictures: Pictures,
}

impl Names {
    /// Every number the document uses now is one not to give again.
    pub(super) fn see(&mut self, doc: &Document) {
        let seen = [
            (IdKind::Part, doc.parts.keys().next_back().copied()),
            (IdKind::Num, doc.numbering.nums.iter().map(|n| n.id).max()),
            (IdKind::Abstract, doc.numbering.abstracts.iter().map(|a| a.id).max()),
            (IdKind::Comment, doc.comments.keys().next_back().copied()),
            (IdKind::Drawing, Some(doc.largest_shape_id()).filter(|n| *n != 0)),
        ];
        for (k, largest) in seen {
            if let Some(l) = largest {
                self.used(k, l);
            }
        }
        self.see_media(&doc.media);
    }

    /// The names of the pictures the document holds now, hashing only bytes not seen before.
    fn see_media(&mut self, media: &BTreeMap<String, Arc<Vec<u8>>>) {
        let p = &mut self.pictures;
        p.out.retain(|key, (bytes, _)| media.get(key).is_some_and(|b| Arc::ptr_eq(b, bytes)));
        for (key, bytes) in media {
            if !p.out.contains_key(key) {
                p.out.insert(key.clone(), (bytes.clone(), picture_name(bytes, &extension(key))));
            }
        }
        p.back.clear();
        for (key, (_, name)) in &p.out {
            // The same bytes under two keys: either will do, the same one every time.
            let held = p.back.entry(name.clone()).or_insert_with(|| key.clone());
            if key < held {
                *held = key.clone();
            }
        }
    }

    /// Pictures that came in, stored under `name` itself: they need not go out again.
    pub(super) fn received(&mut self, name: &str, bytes: &Arc<Vec<u8>>) {
        let p = &mut self.pictures;
        p.out.insert(name.to_string(), (bytes.clone(), name.to_string()));
        p.back.entry(name.to_string()).or_insert_with(|| name.to_string());
        p.sent.insert(name.to_string());
    }

    /// The picture `name` came in, its bytes already here: it need not go out again.
    pub(super) fn sent(&mut self, name: &str) {
        self.pictures.sent.insert(name.to_string());
    }

    /// This person's key for the picture `name`, if the bytes are here.
    pub(super) fn picture_key(&self, name: &str) -> Option<&str> {
        self.pictures.back.get(name).map(String::as_str)
    }

    /// The pictures values named as they left that have not yet gone out (with `again`, those
    /// that have too), by name, and marks them gone.
    pub(super) fn take_met(&mut self, again: bool) -> Vec<(String, Arc<Vec<u8>>)> {
        let p = &mut self.pictures;
        let met = std::mem::take(&mut p.met);
        met.into_iter().filter(|(name, _)| p.sent.insert(name.clone()) || again).collect()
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
        // 0 is no list and no drawing id.
        let next = self.next.get(slot(k)).copied().unwrap_or(0).max(u32::from(matches!(k, IdKind::Num | IdKind::Drawing)));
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
        let mut tables: [Vec<String>; 5] = Default::default();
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
        let pictures = &mut self.pictures;
        t.media(&mut |key| {
            if let Some((bytes, name)) = pictures.out.get(key.as_str()) {
                pictures.met.insert(name.clone(), bytes.clone());
                *key = name.clone();
            }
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
        if let Some((k, id)) = missing {
            return Err(format!("{} {id} has no name under `{FIELD}`", letter(k)));
        }
        // A picture whose bytes have not come keeps its name, the key they will be stored under.
        let back = &self.pictures.back;
        t.media(&mut |key| {
            if let Some(own) = back.get(key.as_str()) {
                *key = own.clone();
            }
        });
        Ok(t)
    }
}
