//! Icon packs for architecture diagrams, installed by the person who uses them.
//!
//! WordCraft ships no vendor's icons. Someone who wants a vendor's (AWS, Azure, Google Cloud,
//! Kubernetes…) downloads that vendor's icon set, under that vendor's terms, and installs it
//! under a short name (`diagram.installIconPack {name: "aws", path: "…/icons.zip"}`). A
//! diagram then names an icon with the pack's name in front (`aws:lambda`). The pack's SVG
//! files are read into WordCraft's own drawing (`wordcraft_formats::svg`) and kept in the app's
//! settings folder, so they are there the next time; a host or an agent can install a pack from
//! files it gives (`files`) for the run only.
//!
//! An icon's name is its file's name made plain: lower case, words joined by `-`, without the
//! vendor's numbering, size and kind (`Arch_Amazon-EC2_48.svg` is `ec2` and `amazon-ec2`;
//! `10021-icon-service-Virtual-Machine.svg` is `virtual-machine`). A name that isn't one is
//! found by the names it is part of, the shortest first.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use wordcraft_doc::graphic::GraphicItem;

/// Most icons in one pack.
pub const MAX_ICONS: usize = 20_000;
/// Most bytes of SVG read for one pack.
pub const MAX_PACK_BYTES: u64 = 200 << 20;
/// Most packs installed.
const MAX_PACKS: usize = 64;

struct Pack {
    /// Where it came from, as given when it was installed.
    source: String,
    /// By name, each name its file had and the plainer ones.
    icons: BTreeMap<String, Arc<Vec<GraphicItem>>>,
    /// By name, the SVG each was read from, to keep it.
    svgs: BTreeMap<String, String>,
}

struct Registry {
    loaded: bool,
    packs: BTreeMap<String, Pack>,
    /// For tests: a folder in place of the settings folder's, or none at all.
    dir: Option<Option<std::path::PathBuf>>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { loaded: false, packs: BTreeMap::new(), dir: None });

fn registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut r = REGISTRY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !r.loaded {
        r.loaded = true;
        load(&mut r);
    }
    f(&mut r)
}

/// Where packs are kept: `<settings>/icon-packs`.
fn dir(r: &Registry) -> Option<std::path::PathBuf> {
    if let Some(d) = &r.dir {
        return d.clone();
    }
    // Tests never read or write the person's own packs.
    #[cfg(test)]
    {
        None
    }
    #[cfg(all(not(test), not(target_arch = "wasm32")))]
    {
        wordcraft_control_key::settings_dir().map(|d| d.join("icon-packs"))
    }
    #[cfg(all(not(test), target_arch = "wasm32"))]
    {
        None
    }
}

#[cfg(target_arch = "wasm32")]
fn load(_r: &mut Registry) {}

#[cfg(not(target_arch = "wasm32"))]
fn load(r: &mut Registry) {
    let Some(d) = dir(r) else { return };
    let Ok((entries, _)) = crate::io::list_dir(&d, MAX_PACKS * 4) else { return };
    for e in entries.into_iter().filter(|e| !e.dir).take(MAX_PACKS) {
        let p = e.path;
        let Some(name) = p.file_stem().and_then(|s| s.to_str()).filter(|n| valid_name(n)).map(str::to_string) else { continue };
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(bytes) = crate::io::read_file_capped(&p.to_string_lossy(), MAX_PACK_BYTES * 2, "icon pack") else { continue };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let source = v.get("source").and_then(Value::as_str).unwrap_or("").to_string();
        let files: Vec<(String, Vec<u8>)> = v
            .get("icons")
            .and_then(Value::as_object)
            .map(|o| o.iter().take(MAX_ICONS).filter_map(|(k, s)| Some((format!("{k}.svg"), s.as_str()?.as_bytes().to_vec()))).collect())
            .unwrap_or_default();
        let (pack, _) = build(source, files);
        r.packs.insert(name, pack);
    }
}

