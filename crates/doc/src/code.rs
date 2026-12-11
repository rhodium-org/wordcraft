//! Code blocks: consecutive paragraphs, one per line, in the [`CODE_STYLE`] paragraph style, each
//! carrying the block's language ([`crate::ParaProps::code_language`]).
//!
//! One paragraph per line keeps a change to one line to that line: two people editing different
//! lines of the same block never touch the same paragraph.
//!
//! Syntax colours are never part of the document: the layout asks [`spans`] for the tokens of a
//! line and draws them in [`Token::color`]. A saved file holds plain monospace text.
//!
//! In a `.docx` file the language is kept as a paragraph style of its own per language, named
//! `Code (rust)` and based on `Code` ([`to_language_styles`], [`from_language_styles`]). Word keeps
//! the styles a document uses, names and all, when it saves the file again.

use std::ops::Range;
use std::sync::Arc;

use crate::props::{CharProps, LineSpacing, ParaProps, Rgb, TextColor};
use crate::styles::{Style, StyleKind, StyleSheet};
use crate::{Block, Blocks, Document, Paragraph};

/// Style id (and name) of code-block paragraphs.
pub const CODE_STYLE: &str = "Code";
/// Font of code blocks. Word documents name it; WordCraft draws it with an installed monospace
/// font or a metric-compatible open one.
pub const MONO_FONT: &str = "Courier New";
/// The shading behind code lines.
pub const CODE_SHADING: Rgb = Rgb(0xF3, 0xF4, 0xF6);
/// Longest language id kept.
pub const MAX_LANGUAGE_LEN: usize = 32;

/// The languages drawn in syntax colours, as `(id, label)`. Any other valid id is kept and drawn
/// as plain monospace.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("bash", "Bash"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("python", "Python"),
    ("rust", "Rust"),
    ("sql", "SQL"),
    ("typescript", "TypeScript"),
];

/// The built-in code paragraph style: monospace, shaded, no space between lines, not proofed.
/// Enter keeps it (no `next`), so a block grows line by line.
pub fn code_style() -> Style {
    Style {
        id: CODE_STYLE.into(),
        name: CODE_STYLE.into(),
        kind: StyleKind::Paragraph,
        based_on: Some("Normal".into()),
        para: ParaProps {
            space_after: Some(0.0),
            space_before: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.0)),
            contextual_spacing: Some(true),
            shading: Some(CODE_SHADING),
            ..Default::default()
        },
        chr: CharProps { font: Some(MONO_FONT.into()), size: Some(10.0), no_proof: Some(true), ..Default::default() },
        quick: false,
        ..Default::default()
    }
}

/// Add the [`code_style`] to `styles` unless a style of that id is there.
pub fn ensure_code_style(styles: &mut Arc<StyleSheet>) {
    if styles.get(CODE_STYLE).is_none() {
        Arc::make_mut(styles).upsert(code_style());
    }
}

/// Is a paragraph with these properties a code line (its style is, or is based on, [`CODE_STYLE`])?
pub fn is_code(styles: &StyleSheet, props: &ParaProps) -> bool {
    props.style.as_deref().is_some_and(|s| styles.chain(s).iter().any(|st| st.id == CODE_STYLE))
}

/// The language a code line is drawn in: its own, when it is a code line and the id is valid.
pub fn language_of<'a>(styles: &StyleSheet, props: &'a ParaProps) -> Option<&'a str> {
    props.code_language.as_deref().filter(|l| valid_language(l)).filter(|_| is_code(styles, props))
}

fn valid_language(l: &str) -> bool {
    !l.is_empty() && l.len() <= MAX_LANGUAGE_LEN && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+#._-".contains(&b))
}

/// A language id as given (a command, a Markdown info string, a style name): trimmed and lower
/// case, common short names spelled out (`rs` → `rust`). `Ok(None)` for none (empty or `none`);
/// an error for anything that is not a short id of letters, digits and `+#._-`.
pub fn parse_language(s: &str) -> Result<Option<String>, String> {
    let l = s.trim().to_ascii_lowercase();
    if l.is_empty() || l == "none" {
        return Ok(None);
    }
    let l = match l.as_str() {
        "rs" => "rust",
        "py" | "python3" => "python",
        "sh" | "shell" | "zsh" | "console" => "bash",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "node" => "javascript",
        "postgresql" | "postgres" | "mysql" | "sqlite" => "sql",
        other => other,
    };
    if valid_language(l) {
        Ok(Some(l.to_string()))
    } else {
        Err(format!("`{}` is not a language id (letters, digits and +#._-, at most {MAX_LANGUAGE_LEN})", s.trim()))
    }
}

