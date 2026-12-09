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
use wordcraft_doc::StoryRef;
use wordcraft_doc::graphic::{Graphic, GraphicKind};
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
        "string (Mermaid: `flowchart`/`graph` or `sequenceDiagram`; another kind is kept and shown as unsupported)"
    };
}
const SOURCE: &str = source_doc!();

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("insert.diagram", "Diagram", "Insert › Illustrations", insert)
            .params(concat!(r#"{"source"?: "#, source_doc!(), r#" (default: a sample flowchart), "width"?: pt} → {width, height, type} (refused with the line that can't be read)"#)),
        CommandSpec::new("diagram.list", "Diagrams", "Diagram › Source", list)
            .params(r#"{} → [{index, source, type, error: {line, message} | null}] (the body's diagrams, in reading order)"#)
            .pure(),
        CommandSpec::new("diagram.source", "Diagram Source", "Diagram › Source", source)
            .params(r#"{"index"?: n (the body's n-th diagram, 0 first, which is then selected; default: the selected one)} → {source, type: "flowchart"|"sequence"|"unsupported", error: {line, message} | null}"#),
        CommandSpec::new("diagram.setSource", "Change Diagram Source", "Diagram › Source", set_source)
            .params(concat!(r#"{"source": "#, source_doc!(), r#", "index"?: n (the body's n-th diagram, 0 first; default: the selected one)} → {width, height, type} (refused with the line that can't be read; the diagram stays as it was)"#)),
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
            let i = p::u64(v, "index")
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| CmdError::Params("`index`: the body's n-th diagram, 0 first".into()))?;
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

/// The graphic for `source`, at the size it was laid out for, whatever the source holds: an
/// error or an unsupported kind is drawn as a box saying so. For sources read from files.
pub fn diagram_graphic(source: &str) -> Graphic {
    let spec = MermaidSpec::new(source);
    let d = mermaid::items(&spec.source);
    Graphic { kind: GraphicKind::Diagram, items: d.items, w: d.w, h: d.h, source: None, chart: None, smart_art: None, mermaid: Some(Arc::new(spec)) }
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
    Ok(out)
}

fn source(s: &mut Session, v: &Value) -> CmdResult {
    pick(s, v)?;
    let spec = selected_diagram(s).ok_or_else(|| CmdError::Disabled("select a diagram first".into()))?;
    Ok(describe(&spec))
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

#[cfg(test)]
mod tests;