/// A pack's name: 1–32 of `a`–`z`, `0`–`9` and `-`.
pub fn valid_name(n: &str) -> bool {
    (1..=32).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A name made plain: lower case, words joined by `-`.
fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The names an icon file goes by: its own made plain, and that without the vendor's numbering,
/// kind prefix, size and colour scheme, and without the vendor's own name in front.
pub fn names_of(path: &str) -> Vec<String> {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let mut n = plain(stem);
    let whole = n.clone();
    // `10021-icon-service-virtual-machine` (a number, then the kind).
    if let Some((num, rest)) = n.split_once('-')
        && num.bytes().all(|b| b.is_ascii_digit())
    {
        n = rest.to_string();
    }
    for p in ["icon-service-", "arch-category-", "arch-group-", "arch-", "res-", "icon-"] {
        if let Some(r) = n.strip_prefix(p) {
            n = r.to_string();
            break;
        }
    }
    for s in ["-light", "-dark"] {
        if let Some(r) = n.strip_suffix(s) {
            n = r.to_string();
        }
    }
    if let Some((rest, size)) = n.rsplit_once('-')
        && matches!(size, "16" | "24" | "32" | "48" | "64" | "128")
    {
        n = rest.to_string();
    }
    let mut out = vec![n.clone()];
    for v in ["aws-", "amazon-", "azure-", "microsoft-", "google-cloud-", "google-", "gcp-", "k8s-", "kubernetes-"] {
        if let Some(r) = n.strip_prefix(v).filter(|r| !r.is_empty()) {
            out.push(r.to_string());
            break;
        }
    }
    out.push(whole);
    out.retain(|s| !s.is_empty());
    out.dedup();
    out
}

/// A pack from SVG files, and how many could not be read.
fn build(source: String, files: Vec<(String, Vec<u8>)>) -> (Pack, usize) {
    let mut pack = Pack { source, icons: BTreeMap::new(), svgs: BTreeMap::new() };
    let mut skipped = 0;
    for (path, bytes) in files.into_iter().take(MAX_ICONS) {
        let names = names_of(&path);
        let Some(first) = names.first().cloned() else {
            skipped += 1;
            continue;
        };
        // The same icon at another size or in another colour scheme: the first is kept.
        if pack.icons.contains_key(&first) {
            continue;
        }
        let Ok(items) = wordcraft_formats::svg::icon_items(&bytes) else {
            skipped += 1;
            continue;
        };
        let items = Arc::new(items);
        for n in names {
            pack.icons.entry(n).or_insert_with(|| items.clone());
        }
        pack.svgs.insert(first, String::from_utf8_lossy(&bytes).into_owned());
    }
    (pack, skipped)
}

/// Installs (or replaces) pack `name` from SVG files, keeping it for later runs when `save`.
/// Returns how many icons it has and how many files could not be read.
pub fn install(name: &str, source: &str, files: Vec<(String, Vec<u8>)>, save: bool) -> Result<(usize, usize), String> {
    if !valid_name(name) {
        return Err(format!("`name`: 1–32 of a–z, 0–9 and `-` (it goes before each icon's name: `{}:…`)", name.chars().take(32).collect::<String>()));
    }
    registry(|r| install_in(r, name, source, files, save))
}

fn install_in(r: &mut Registry, name: &str, source: &str, files: Vec<(String, Vec<u8>)>, save: bool) -> Result<(usize, usize), String> {
    let (pack, skipped) = build(source.to_string(), files);
    let count = pack.svgs.len();
    if count == 0 {
        return Err(format!("no icon could be read ({skipped} files were not SVG icons WordCraft can draw)"));
    }
    if !r.packs.contains_key(name) && r.packs.len() >= MAX_PACKS {
        return Err(format!("at most {MAX_PACKS} icon packs"));
    }
    if save && let Some(d) = dir(r) {
        keep(&d, name, source, &pack)?;
    }
    r.packs.insert(name.to_string(), pack);
    Ok((count, skipped))
}

/// Keeps `pack` in folder `d` as `<name>.json`: its source and the SVG of each icon.
#[cfg(not(target_arch = "wasm32"))]
fn keep(d: &std::path::Path, name: &str, source: &str, pack: &Pack) -> Result<(), String> {
    let icons: serde_json::Map<String, Value> = pack.svgs.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let body = serde_json::to_vec(&json!({"source": source, "icons": icons})).map_err(|e| e.to_string())?;
    crate::io::create_dir(d)?;
    crate::io::write_file(&d.join(format!("{name}.json")).to_string_lossy(), &body)
}

#[cfg(target_arch = "wasm32")]
fn keep(_d: &std::path::Path, _name: &str, _source: &str, _pack: &Pack) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn forget(d: &std::path::Path, name: &str) {
    let _ = crate::io::remove_file(&d.join(format!("{name}.json")));
}

#[cfg(target_arch = "wasm32")]
fn forget(_d: &std::path::Path, _name: &str) {}

/// Removes pack `name`, here and from the settings folder. Whether it was there.
pub fn remove(name: &str) -> bool {
    registry(|r| {
        let had = r.packs.remove(name).is_some();
        if valid_name(name)
            && let Some(d) = dir(r)
        {
            forget(&d, name);
        }
        had
    })
}

/// The installed packs: name, icons and where each came from.
pub fn list() -> Vec<Value> {
    registry(|r| r.packs.iter().map(|(n, p)| json!({"name": n, "icons": p.svgs.len(), "source": p.source})).collect())
}

/// Pack `pack`'s icon names containing `query`, at most `limit`.
pub fn names(pack: &str, query: &str, limit: usize) -> Option<Vec<String>> {
    let q = plain(query);
    registry(|r| r.packs.get(pack).map(|p| p.svgs.keys().filter(|k| q.is_empty() || k.contains(&q)).take(limit).cloned().collect()))
}

/// The icon `pack:name`, as items in a box one unit square.
pub fn lookup(full: &str) -> Option<Vec<GraphicItem>> {
    let (pack, name) = full.split_once(':')?;
    let n = plain(name);
    registry(|r| {
        let p = r.packs.get(pack.trim())?;
        if let Some(i) = p.icons.get(&n) {
            return Some(i.as_ref().clone());
        }
        // Part of a longer name: the shortest such, then the first in order.
        let joined = n.replace('-', "");
        p.icons
            .iter()
            .filter(|(k, _)| k.contains(&n) || (!joined.is_empty() && k.replace('-', "").contains(&joined)))
            .min_by_key(|(k, _)| k.len())
            .map(|(_, i)| i.as_ref().clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r##"<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="#ff9900"/></svg>"##;

    #[test]
    fn file_names_are_made_plain() {
        assert_eq!(names_of("Architecture-Service-Icons/Arch_Compute/48/Arch_Amazon-EC2_48.svg"), ["amazon-ec2", "ec2", "arch-amazon-ec2-48"]);
        assert_eq!(names_of("Arch_AWS-Lambda_48.svg")[..2], ["aws-lambda".to_string(), "lambda".to_string()]);
        assert_eq!(names_of("Icons/compute/10021-icon-service-Virtual-Machine.svg")[0], "virtual-machine");
        assert_eq!(names_of("Res_Amazon-Simple-Storage-Service_Bucket_48_Light.svg")[0], "amazon-simple-storage-service-bucket");
        assert_eq!(names_of("cloud_run.svg"), ["cloud-run"]);
    }

    #[test]
    fn a_pack_is_kept_in_its_folder_and_read_back() {
        let dir = std::env::temp_dir().join(format!("wc-icon-packs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut r = Registry { loaded: true, packs: BTreeMap::new(), dir: Some(Some(dir.clone())) };
        let files = vec![("Arch_Amazon-EC2_48.svg".to_string(), SQUARE.as_bytes().to_vec()), ("broken.svg".to_string(), b"<nope".to_vec())];
        assert_eq!(install_in(&mut r, "vendor", "test", files, true), Ok((1, 1)));
        let mut again = Registry { loaded: false, packs: BTreeMap::new(), dir: Some(Some(dir.clone())) };
        load(&mut again);
        let p = again.packs.get("vendor").map(|p| (p.source.clone(), p.svgs.len(), p.icons.contains_key("ec2")));
        assert_eq!(p, Some(("test".to_string(), 1, true)));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(install_in(&mut r, "vendor", "test", vec![], false).is_err(), "a pack with no icon");
    }

    #[test]
    fn icons_are_found_by_name_or_part_of_one() {
        let files = vec![
            ("Arch_Amazon-Simple-Queue-Service_48.svg".to_string(), SQUARE.as_bytes().to_vec()),
            ("Arch_Amazon-Simple-Queue-Service-Extended_48.svg".to_string(), SQUARE.as_bytes().to_vec()),
        ];
        install("lookup-test", "test", files, false).unwrap();
        assert!(lookup("lookup-test:simple-queue-service").is_some());
        assert!(lookup("lookup-test:Simple Queue Service").is_some(), "made plain");
        assert!(lookup("lookup-test:queue").is_some(), "part of a name");
        assert!(lookup("lookup-test:nothing-like-it").is_none());
        assert!(lookup("no-such-pack:queue").is_none());
        assert_eq!(names("lookup-test", "extended", 10).map(|n| n.len()), Some(1));
        assert!(remove("lookup-test"));
        assert!(lookup("lookup-test:queue").is_none());
        assert!(install("Bad Name", "test", vec![], false).is_err());
    }
}
