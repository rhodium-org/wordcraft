//! SPIKE (mesh-spike): everything of a shared document that is not its body.
//!
//! Styles, lists, headers, footers, notes, comments, the last section and the settings go to the
//! others as entries by key, each replaced whole: one for each style (`style:<id>`), list
//! definition (`abs:<id>`), list (`num:<id>`), part (`part:<id>`) and comment (`comment:<id>`),
//! and one for each of the rest by name. Two people who change the same entry at once: the host
//! keeps one. Pictures go as entries of their own (`media:<name>`, see `media`); parts kept from
//! the file as they were (`Document::passthrough`) are not carried.
//!
//! In an entry and in its key, a list, a part and a comment go by names unique everywhere,
//! not by this person's numbers for them (see `names`), so two made at once are never taken
//! for one.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use wordcraft_doc::numbering::{AbstractNum, Num};
use wordcraft_doc::shared_ids::IdKind;
use wordcraft_doc::{BuildingBlock, Comment, Document, NoteSeparators, Numbering, Part, SectionProps, Style, StyleSheet};

use super::State;
use crate::CmdError;

/// The document as of the last pull, to find what changed since without writing it all out.
pub(super) struct Seen {
    styles: Arc<StyleSheet>,
    numbering: Arc<Numbering>,
    other: Document,
}

/// One entry: its key, its value (none takes it away), and for a style or a list its place.
pub(super) type Op = (String, Option<Value>, Option<u64>);

const STYLES: u8 = 0;
const LISTS: u8 = 1;
const PARTS: u8 = 2;
const COMMENTS: u8 = 3;
const SINGLES: u8 = 4;
/// Pictures: never among the entries here (see `media`), and never taken away.
const MEDIA: u8 = 5;

/// The gap left between the places of two styles or lists, for ones added between them later.
const GAP: u64 = 1 << 20;

fn group(key: &str) -> u8 {
    match key.split_once(':').map(|(g, _)| g) {
        Some("style") => STYLES,
        Some("abs" | "num") => LISTS,
        Some("part") => PARTS,
        Some("comment") => COMMENTS,
        Some("media") => MEDIA,
        _ if key == "styles" => STYLES,
        _ => SINGLES,
    }
}

fn placed(key: &str) -> bool {
    matches!(group(key), STYLES | LISTS) && key != "styles"
}

fn val<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// What a key's id names, for the kinds that are named by number.
fn kind(key: &str) -> Option<(&'static str, IdKind, &str)> {
    let (g, id) = key.split_once(':')?;
    match g {
        "abs" => Some(("abs", IdKind::Abstract, id)),
        "num" => Some(("num", IdKind::Num, id)),
        "part" => Some(("part", IdKind::Part, id)),
        "comment" => Some(("comment", IdKind::Comment, id)),
        _ => None,
    }
}

impl State {
    /// The entries of one group, in the document's own order, as they leave.
    fn entries(&mut self, doc: &Document, g: u8) -> Vec<(String, Value)> {
        let site = self.site.clone();
        let names = &mut self.names;
        match g {
            STYLES => {
                let mut sheet = names.encode(&site, &*doc.styles);
                if let Some(o) = sheet.as_object_mut() {
                    o.remove("styles");
                }
                let mut out: Vec<(String, Value)> = doc.styles.styles.iter().map(|s| (format!("style:{}", s.id), names.encode(&site, s))).collect();
                out.push(("styles".into(), sheet));
                out
            }
            LISTS => {
                let mut out: Vec<(String, Value)> = doc
                    .numbering
                    .abstracts
                    .iter()
                    .map(|a| (format!("abs:{}", names.name_of(&site, IdKind::Abstract, a.id)), names.encode(&site, a)))
                    .collect();
                out.extend(doc.numbering.nums.iter().map(|n| (format!("num:{}", names.name_of(&site, IdKind::Num, n.id)), names.encode(&site, n))));
                out
            }
            PARTS => doc.parts.iter().map(|(id, p)| (format!("part:{}", names.name_of(&site, IdKind::Part, *id)), names.encode(&site, p))).collect(),
            COMMENTS => doc
                .comments
                .iter()
                .map(|(id, c)| (format!("comment:{}", names.name_of(&site, IdKind::Comment, *id)), names.encode(&site, c)))
                .collect(),
            _ => vec![
                ("lastSection".into(), names.encode(&site, &doc.last_section)),
                // The page's background picture goes by its name.
                ("settings".into(), names.encode(&site, &doc.settings)),
                ("core".into(), val(&doc.core)),
                ("sources".into(), val(&doc.sources)),
                ("customProps".into(), val(&doc.custom_props)),
                ("footnoteSeparators".into(), names.encode(&site, &doc.footnote_separators)),
                ("endnoteSeparators".into(), names.encode(&site, &doc.endnote_separators)),
                ("glossary".into(), names.encode(&site, &doc.glossary)),
                ("revisions".into(), val(&doc.revisions)),
            ],
        }
    }