/// [`parse_language`] for input that may hold anything (a file, another person's block): an
/// unusable id is no language.
pub fn language_or_none(s: &str) -> Option<String> {
    parse_language(s).ok().flatten()
}

/// What a piece of a code line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Str,
    Comment,
    Number,
}

impl Token {
    /// Its colour on the page.
    pub fn color(self) -> Rgb {
        match self {
            Token::Keyword => Rgb(0x00, 0x33, 0xB3),
            Token::Str => Rgb(0x06, 0x7D, 0x17),
            Token::Comment => Rgb(0x6A, 0x73, 0x7D),
            Token::Number => Rgb(0xB5, 0x52, 0x0A),
        }
    }
    /// [`Token::color`] as character formatting.
    pub fn text_color(self) -> TextColor {
        TextColor::Rgb(self.color())
    }
}

struct Lang {
    keywords: &'static [&'static str],
    line_comment: &'static [&'static str],
    block_comment: bool,
    quotes: &'static [u8],
}

const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let",
    "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe",
    "use", "where", "while",
];
const PYTHON_KW: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];
const TS_KW: &[&str] = &[
    "abstract",
    "any",
    "as",
    "async",
    "await",
    "boolean",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "number",
    "of",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "static",
    "string",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];
const SQL_KW: &[&str] = &[
    "add",
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "create",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "false",
    "from",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "select",
    "set",
    "table",
    "then",
    "true",
    "union",
    "update",
    "values",
    "when",
    "where",
    "with",
];
const BASH_KW: &[&str] = &[
    "case", "do", "done", "echo", "elif", "else", "esac", "exit", "export", "fi", "for", "function", "if", "in", "local", "read", "return", "set",
    "then", "until", "while",
];
const JSON_KW: &[&str] = &["false", "null", "true"];

fn lang(id: &str) -> Option<Lang> {
    Some(match id {
        "rust" => Lang { keywords: RUST_KW, line_comment: &["//"], block_comment: true, quotes: b"\"" },
        "python" => Lang { keywords: PYTHON_KW, line_comment: &["#"], block_comment: false, quotes: b"\"'" },
        "typescript" | "javascript" => Lang { keywords: TS_KW, line_comment: &["//"], block_comment: true, quotes: b"\"'`" },
        "sql" => Lang { keywords: SQL_KW, line_comment: &["--"], block_comment: true, quotes: b"'\"" },
        "bash" => Lang { keywords: BASH_KW, line_comment: &["#"], block_comment: false, quotes: b"\"'" },
        "json" => Lang { keywords: JSON_KW, line_comment: &[], block_comment: false, quotes: b"\"" },
        _ => return None,
    })
}

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// The coloured pieces of one code line in `language`, in order, apart and at character
/// boundaries; none for a language without colours. Each line is read on its own: a comment or
/// string opened on one line and closed on a later one is coloured on its first line only.
pub fn spans(language: &str, line: &str) -> Vec<(Range<usize>, Token)> {
    let Some(l) = lang(language) else { return Vec::new() };
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let rest = bytes.get(i..).unwrap_or_default();
        if l.line_comment.iter().any(|c| rest.starts_with(c.as_bytes())) {
            // `#` in bash is a comment only at a word's start (`$#`, `a#b` are not).
            let word_start = i == 0 || bytes.get(i - 1).is_some_and(|p| p.is_ascii_whitespace() || b";(|&".contains(p));
            if b != b'#' || word_start {
                out.push((i..bytes.len(), Token::Comment));
                break;
            }
        }
        if l.block_comment && rest.starts_with(b"/*") {
            let end = find(bytes, i + 2, b"*/").map_or(bytes.len(), |e| e + 2);
            out.push((i..end, Token::Comment));
            i = end;
            continue;
        }
        if l.quotes.contains(&b) {
            let end = string_end(bytes, i, b);
            out.push((i..end, Token::Str));
            i = end;
            continue;
        }
        if language == "rust" && b == b'\'' {
            // A char literal ('a', '\n'); a lifetime ('a) is left plain.
            if let Some(end) = rust_char_end(bytes, i) {
                out.push((i..end, Token::Str));
                i = end;
                continue;
            }
        }
        let after_ident = i > 0 && bytes.get(i - 1).is_some_and(|p| ident_byte(*p));
        if b.is_ascii_digit() && !after_ident {
            let mut end = i + 1;
            while bytes.get(end).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.') {
                end += 1;
            }
            out.push((i..end, Token::Number));
            i = end;
            continue;
        }
        if ident_byte(b) && !b.is_ascii_digit() {
            let mut end = i + 1;
            while bytes.get(end).is_some_and(|c| ident_byte(*c)) {
                end += 1;
            }
            if let Some(word) = line.get(i..end) {
                let kw = if language == "sql" { l.keywords.iter().any(|k| k.eq_ignore_ascii_case(word)) } else { l.keywords.contains(&word) };
                if kw {
                    out.push((i..end, Token::Keyword));
                }
            }
            i = end;
            continue;
        }
        i += if b < 0x80 { 1 } else { line.get(i..).and_then(|s| s.chars().next()).map_or(1, char::len_utf8) };
    }
    out
}

