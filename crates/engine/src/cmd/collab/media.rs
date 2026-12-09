//! SPIKE (mesh-spike): the pictures of a shared document.
//!
//! A picture goes to the others as an entry of its own, `media:<name>`, its value the bytes in
//! base64, where the name is made from the bytes (see `names`): two people who insert pictures at
//! once never give two the same name, and the same picture is one entry whoever sends it. It goes
//! out on the pull that sends the first value naming it (a block, a part, the settings), in that
//! pull's `doc`, which `collab.apply` takes in before any block: so whoever is given a block is
//! given its pictures, and whoever joins is given every picture the document's values name. An
//! entry is never changed and never taken away: an Undo may bring back a block that names it.
//!
//! Bytes that arrive are stored under their name, in the document and in every undo and redo
//! step, unless this person holds the same bytes already. A block that arrives before its
//! picture names it by the key it will be stored under, and shows it once it comes.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::names::picture_name;
use crate::CmdError;

/// What begins the key of a picture's entry.
pub(super) const PREFIX: &str = "media:";

/// The largest picture taken from someone else, as for one inserted here.
const MAX_BYTES: usize = 200 << 20;

/// The entries for pictures as they leave.
pub(super) fn entries(pictures: Vec<(String, Arc<Vec<u8>>)>) -> Vec<Value> {
    pictures.into_iter().map(|(name, bytes)| json!({"key": format!("{PREFIX}{name}"), "value": STANDARD.encode(&*bytes)})).collect()
}

/// A name as `names` makes them: 64 hex digits, a dot and a short extension.
fn well_formed(name: &str) -> bool {
    let Some((hash, ext)) = name.split_once('.') else { return false };
    hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}

/// The pictures among `collab.apply`'s `doc` entries, checked: a name that is not one, bytes
/// that are not base64, too many of them, or bytes that are not the ones the name was made from
/// are refused. Taking one away is refused too: pictures stay.
pub(super) fn parse(v: &Value) -> Result<Vec<(String, Arc<Vec<u8>>)>, CmdError> {
    let Some(list) = v.get("doc").and_then(Value::as_array) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for op in list {
        let Some(name) = op.get("key").and_then(Value::as_str).and_then(|k| k.strip_prefix(PREFIX)) else { continue };
        let bad = |why: &str| CmdError::Params(format!("collab.apply: {PREFIX}{name}: {why}"));
        if !well_formed(name) {
            return Err(bad("not a picture's name (64 hex digits and an extension)"));
        }
        let text = op.get("value").and_then(Value::as_str).ok_or_else(|| bad("a picture is never taken away; its value is base64"))?;
        if text.len() / 4 * 3 > MAX_BYTES {
            return Err(bad("larger than 200 MB"));
        }
        let bytes = STANDARD.decode(text).map_err(|e| bad(&format!("not base64: {e}")))?;
        let ext = name.split_once('.').map_or("", |(_, e)| e);
        if picture_name(&bytes, ext) != name {
            return Err(bad("the bytes are not the ones its name was made from"));
        }
        out.push((name.to_string(), Arc::new(bytes)));
    }
    Ok(out)
}