    /// Entries as they arrived, and the places of styles and lists, by this person's own
    /// numbers: what the `patch_` functions are given, for the document and every undo step.
    pub(super) fn own(&mut self, ops: &[Op]) -> Result<(Vec<Op>, Places), CmdError> {
        let names = &mut self.names;
        let bad = |key: &str, e: String| CmdError::Params(format!("collab.apply: {key}: {e}"));
        let mut out = Vec::with_capacity(ops.len());
        for (key, value, at) in ops {
            let own_key = match kind(key) {
                Some((g, k, name)) => format!("{g}:{}", names.number_of(k, name)),
                None => key.clone(),
            };
            let own_value = match value {
                None => None,
                Some(v) => Some(match (kind(key).map(|(g, _, _)| g), key.as_str()) {
                    (Some("abs"), _) => val(&names.decode::<AbstractNum>(v).map_err(|e| bad(key, e))?),
                    (Some("num"), _) => val(&names.decode::<Num>(v).map_err(|e| bad(key, e))?),
                    (Some("part"), _) => val(&names.decode::<Part>(v).map_err(|e| bad(key, e))?),
                    (Some("comment"), _) => val(&names.decode::<Comment>(v).map_err(|e| bad(key, e))?),
                    (_, "settings") => val(&names.decode::<wordcraft_doc::Settings>(v).map_err(|e| bad(key, e))?),
                    (_, "lastSection") => val(&names.decode::<SectionProps>(v).map_err(|e| bad(key, e))?),
                    (_, "footnoteSeparators" | "endnoteSeparators") => val(&names.decode::<NoteSeparators>(v).map_err(|e| bad(key, e))?),
                    (_, "glossary") => val(&names.decode::<Vec<BuildingBlock>>(v).map_err(|e| bad(key, e))?),
                    (_, "styles") => {
                        // The sheet's own settings: its styles are entries of their own.
                        let mut sheet = val(&names.decode::<StyleSheet>(v).map_err(|e| bad(key, e))?);
                        if let Some(o) = sheet.as_object_mut() {
                            o.remove("styles");
                        }
                        sheet
                    }
                    _ if key.starts_with("style:") => val(&names.decode::<Style>(v).map_err(|e| bad(key, e))?),
                    _ => v.clone(),
                }),
            };
            out.push((own_key, own_value, *at));
        }
        let rank = self
            .rank
            .iter()
            .map(|(key, at)| match kind(key) {
                Some((g, k, name)) => (format!("{g}:{}", names.number_of(k, name)), (*at, key.clone())),
                None => (key.clone(), (*at, key.clone())),
            })
            .collect();
        Ok((out, rank))
    }
}

fn other(doc: &Document) -> Document {
    let mut d = doc.clone();
    d.body = Vec::new();
    d.media.clear();
    d.passthrough.clear();
    d
}

