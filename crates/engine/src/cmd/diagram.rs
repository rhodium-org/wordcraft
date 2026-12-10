//! Insert › Diagram: diagrams written as Mermaid source, for people and agents alike.
//!
//! A diagram is an inline [`InlineObject::Graphic`] whose graphic keeps its source
//! ([`MermaidSpec`]); WordCraft reads and lays it out itself (`wordcraft_doc::mermaid`) and
//! draws it with the items every graphic is drawn with. `insert.diagram` puts one in,
//! `diagram.source` reads the selected one's source and `diagram.setSource` changes it, each one
//! undo step. Source that can't be read is refused with the line it fails on; a kind of diagram
//! WordCraft doesn't draw is kept and shown as a box saying so.

use std::sync::Arc;

use serde_json::{Value, json};
use wordcraft_doc::Document;
use wordcraft_doc::StoryRef;
use wordcraft_doc::graphic::Graphic;
use wordcraft_doc::mermaid::{self, MAX_SOURCE, MermaidSpec};
use wordcraft_doc::para::{Float, InlineObject};

use super::delete_selection;
use super::objects::selected;
use crate::{CmdError, CmdResult, CommandSpec, Selection, Session, p};

/// What a new diagram shows when no source is given.
pub const SAMPLE: &str =
    "flowchart TD\n    A[Idea] --> B{Worth doing?}\n    B -->|Yes| C[Plan it]\n    B -->|No| D[Let it go]\n    C --> E([Done])\n";

/// The tallest a diagram is made when inserted or changed, points (9 inches).
const MAX_H: f32 = 648.0;