fn find(bytes: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    bytes.get(from..)?.windows(pat.len()).position(|w| w == pat).map(|p| p + from)
}

/// The end of a string opened by `q` at `start`: after its closing quote, or the line's end.
fn string_end(bytes: &[u8], start: usize, q: u8) -> usize {
    let mut i = start + 1;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i += 2;
            continue;
        }
        if b == q {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn rust_char_end(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start + 1)?;
    if first == b'\\' {
        let close = bytes.get(start + 3..)?.iter().take(10).position(|b| *b == b'\'')?;
        return Some(start + 3 + close + 1);
    }
    // One character, of up to four bytes, then the closing quote.
    let len = match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    };
    (bytes.get(start + 1 + len) == Some(&b'\'')).then_some(start + 2 + len)
}

/// The name of the `.docx` style that keeps `language`.
pub fn language_style_name(language: &str) -> String {
    format!("{CODE_STYLE} ({language})")
}

/// The language a `.docx` style name keeps (`Code (rust)` → `rust`).
pub fn language_of_style_name(name: &str) -> Option<String> {
    let inner = name.strip_prefix(CODE_STYLE)?.trim_start().strip_prefix('(')?.strip_suffix(')')?;
    language_or_none(inner)
}

fn stories_mut(doc: &mut Document) -> Vec<&mut Blocks> {
    let mut stories: Vec<&mut Blocks> = vec![&mut doc.body];
    stories.extend(doc.parts.values_mut().map(|p| &mut p.blocks));
    stories
}

/// Change the paragraphs `wants` picks in every story, copying only the blocks that hold one.
fn change_paras(doc: &mut Document, wants: &dyn Fn(&Paragraph) -> bool, f: &mut dyn FnMut(&mut Paragraph)) {
    for blocks in stories_mut(doc) {
        for b in blocks.iter_mut() {
            let mut any = false;
            crate::edit::each_para(b, 0, &mut |p| any |= wants(p));
            if any {
                crate::edit::each_para_mut(Arc::make_mut(b), 0, &mut |p| {
                    if wants(p) {
                        f(p);
                        p.touch();
                    }
                });
            }
        }
    }
}

fn each_para(doc: &Document, f: &mut dyn FnMut(&Paragraph)) {
    for blocks in std::iter::once(&doc.body).chain(doc.parts.values().map(|p| &p.blocks)) {
        for b in blocks.iter() {
            crate::edit::each_para(b, 0, f);
        }
    }
}