impl State {
    /// What this person changed outside the body since the last pull.
    pub(super) fn pull_rest(&mut self, doc: &Document) -> Vec<Value> {
        let now = other(doc);
        let changed: Vec<u8> = match &self.seen {
            None => vec![STYLES, LISTS, PARTS, COMMENTS, SINGLES],
            Some(seen) => {
                let o = &seen.other;
                let singles = o.last_section == now.last_section
                    && o.settings == now.settings
                    && o.core == now.core
                    && o.sources == now.sources
                    && o.custom_props == now.custom_props
                    && o.footnote_separators == now.footnote_separators
                    && o.endnote_separators == now.endnote_separators
                    && o.glossary == now.glossary
                    && o.revisions == now.revisions;
                [
                    (STYLES, Arc::ptr_eq(&seen.styles, &doc.styles)),
                    (LISTS, Arc::ptr_eq(&seen.numbering, &doc.numbering)),
                    (PARTS, o.parts == now.parts),
                    (COMMENTS, o.comments == now.comments),
                    (SINGLES, singles),
                ]
                .into_iter()
                .filter(|(_, same)| !same)
                .map(|(g, _)| g)
                .collect()
            }
        };
        let mut ops = Vec::new();
        for g in changed {
            let list = self.entries(doc, g);
            // A style or list new here takes a place between its neighbours'.
            for i in 0..list.len() {
                let key = &list[i].0;
                if !placed(key) || self.rank.contains_key(key) {
                    continue;
                }
                let low = i.checked_sub(1).and_then(|p| self.rank.get(&list[p].0)).copied();
                let high = list[i + 1..].iter().find_map(|(k, _)| self.rank.get(k)).copied();
                let at = match (low, high) {
                    (Some(l), Some(h)) if h > l => l + (h - l) / 2,
                    (Some(l), _) => l.saturating_add(GAP),
                    (None, Some(h)) => h / 2,
                    (None, None) => GAP,
                };
                self.rank.insert(key.clone(), at);
            }
            for (key, value) in &list {
                if self.rest.get(key) != Some(value) {
                    self.rest.insert(key.clone(), value.clone());
                    ops.push(json!({"key": key, "value": value, "at": self.rank.get(key)}));
                }
            }
            let gone: Vec<String> = self.rest.keys().filter(|k| group(k) == g && !list.iter().any(|(l, _)| l == *k)).cloned().collect();
            for key in gone {
                self.rest.remove(&key);
                self.rank.remove(&key);
                ops.push(json!({"key": key, "value": null}));
            }
        }
        self.seen = Some(Seen { styles: doc.styles.clone(), numbering: doc.numbering.clone(), other: now });
        ops
    }

    /// Others' entries are taken as what this person has too. With `all` (joining), what the
    /// document here holds that is not among them goes: a joiner's own blank document gives way.
    /// A document always has styles, so once its styles came, its lists, parts and comments are
    /// all that came too, none included.
    pub(super) fn take_rest(&mut self, doc: &Document, ops: &mut Vec<Op>, all: bool) {
        if all {
            // Only of the kinds that came: a document that has sent no styles yet takes none away.
            let came: Vec<u8> = ops.iter().map(|(k, _, _)| group(k)).collect();
            for g in [STYLES, LISTS, PARTS, COMMENTS].into_iter().filter(|g| came.contains(g) || came.contains(&STYLES) && *g != STYLES) {
                for (key, _) in self.entries(doc, g) {
                    if !ops.iter().any(|(k, _, _)| *k == key) {
                        ops.push((key, None, None));
                    }
                }
            }
        }
        for (key, value, at) in ops.iter() {
            match value {
                Some(v) => {
                    self.rest.insert(key.clone(), v.clone());
                    if let Some(at) = at {
                        self.rank.insert(key.clone(), *at);
                    }
                }
                None => {
                    self.rest.remove(key);
                    self.rank.remove(key);
                }
            }
        }
        // What this person changed and has not yet pulled is found against the entries, not this.
        self.seen = None;
    }
}

pub(super) fn parse(v: &Value) -> Result<Vec<Op>, CmdError> {
    let Some(list) = v.get("doc").and_then(Value::as_array) else { return Ok(Vec::new()) };
    list.iter()
        // Pictures are taken in by `media`.
        .filter(|op| op.get("key").and_then(Value::as_str).is_none_or(|k| group(k) != MEDIA))
        .map(|op| {
            let key = op.get("key").and_then(Value::as_str).ok_or_else(|| CmdError::Params("collab.apply: a doc entry without a key".into()))?;
            let value = op.get("value").filter(|v| !v.is_null()).cloned();
            Ok((key.to_string(), value, op.get("at").and_then(Value::as_u64)))
        })
        .collect()
}

fn read<T: serde::de::DeserializeOwned>(key: &str, v: &Value) -> Result<T, CmdError> {
    serde_json::from_value(v.clone()).map_err(|e| CmdError::Params(format!("collab.apply: {key}: {e}")))
}

/// The place of each style and list, by this person's key for it, and the key everyone knows
/// it by: two given the same place at once are in the same order for everyone.
pub(super) type Places = BTreeMap<String, (u64, String)>;