/// What `source` is, for the params docs and errors.
macro_rules! source_doc {
    () => {
        "string (Mermaid: `flowchart`/`graph`, `sequenceDiagram`, `stateDiagram`, `classDiagram`, `mindmap` or `architecture-beta`; another kind is kept and shown as unsupported)"
    };
}
const SOURCE: &str = source_doc!();

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("insert.diagram", "Diagram", "Insert › Illustrations", insert)
            .params(concat!(r#"{"source"?: "#, source_doc!(), r#" (default: a sample flowchart), "width"?: pt, "pane"?: bool (open the source pane)} → {width, height, type} (refused with the line that can't be read)"#)),
        CommandSpec::new("diagram.list", "Diagrams", "Diagram › Source", list)
            .params(r#"{} → [{index, source, type, error: {line, message} | null}] (the body's diagrams, in reading order)"#)
            .pure(),
        CommandSpec::new("diagram.source", "Diagram Source", "Diagram › Source", source)
            .params(r#"{"index"?: n (the body's n-th diagram, 0 first; default: the selected one)} → {source, type: "flowchart"|"sequence"|"state"|"class"|"mindmap"|"architecture"|"unsupported", error: {line, message} | null}"#)
            .pure(),
        CommandSpec::new("diagram.setSource", "Change Diagram Source", "Diagram › Source", set_source)
            .params(concat!(r#"{"source": "#, source_doc!(), r#", "index"?: n (the body's n-th diagram, 0 first; default: the selected one)} → {width, height, type} (refused with the line that can't be read; the diagram stays as it was)"#)),
        CommandSpec::new("diagram.installIconPack", "Install Icon Pack", "Diagram › Icons", install_pack)
            .params(r#"{"name": string (1–32 of a–z, 0–9, `-`; icons are then `name:icon`), "path"?: folder or .zip of SVG icons (a vendor's icon download, under its own terms), "files"?: {file name: SVG text}, "save"?: bool (default true: kept for later runs)} → {name, icons, skipped}"#)
            .pure(),
        CommandSpec::new("diagram.iconPacks", "Icon Packs", "Diagram › Icons", |_, _| Ok(Value::Array(packs::list())))
            .params(r#"{} → [{name, icons, source}] (the installed icon packs)"#)
            .pure(),
        CommandSpec::new("diagram.icons", "Icons", "Diagram › Icons", icon_names)
            .params(r#"{"pack"?: string (default: WordCraft's own icons), "query"?: string, "limit"?: n (default 200)} → {pack, icons: [name]} (what `service id(icon)` can name: `pack:name`, or one of WordCraft's own)"#)
            .pure(),
        CommandSpec::new("diagram.removeIconPack", "Remove Icon Pack", "Diagram › Icons", |_, v| {
            let name = p::str(v, "name").ok_or_else(|| CmdError::Params("`name`: an installed icon pack".into()))?;
            Ok(json!({"removed": packs::remove(name)}))
        })
        .params(r#"{"name": string} → {removed} (diagrams already drawn keep their icons)"#)
        .pure(),
        CommandSpec::new("diagram.sourcePane", "Diagram Source Pane", "Diagram › Source", |s, v| {
            let on = p::bool(v, "value").unwrap_or(!s.view.diagram_pane);
            s.view.diagram_pane = on;
            Ok(json!({"value": on}))
        })
        .params(r#"{"value"?: bool} (no value: show or hide the pane where the selected diagram's source is edited)"#)
        .pure(),
    ]
}

/// The selected diagram's source, when a diagram is selected.
pub fn selected_diagram(s: &Session) -> Option<Arc<MermaidSpec>> {
    match selected(s) {
        Some((_, InlineObject::Graphic { graphic, .. })) => graphic.mermaid.clone(),
        _ => None,
    }
}

/// The body's diagrams in reading order: where each is, and its source.
fn body_diagrams(s: &Session) -> Vec<(wordcraft_doc::Pos, Arc<MermaidSpec>)> {
    let mut out = Vec::new();
    for path in s.doc.para_paths(StoryRef::Body) {
        let Some(para) = s.doc.para(StoryRef::Body, &path) else { continue };
        for (off, obj) in para.objects_with_offsets() {
            if let InlineObject::Graphic { graphic, .. } = obj
                && let Some(m) = &graphic.mermaid
            {
                out.push((wordcraft_doc::Pos { story: StoryRef::Body, path: path.clone(), off }, m.clone()));
            }
        }
    }
    out
}

/// With `index`, the body's diagram it names is selected; without, one must be selected.
fn pick(s: &mut Session, v: &Value) -> Result<(), CmdError> {
    match v.get("index") {
        None | Some(Value::Null) => {
            selected_diagram(s).map(|_| ()).ok_or_else(|| CmdError::Disabled("select a diagram first, or give `index`".into()))
        }
        Some(_) => {
            let i = index_of(v)?;
            let all = body_diagrams(s);
            let (pos, _) = all.get(i).ok_or_else(|| CmdError::Params(format!("no diagram {i}: the body has {}", all.len())))?;
            let mut end = pos.clone();
            end.off += wordcraft_doc::para::OBJ.len_utf8();
            s.sel = Selection { anchor: pos.clone(), focus: end };
            Ok(())
        }
    }
}

fn describe(spec: &MermaidSpec) -> Value {
    let error = mermaid::parse(&spec.source).err().map(|e| json!({"line": e.line, "message": e.message}));
    json!({"source": spec.source, "type": kind_of(&spec.source), "error": error})
}

fn list(s: &mut Session, _: &Value) -> CmdResult {
    Ok(Value::Array(
        body_diagrams(s)
            .iter()
            .enumerate()
            .map(|(i, (_, m))| {
                let mut d = describe(m);
                d["index"] = json!(i);
                d
            })
            .collect(),
    ))
}

fn diagram_graphic(source: &str) -> Graphic {
    mermaid::graphic_with(source, &packs::lookup)
}

/// Most bytes of a zip of icons read.
const MAX_ZIP: u64 = 512 << 20;

/// The SVG files of a folder (and the folders in it) or a zip, by path.
#[cfg(not(target_arch = "wasm32"))]
fn svg_files(path: &str) -> Result<Vec<(String, Vec<u8>)>, CmdError> {
    let p = std::path::Path::new(path);
    // A folder of icons, or else one file: a zip of them.
    let Ok((first, _)) = crate::io::list_dir(p, 1 << 16) else {
        let bytes = crate::io::read_file_capped(path, MAX_ZIP, "icon zip").map_err(CmdError::Failed)?;
        return wordcraft_formats::svg::svgs_in_zip(&bytes, packs::MAX_ICONS, packs::MAX_PACK_BYTES)
            .map_err(|e| CmdError::Params(format!("{path}: {e}")));
    };
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut todo = vec![(first, 0usize)];
    while let Some((entries, depth)) = todo.pop() {
        for e in entries {
            if e.dir {
                if depth < 16
                    && let Ok((inner, _)) = crate::io::list_dir(&e.path, 1 << 16)
                {
                    todo.push((inner, depth + 1));
                }
                continue;
            }
            if !e.name.to_ascii_lowercase().ends_with(".svg") {
                continue;
            }
            if out.len() >= packs::MAX_ICONS || total >= packs::MAX_PACK_BYTES {
                return Ok(out);
            }
            if let Ok(bytes) = crate::io::read_file_capped(&e.path.to_string_lossy(), wordcraft_formats::svg::MAX_BYTES as u64, "icon") {
                total += bytes.len() as u64;
                out.push((e.path.to_string_lossy().into_owned(), bytes));
            }
        }
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
fn svg_files(_path: &str) -> Result<Vec<(String, Vec<u8>)>, CmdError> {
    Err(CmdError::Disabled("the web app installs icon packs from `files`".into()))
}

fn install_pack(_: &mut Session, v: &Value) -> CmdResult {
    let name = p::str(v, "name").ok_or_else(|| CmdError::Params("`name`: the pack's short name (aws, azure, gcp, k8s…)".into()))?;
    let (files, source) = match (p::str(v, "path"), v.get("files").and_then(Value::as_object)) {
        (Some(path), _) => (svg_files(path)?, path.to_string()),
        (None, Some(files)) => (
            files.iter().take(packs::MAX_ICONS).filter_map(|(k, s)| Some((k.clone(), s.as_str()?.as_bytes().to_vec()))).collect(),
            "files".to_string(),
        ),
        (None, None) => return Err(CmdError::Params("give `path` (a folder or .zip of SVG icons) or `files` ({name: SVG text})".into())),
    };
    let save = p::bool(v, "save").unwrap_or(true);
    let (icons, skipped) = packs::install(name, &source, files, save).map_err(CmdError::Params)?;
    Ok(json!({"name": name, "icons": icons, "skipped": skipped}))
}

fn icon_names(_: &mut Session, v: &Value) -> CmdResult {
    let query = p::str(v, "query").unwrap_or("");
    let limit = p::u64(v, "limit").map_or(200, |l| usize::try_from(l).unwrap_or(usize::MAX)).min(packs::MAX_ICONS);
    match p::str(v, "pack") {
        None => {
            let q = query.to_ascii_lowercase();
            let names: Vec<&str> = mermaid::icons::builtin_names().into_iter().filter(|n| n.contains(&q)).take(limit).collect();
            Ok(json!({"pack": null, "icons": names}))
        }
        Some(pack) => {
            let names = packs::names(pack, query, limit).ok_or_else(|| {
                CmdError::Params(format!("no icon pack `{}` (diagram.iconPacks lists them)", pack.chars().take(32).collect::<String>()))
            })?;
            Ok(json!({"pack": pack, "icons": names}))
        }
    }
}

fn is_diagram(o: &InlineObject) -> bool {
    matches!(o, InlineObject::Graphic { graphic, .. } if graphic.mermaid.is_some())
}

/// Pixels per point of a diagram's picture.
const PICTURE_SCALE: f32 = 2.0;

/// A picture of `graphic` shown `w` × `h` points, as PNG.
fn render(graphic: &Arc<Graphic>, w: f32, h: f32) -> Option<Vec<u8>> {
    use wordcraft_doc::para::{Anchor, Wrap};
    let (w, h) = (w.clamp(4.0, 2000.0), h.clamp(4.0, 2000.0));
    let mut d = Document::new();
    let sec = &mut d.last_section;
    (sec.page_w, sec.page_h) = (w, h);
    (sec.margin_top, sec.margin_bottom, sec.margin_left, sec.margin_right) = (0.0, 0.0, 0.0, 0.0);
    (sec.header, sec.footer, sec.gutter) = (0.0, 0.0, 0.0);
    // In front of the text at the page's corner, so the paragraph it is anchored in moves nothing.
    let float = Float { wrap: Wrap::InFrontOfText, h_rel: Anchor::Page, v_rel: Anchor::Page, ..Float::default() };
    let obj = InlineObject::Graphic { w, h, alt: String::new(), float, graphic: graphic.clone() };
    d.ensure_nonempty();
    let at = wordcraft_doc::Pos { story: StoryRef::Body, path: wordcraft_doc::Path(vec![0]), off: 0 };
    d.insert_object(&at, obj, &Default::default()).ok()?;
    let l = wordcraft_layout::layout(&d, &mut wordcraft_layout::LayoutCache::new(), &Default::default());
    let page = l.pages.first()?;
    let png = wordcraft_render::render_page(&d, page, PICTURE_SCALE, &Default::default()).to_png();
    (!png.is_empty()).then_some(png)
}

/// `doc` with each diagram as a picture of it that holds its source (a PNG text chunk,
/// [`mermaid::png_with_source`]), for a format that has no diagrams (Word, ODF, RTF, HTML…):
/// Word and other programs show the picture, and a file opened again in WordCraft has the diagram
/// again ([`restore`]). The picture's description is the diagram's alternative text only, so
/// changing it, clearing it or marking the picture decorative keeps the source, and screen
/// readers don't read the source out. `None` when there is no diagram.
pub(crate) fn as_pictures(doc: &Document) -> Option<Document> {
    let mut out = doc.clone();
    let mut media: Vec<(String, Vec<u8>)> = Vec::new();
    let mut n = 0usize;
    out.objects_mut(&is_diagram, &mut |o| {
        let InlineObject::Graphic { w, h, alt, float, graphic } = o else { return };
        let Some(spec) = graphic.mermaid.clone() else { return };
        let Some(png) = render(graphic, *w, *h).and_then(|png| mermaid::png_with_source(&png, &spec.source)) else { return };
        let key = loop {
            n += 1;
            let key = format!("diagram{n}.png");
            if !doc.media.contains_key(&key) {
                break key;
            }
        };
        *o = InlineObject::Image {
            media: key.clone(),
            w: *w,
            h: *h,
            alt: alt.clone(),
            float: float.clone(),
            crop: [0.0; 4],
            fx: Default::default(),
            ole: None,
        };
        media.push((key, png));
    });
    if media.is_empty() {
        return None;
    }
    for (key, png) in media {
        out.media.insert(key, Arc::new(png));
    }
    Some(out)
}

/// Every picture key a story's objects show (pictures, chart and diagram pictures, group
/// members), and the page background's.
fn pictures_shown(doc: &Document) -> std::collections::HashSet<String> {
    fn object(o: &InlineObject, depth: usize, out: &mut std::collections::HashSet<String>) {
        match o {
            InlineObject::Image { media, .. } => {
                out.insert(media.clone());
            }
            InlineObject::Graphic { graphic, .. } => {
                for i in &graphic.items {
                    if let wordcraft_doc::graphic::GraphicItem::Image { media, .. } = i {
                        out.insert(media.clone());
                    }
                }
            }
            InlineObject::Group { children, .. } if depth < 16 => children.iter().for_each(|c| object(&c.obj, depth + 1, out)),
            _ => {}
        }
    }
    let mut out = std::collections::HashSet::new();
    let stories = std::iter::once(StoryRef::Body).chain(doc.parts.keys().map(|id| StoryRef::Part(*id)));
    for story in stories {
        for path in doc.para_paths(story) {
            for o in doc.para(story, &path).map(|p| p.objects.as_slice()).unwrap_or(&[]) {
                object(o, 0, &mut out);
            }
        }
    }
    if let Some(p) = &doc.settings.page_picture {
        out.insert(p.media.clone());
    }
    out
}

/// Pictures that stand for diagrams (see [`as_pictures`]) made diagrams again: from the source in
/// the picture first, else from a description that holds it (files saved before the source went
/// into the picture).
pub(crate) fn restore(doc: &mut Document) {
    let in_pictures: std::collections::HashMap<String, String> =
        doc.media.iter().filter_map(|(key, bytes)| mermaid::source_from_png(bytes).map(|src| (key.clone(), src))).collect();
    let stands = |o: &InlineObject| matches!(o, InlineObject::Image { media, alt, .. } if in_pictures.contains_key(media) || alt.starts_with(mermaid::PICTURE_MARK));
    let mut gone: Vec<String> = Vec::new();
    doc.objects_mut(&stands, &mut |o| {
        let InlineObject::Image { media, w, h, alt, float, .. } = o else { return };
        let old = mermaid::from_picture_description(alt);
        let (source, alt) = match (in_pictures.get(media.as_str()), old) {
            // A description from an older save that still holds the source: its alternative text.
            (Some(src), Some((_, old_alt))) => (src.clone(), old_alt),
            (Some(src), None) => (src.clone(), alt.clone()),
            (None, Some(old)) => old,
            (None, None) => return,
        };
        gone.push(media.clone());
        *o = InlineObject::Graphic { w: *w, h: *h, alt, float: float.clone(), graphic: Arc::new(diagram_graphic(&source)) };
    });
    if gone.is_empty() {
        return;
    }
    // Their pictures go, unless something else still shows them.
    let used = pictures_shown(doc);
    for key in gone {
        if !used.contains(&key) {
            doc.media.remove(&key);
        }
    }
}

/// `source` checked: a diagram WordCraft can't read is refused with its line.
fn checked(v: &Value, key: &str) -> Result<Option<String>, CmdError> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(src)) => {
            if src.len() > MAX_SOURCE {
                return Err(CmdError::Params(format!("`{key}`: at most {MAX_SOURCE} bytes")));
            }
            mermaid::parse(src).map_err(|e| CmdError::Params(format!("diagram source, {e}")))?;
            Ok(Some(src.clone()))
        }
        Some(_) => Err(CmdError::Params(format!("`{key}`: {SOURCE}"))),
    }
}

fn kind_of(source: &str) -> &'static str {
    match mermaid::parse(source) {
        Ok(mermaid::Diagram::Flow(_)) => "flowchart",
        Ok(mermaid::Diagram::Sequence(_)) => "sequence",
        Ok(mermaid::Diagram::State(_)) => "state",
        Ok(mermaid::Diagram::Class(_)) => "class",
        Ok(mermaid::Diagram::Mindmap(_)) => "mindmap",
        Ok(mermaid::Diagram::Architecture(_)) => "architecture",
        Ok(mermaid::Diagram::Unsupported(_)) | Err(_) => "unsupported",
    }
}

/// The size a diagram drawn `natural` points is shown at: at most `width` and the text width
/// wide and [`MAX_H`] tall, never larger than it was drawn.
fn fitted(s: &Session, natural: (f32, f32), width: Option<f32>) -> (f32, f32) {
    let max_w = s.doc.sections().first().map(|(_, sp)| sp.text_width()).unwrap_or(468.0).max(36.0);
    let want = width.filter(|w| w.is_finite()).map_or(max_w, |w| w.clamp(36.0, 2000.0).min(max_w));
    let (nw, nh) = (natural.0.max(1.0), natural.1.max(1.0));
    let k = (want / nw).min(MAX_H / nh).min(1.0);
    ((nw * k).max(4.0), (nh * k).max(4.0))
}

fn insert(s: &mut Session, v: &Value) -> CmdResult {
    let src = checked(v, "source")?.unwrap_or_else(|| SAMPLE.to_string());
    let graphic = diagram_graphic(&src);
    let (w, h) = fitted(s, (graphic.w, graphic.h), p::f32(v, "width"));
    let out = json!({"width": w, "height": h, "type": kind_of(&src)});
    let props = s.typing_props();
    let at = delete_selection(s)?;
    let obj = InlineObject::Graphic { w, h, alt: String::new(), float: Float::default(), graphic: Arc::new(graphic) };
    let end = s.doc.insert_object(&at, obj, &props)?;
    s.sel = Selection { anchor: at, focus: end };
    if p::bool(v, "pane") == Some(true) {
        s.view.diagram_pane = true;
    }
    Ok(out)
}

fn source(s: &mut Session, v: &Value) -> CmdResult {
    let spec = match v.get("index").filter(|i| !i.is_null()) {
        Some(_) => {
            let i = index_of(v)?;
            let all = body_diagrams(s);
            all.get(i).map(|(_, m)| m.clone()).ok_or_else(|| CmdError::Params(format!("no diagram {i}: the body has {}", all.len())))?
        }
        None => selected_diagram(s).ok_or_else(|| CmdError::Disabled("select a diagram first, or give `index`".into()))?,
    };
    Ok(describe(&spec))
}

fn index_of(v: &Value) -> Result<usize, CmdError> {
    p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index`: the body's n-th diagram, 0 first".into()))
}

fn set_source(s: &mut Session, v: &Value) -> CmdResult {
    let src = checked(v, "source")?.ok_or_else(|| CmdError::Params(format!("`source` is required: {SOURCE}")))?;
    pick(s, v)?;
    let (pos, obj) = selected(s).ok_or_else(|| CmdError::Disabled("select a diagram first".into()))?;
    let InlineObject::Graphic { w: old_w, graphic: old, .. } = obj else { return Err(CmdError::Disabled("select a diagram first".into())) };
    if old.mermaid.is_none() {
        return Err(CmdError::Disabled("select a diagram first".into()));
    }
    let graphic = diagram_graphic(&src);
    // At the scale it was shown at, as far as the page allows.
    let k = if old.w > 0.0 && old_w.is_finite() { (old_w / old.w).clamp(0.01, 1.0) } else { 1.0 };
    let (w, h) = fitted(s, (graphic.w, graphic.h), Some(graphic.w * k));
    let out = json!({"width": w, "height": h, "type": kind_of(&src)});
    let para = s.doc.para_mut(pos.story, &pos.path)?;
    if let Some(InlineObject::Graphic { w: ow, h: oh, graphic: g, .. }) = para.object_at_mut(pos.off) {
        *ow = w;
        *oh = h;
        *g = Arc::new(graphic);
    }
    para.touch();
    Ok(out)
}

pub mod packs;
#[cfg(test)]
mod tests;