/// For writing a `.docx`: each code line in [`CODE_STYLE`] with a language goes into a style of
/// its own for that language ([`language_style_name`], based on `Code`), which keeps the language
/// in the file; the field itself is cleared. Returns whether anything changed (a document without
/// languages is left alone, so the caller need not copy it).
pub fn to_language_styles(doc: &mut Document) -> bool {
    let tagged = |p: &Paragraph| p.props.style.as_deref() == Some(CODE_STYLE) && p.props.code_language.as_deref().is_some_and(valid_language);
    let mut languages: Vec<String> = Vec::new();
    each_para(doc, &mut |p| {
        if let Some(l) = p.props.code_language.as_ref().filter(|_| tagged(p))
            && !languages.contains(l)
        {
            languages.push(l.clone());
        }
    });
    if languages.is_empty() {
        return false;
    }
    let mut ids: Vec<(String, String)> = Vec::new();
    let sheet = Arc::make_mut(&mut doc.styles);
    for l in &languages {
        let name = language_style_name(l);
        let id = match sheet.styles.iter().find(|s| s.name == name && s.kind == StyleKind::Paragraph) {
            Some(s) => s.id.clone(),
            None => {
                let id = sheet.new_id(&format!("{CODE_STYLE} {}", l.replace('+', "plus").replace('#', "sharp")));
                sheet.upsert(Style {
                    id: id.clone(),
                    name,
                    kind: StyleKind::Paragraph,
                    based_on: Some(CODE_STYLE.into()),
                    next: Some(id.clone()),
                    quick: false,
                    ..Default::default()
                });
                id
            }
        };
        ids.push((l.clone(), id));
    }
    change_paras(doc, &tagged, &mut |p| {
        let id = p.props.code_language.take().and_then(|l| ids.iter().find(|(x, _)| *x == l).map(|(_, id)| id.clone()));
        p.props.style = id.or(p.props.style.take());
    });
    true
}

/// After reading a `.docx`: the paragraphs in a style that keeps a language
/// ([`language_of_style_name`], based on `Code`) become code lines in [`CODE_STYLE`] with that
/// language, and those styles go (writing makes them again).
pub fn from_language_styles(doc: &mut Document) {
    if doc.styles.get(CODE_STYLE).is_none() {
        return;
    }
    let map: Vec<(String, String)> = doc
        .styles
        .styles
        .iter()
        .filter(|s| s.kind == StyleKind::Paragraph && s.id != CODE_STYLE)
        .filter_map(|s| language_of_style_name(&s.name).map(|l| (s.id.clone(), l)))
        .filter(|(id, _)| doc.styles.chain(id).iter().any(|st| st.id == CODE_STYLE))
        .collect();
    if map.is_empty() {
        return;
    }
    let lang_of = |p: &Paragraph| p.props.style.as_deref().and_then(|s| map.iter().find(|(id, _)| id == s)).map(|(_, l)| l.clone());
    change_paras(doc, &|p| lang_of(p).is_some(), &mut |p| {
        p.props.code_language = lang_of(p);
        p.props.style = Some(CODE_STYLE.into());
    });
    let sheet = Arc::make_mut(&mut doc.styles);
    for (id, _) in &map {
        sheet.remove(id);
    }
}

/// The paragraphs of a code block, one per line, each in [`CODE_STYLE`] with `language`. Leading
/// spaces and tabs stay as they are. `\r\n` and `\r` end lines too.
pub fn block_paragraphs(text: &str, language: Option<&str>) -> Vec<Paragraph> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n')
        .map(|line| {
            let mut p = Paragraph::with_text(line, CharProps::default());
            p.props.style = Some(CODE_STYLE.into());
            p.props.code_language = language.map(str::to_string);
            p
        })
        .collect()
}