/// By place, then by the key everyone knows it by; what has no place yet (this person's, not
/// yet pulled) stays last.
fn sort<T>(list: &mut [T], key: impl Fn(&T) -> String, rank: &Places) {
    list.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        match (rank.get(&ka), rank.get(&kb)) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    });
}

fn put<T>(list: &mut Vec<T>, same: impl Fn(&T) -> bool, new: Option<T>) {
    match (list.iter().position(same), new) {
        (Some(i), Some(n)) => list[i] = n,
        (Some(i), None) => {
            list.remove(i);
        }
        (None, Some(n)) => list.push(n),
        (None, None) => {}
    }
}

pub(super) fn patch_styles(styles: &mut Arc<StyleSheet>, ops: &[Op], rank: &Places) -> Result<(), CmdError> {
    if !ops.iter().any(|(k, _, _)| group(k) == STYLES) {
        return Ok(());
    }
    let sheet = Arc::make_mut(styles);
    for (key, value, _) in ops.iter().filter(|(k, _, _)| group(k) == STYLES) {
        match (key.strip_prefix("style:"), value) {
            (Some(id), v) => {
                let new: Option<Style> = v.as_ref().map(|v| read(key, v)).transpose()?;
                put(&mut sheet.styles, |s| s.id == id, new);
            }
            (None, Some(v)) => {
                let rest: StyleSheet = read(key, v)?;
                sheet.default_chr = rest.default_chr;
                sheet.default_para = rest.default_para;
                sheet.default_para_present = rest.default_para_present;
                sheet.latent_styles = rest.latent_styles;
            }
            (None, None) => {}
        }
    }
    sort(&mut sheet.styles, |s| format!("style:{}", s.id), rank);
    Ok(())
}

pub(super) fn patch_lists(numbering: &mut Arc<Numbering>, ops: &[Op], rank: &Places) -> Result<(), CmdError> {
    if !ops.iter().any(|(k, _, _)| group(k) == LISTS) {
        return Ok(());
    }
    let lists = Arc::make_mut(numbering);
    for (key, value, _) in ops.iter().filter(|(k, _, _)| group(k) == LISTS) {
        let id = key.split_once(':').and_then(|(_, id)| id.parse::<u32>().ok());
        if key.starts_with("abs:") {
            let new: Option<AbstractNum> = value.as_ref().map(|v| read(key, v)).transpose()?;
            put(&mut lists.abstracts, |a| Some(a.id) == id, new);
        } else {
            let new: Option<Num> = value.as_ref().map(|v| read(key, v)).transpose()?;
            put(&mut lists.nums, |n| Some(n.id) == id, new);
        }
    }
    sort(&mut lists.abstracts, |a| format!("abs:{}", a.id), rank);
    sort(&mut lists.nums, |n| format!("num:{}", n.id), rank);
    Ok(())
}

pub(super) fn patch_other(doc: &mut Document, ops: &[Op]) -> Result<(), CmdError> {
    for (key, value, _) in ops {
        let id = key.split_once(':').and_then(|(_, id)| id.parse::<u32>().ok());
        match (group(key), id, value) {
            (PARTS, Some(id), Some(v)) => {
                doc.parts.insert(id, read::<Part>(key, v)?);
            }
            (PARTS, Some(id), None) => {
                doc.parts.remove(&id);
            }
            (COMMENTS, Some(id), Some(v)) => {
                doc.comments.insert(id, read::<Comment>(key, v)?);
            }
            (COMMENTS, Some(id), None) => {
                doc.comments.remove(&id);
            }
            (SINGLES, _, Some(v)) => match key.as_str() {
                "lastSection" => doc.last_section = read(key, v)?,
                "settings" => doc.settings = read(key, v)?,
                "core" => doc.core = read(key, v)?,
                "sources" => doc.sources = read(key, v)?,
                "customProps" => doc.custom_props = read(key, v)?,
                "footnoteSeparators" => doc.footnote_separators = read(key, v)?,
                "endnoteSeparators" => doc.endnote_separators = read(key, v)?,
                "glossary" => doc.glossary = read(key, v)?,
                "revisions" => doc.revisions = read(key, v)?,
                _ => {}
            },
            _ => {}
        }
    }
    Ok(())
}
