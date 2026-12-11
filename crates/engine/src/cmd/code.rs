//! Code blocks ([`wordcraft_doc::code`]): one paragraph per line in the `Code` style, each with
//! the block's language. Inserting one, changing its language, and what typing does inside it.

use serde_json::{Value, json};
use wordcraft_doc::code::{self, CODE_STYLE, LANGUAGES};
use wordcraft_doc::props::{CharProps, ParaProps};
use wordcraft_doc::{Path, Pos, RevisionKind};

use super::text::MAX_TYPED_PARAGRAPHS;
use super::{delete_selection, new_revision, sel_result};
use crate::{CmdError, CmdResult, CommandSpec, Selection, Session};

/// The code-block commands.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("insert.codeBlock", "Code Block", "Insert › Text", insert_block).params(
            r#"{"language"?: "rust|python|json|sql|bash|typescript|javascript|…" (any short id; one without colours is plain monospace), "text"?: string (lines split on \n; leading spaces and tabs kept)}"#,
        ),
        CommandSpec::new("code.language", "Code Language", "Insert › Text › Code Block", set_language)
            .params(r#"{"language": string | null (none: plain monospace)}"#)
            .when(|s| (!in_code(s)).then_some("the selection is not in a code block")),
        CommandSpec::new("code.languages", "Code Languages", "Insert › Text › Code Block", languages).pure(),
    ]
}

/// Is the caret in a code line?
pub fn in_code(s: &Session) -> bool {
    s.doc.para_at(&s.sel.focus).is_some_and(|p| code::is_code(&s.doc.styles, &p.props))
}

fn language_param(v: &Value) -> Result<Option<String>, CmdError> {
    match v.get("language") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(l)) => code::parse_language(l).map_err(CmdError::Params),
        Some(_) => Err(CmdError::Params("`language` is a string or null".into())),
    }
}

/// `insert.codeBlock`: the lines of `text` as a code block at the caret, in a paragraph of its own
/// (a paragraph with text around the caret is split). The caret ends at the end of the last line.
fn insert_block(s: &mut Session, v: &Value) -> CmdResult {
    let language = language_param(v)?;
    let text = match v.get("text") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(t)) => t.replace("\r\n", "\n").replace('\r', "\n"),
        Some(_) => return Err(CmdError::Params("`text` is a string".into())),
    };
    let lines: Vec<String> = text.split('\n').map(|l| l.chars().filter(|c| *c != wordcraft_doc::para::OBJ).collect()).collect();
    if lines.len() > MAX_TYPED_PARAGRAPHS {
        return Err(CmdError::Params(format!("insert.codeBlock: `text` has {} lines; at most {MAX_TYPED_PARAGRAPHS}", lines.len())));
    }
    super::controls::prepare_edit(s)?;
    let mut at = delete_selection(s)?;
    // An empty paragraph of its own for the first line.
    let has_text = |s: &Session, at: &Pos| s.doc.para_at(at).is_some_and(|p| !p.is_empty());
    if has_text(s, &at) {
        if at.off > 0 {
            at = s.doc.split_paragraph(&at)?;
        }
        if has_text(s, &at) {
            s.doc.split_paragraph(&at)?;
        }
    }
    let ins = if s.doc.settings.track_changes { Some(new_revision(s, RevisionKind::Insert)) } else { None };
    let props = CharProps { ins, ..Default::default() };
    code::ensure_code_style(&mut s.doc.styles);
    {
        let p = s.doc.para_mut(at.story, &at.path)?;
        p.props = ParaProps { style: Some(CODE_STYLE.into()), code_language: language.clone(), ..ParaProps::default() };
        p.runs.clear();
        p.text.clear();
        p.objects.clear();
        p.mark = props.clone();
        p.touch();
    }
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            at = s.doc.split_paragraph(&at)?;
        }
        if !line.is_empty() {
            at = s.doc.insert_text(&at, line, &props)?;
        }
    }
    s.sel = Selection::caret(at);
    s.goal_x = None;
    sel_result(s)
}

/// The paths of the code lines of the block holding the paragraph at `at`, first to last.
pub fn block_paths(s: &Session, at: &Pos) -> Vec<Path> {
    let is_code = |path: &Path| s.doc.para(at.story, path).is_some_and(|p| code::is_code(&s.doc.styles, &p.props));
    if !is_code(&at.path) {
        return Vec::new();
    }
    let sibling = |path: &Path, i: u32| {
        let mut v = path.0.clone();
        if let Some(last) = v.last_mut() {
            *last = i;
        }
        Path(v)
    };
    let here = at.path.0.last().copied().unwrap_or(0);
    let mut first = here;
    while first > 0 && is_code(&sibling(&at.path, first - 1)) {
        first -= 1;
    }
    let mut last = here;
    while last < u32::MAX && is_code(&sibling(&at.path, last + 1)) {
        last += 1;
    }
    (first..=last).map(|i| sibling(&at.path, i)).collect()
}

/// `code.language`: the language of every line of the block the caret is in.
fn set_language(s: &mut Session, v: &Value) -> CmdResult {
    if v.get("language").is_none() {
        return Err(CmdError::Params("`language` (string or null) is required".into()));
    }
    let language = language_param(v)?;
    let at = s.sel.focus.clone();
    let paths = block_paths(s, &at);
    if paths.is_empty() {
        return Err(CmdError::Disabled("code.language: the selection is not in a code block".into()));
    }
    super::controls::prepare_edit(s)?;
    for path in &paths {
        let p = s.doc.para_mut(at.story, path)?;
        if p.props.code_language != language {
            p.props.code_language = language.clone();
            p.touch();
        }
    }
    Ok(json!({"language": language, "lines": paths.len()}))
}

/// `code.languages`: the languages drawn in colours, and the language of the block the caret is
/// in (`inCode`, `current`).
fn languages(s: &mut Session, _: &Value) -> CmdResult {
    let current = s.doc.para_at(&s.sel.focus).filter(|p| code::is_code(&s.doc.styles, &p.props)).and_then(|p| p.props.code_language.clone());
    let list: Vec<Value> = LANGUAGES.iter().map(|(id, label)| json!({"id": id, "label": label})).collect();
    Ok(json!({"languages": list, "inCode": in_code(s), "current": current}))
}

/// Enter on the empty last line of a code block: the line leaves the block and becomes body
/// text, as an empty list item leaves its list. Returns whether it did.
pub(crate) fn leave_block(s: &mut Session, at: &Pos) -> Result<bool, CmdError> {
    let Some(p) = s.doc.para_at(at) else { return Ok(false) };
    if !p.is_empty() || !code::is_code(&s.doc.styles, &p.props) {
        return Ok(false);
    }
    let last = block_paths(s, at).last().is_none_or(|l| *l == at.path);
    if !last {
        return Ok(false);
    }
    let p = s.doc.para_mut(at.story, &at.path)?;
    p.props.style = None;
    p.props.code_language = None;
    p.mark = CharProps { ins: p.mark.ins, del: p.mark.del, ..CharProps::default() };
    p.touch();
    Ok(true)
}

/// The label of a language drawn in colours (`rust` → `Rust`).
pub fn label(id: &str) -> Option<&'static str> {
    LANGUAGES.iter().find(|(l, _)| *l == id).map(|(_, label)| *label)
}