/// `block_paragraphs` as body blocks.
pub fn block(text: &str, language: Option<&str>) -> Vec<Block> {
    block_paragraphs(text, language).into_iter().map(Block::Para).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(lang: &str, line: &str) -> Vec<(&'static str, Token)> {
        // Leak for a compact expectation: the pieces as text.
        spans(lang, line).into_iter().map(|(r, t)| (&*Box::leak(line.get(r).unwrap_or("").to_string().into_boxed_str()), t)).collect()
    }

    #[test]
    fn rust_keywords_strings_comments_and_numbers() {
        assert_eq!(
            tokens("rust", "\tlet s = \"a\\\"b\"; let c = 'x'; // 42"),
            [("let", Token::Keyword), ("\"a\\\"b\"", Token::Str), ("let", Token::Keyword), ("'x'", Token::Str), ("// 42", Token::Comment)]
        );
        assert_eq!(tokens("rust", "fn f<'a>(x: u8) -> u8 { x2 + 0xFF }"), [("fn", Token::Keyword), ("0xFF", Token::Number)]);
        assert_eq!(tokens("rust", "/* c */ 1.5"), [("/* c */", Token::Comment), ("1.5", Token::Number)]);
    }

    #[test]
    fn other_languages() {
        assert_eq!(
            tokens("python", "def f(): return 'x'  # c"),
            [("def", Token::Keyword), ("return", Token::Keyword), ("'x'", Token::Str), ("# c", Token::Comment)]
        );
        assert_eq!(tokens("sql", "select * FROM t -- c"), [("select", Token::Keyword), ("FROM", Token::Keyword), ("-- c", Token::Comment)]);
        assert_eq!(
            tokens("json", "{\"a\": [1, true, null]}"),
            [("\"a\"", Token::Str), ("1", Token::Number), ("true", Token::Keyword), ("null", Token::Keyword)]
        );
        assert_eq!(tokens("bash", "echo $# a#b # c"), [("echo", Token::Keyword), ("# c", Token::Comment)]);
        assert_eq!(tokens("typescript", "const x = `t`;"), [("const", Token::Keyword), ("`t`", Token::Str)]);
        assert!(spans("go", "func main() {}").is_empty(), "a language without colours is plain");
    }

    #[test]
    fn hostile_lines_never_panic_and_cut_at_character_boundaries() {
        for lang in LANGUAGES.iter().map(|(id, _)| *id) {
            for line in ["'", "\"", "\\", "/*", "'\\", "é'é'", "'é", "日本'語'", "\u{FFFC}1x", "#", "--", "0", "'\\u{1F600}'", "a\"\\"] {
                for (r, _) in spans(lang, line) {
                    assert!(line.get(r.clone()).is_some(), "{lang} {line:?} {r:?}");
                    assert!(r.start < r.end && r.end <= line.len());
                }
            }
        }
    }

    #[test]
    fn language_ids() {
        assert_eq!(parse_language(" RS "), Ok(Some("rust".into())));
        assert_eq!(parse_language("c++"), Ok(Some("c++".into())));
        assert_eq!(parse_language(""), Ok(None));
        assert_eq!(parse_language("none"), Ok(None));
        assert!(parse_language("a b").is_err());
        assert!(parse_language(&"x".repeat(MAX_LANGUAGE_LEN + 1)).is_err());
        assert_eq!(language_of_style_name("Code (rust)"), Some("rust".into()));
        assert_eq!(language_of_style_name("Code (a b)"), None);
        assert_eq!(language_of_style_name("Codex (rust)"), None);
    }

    #[test]
    fn language_styles_go_and_come_back() {
        let mut d = Document::new();
        ensure_code_style(&mut d.styles);
        d.body = block("a\n\tb", Some("c++")).into_iter().map(Arc::new).collect();
        let mut file = d.clone();
        assert!(to_language_styles(&mut file));
        let st = file.styles.find("Code (c++)").cloned().unwrap_or_default();
        assert_eq!(st.based_on.as_deref(), Some(CODE_STYLE));
        assert!(
            file.body.iter().filter_map(|b| b.as_para()).all(|p| p.props.style.as_deref() == Some(st.id.as_str()) && p.props.code_language.is_none())
        );
        from_language_styles(&mut file);
        let got: Vec<_> =
            file.body.iter().filter_map(|b| b.as_para()).map(|p| (p.text.clone(), p.props.style.clone(), p.props.code_language.clone())).collect();
        let s = Some(CODE_STYLE.to_string());
        assert_eq!(got, [("a".into(), s.clone(), Some("c++".into())), ("\tb".into(), s, Some("c++".into()))]);
        assert!(file.styles.find("Code (c++)").is_none());
        let mut plain = Document::new();
        assert!(!to_language_styles(&mut plain), "nothing to do without languages");
    }
}
