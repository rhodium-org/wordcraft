//! Code blocks: one paragraph per line in the Code style, each with the block's language; syntax
//! colours drawn at layout and never saved.

use serde_json::{Value, json};
use wordcraft_doc::code::{CODE_STYLE, Token};
use wordcraft_doc::props::TextColor;
use wordcraft_doc::{Document, Pos};

use crate::Session;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Three lines of Rust, the second indented by a tab.
const RUST: &str = "fn main() {\n\tlet n = 42; // the answer\n}";

/// Each body paragraph: its text, style and language.
fn lines(d: &Document) -> Vec<(String, Option<String>, Option<String>)> {
    d.body.iter().filter_map(|b| b.as_para()).map(|p| (p.text.clone(), p.props.style.clone(), p.props.code_language.clone())).collect()
}

fn code_line(text: &str, lang: &str) -> (String, Option<String>, Option<String>) {
    (text.into(), Some(CODE_STYLE.into()), Some(lang.into()))
}

fn rust_block() -> Vec<(String, Option<String>, Option<String>)> {
    vec![code_line("fn main() {", "rust"), code_line("\tlet n = 42; // the answer", "rust"), code_line("}", "rust")]
}

fn with_block() -> Session {
    let mut s = Session::new(Document::new());
    run(&mut s, "insert.codeBlock", json!({"language": "rust", "text": RUST}));
    s
}

#[test]
fn a_code_block_is_a_paragraph_per_line_with_its_language_and_the_tab_kept() {
    let s = with_block();
    assert_eq!(lines(&s.doc), rust_block());
    let style = s.doc.styles.get(CODE_STYLE).expect("the Code style comes with the block");
    assert!(style.chr.font.as_deref().is_some_and(|f| f.contains("Courier")), "monospace");
    assert_eq!(style.para.space_after, Some(0.0));
    assert!(style.para.shading.is_some(), "shaded");
    assert_eq!(style.next, None, "Enter keeps the code style");
    assert_eq!(s.sel.focus, Pos::body(2, 1), "the caret ends at the end of the last line");
    // One undo step takes it all back.
    let mut s = s;
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(lines(&s.doc), vec![(String::new(), None, None)]);
}

#[test]
fn a_block_goes_in_a_paragraph_of_its_own_splitting_text_at_the_caret() {
    let mut s = Session::new(Document::from_text("before after"));
    run(&mut s, "caret.set", json!({"pos": {"story": "body", "path": [0], "off": 7}}));
    run(&mut s, "insert.codeBlock", json!({"language": "py", "text": "x = 1"}));
    assert_eq!(lines(&s.doc), vec![("before ".into(), None, None), code_line("x = 1", "python"), ("after".into(), None, None)]);
}

#[test]
fn a_bad_language_is_refused_and_none_is_plain() {
    let mut s = Session::new(Document::new());
    assert!(s.run("insert.codeBlock", &json!({"language": "<script>", "text": "x"})).is_err());
    assert!(s.run("insert.codeBlock", &json!({"language": "x".repeat(200)})).is_err());
    run(&mut s, "insert.codeBlock", json!({"text": "plain"}));
    assert_eq!(lines(&s.doc), vec![(String::from("plain"), Some(CODE_STYLE.into()), None)]);
}

#[test]
fn the_language_of_the_whole_block_changes_from_any_line() {
    let mut s = Session::new(Document::from_text("intro"));
    run(&mut s, "caret.set", json!({"pos": {"story": "body", "path": [0], "off": 5}}));
    run(&mut s, "text.newParagraph", json!({}));
    run(&mut s, "insert.codeBlock", json!({"language": "rust", "text": RUST}));
    run(&mut s, "caret.set", json!({"pos": {"story": "body", "path": [2], "off": 0}}));
    let out = run(&mut s, "code.language", json!({"language": "python"}));
    assert_eq!(out["lines"], 3);
    let langs: Vec<Option<String>> = lines(&s.doc).into_iter().map(|l| l.2).collect();
    assert_eq!(langs, [None, Some("python".into()), Some("python".into()), Some("python".into())]);
    run(&mut s, "code.language", json!({"language": null}));
    assert!(lines(&s.doc).iter().all(|l| l.2.is_none()));
    // Outside a block it is refused.
    run(&mut s, "caret.set", json!({"pos": {"story": "body", "path": [0], "off": 0}}));
    assert!(s.run("code.language", &json!({"language": "rust"})).is_err());
    assert_eq!(run(&mut s, "code.languages", json!({}))["inCode"], false);
}

#[test]
fn enter_on_the_empty_last_line_leaves_the_block() {
    let mut s = with_block();
    run(&mut s, "text.newParagraph", json!({}));
    assert_eq!(lines(&s.doc).len(), 4);
    assert_eq!(lines(&s.doc)[3], code_line("", "rust"), "Enter at the end of a line adds a code line");
    run(&mut s, "text.newParagraph", json!({}));
    let mut want = rust_block();
    want.push((String::new(), None, None));
    assert_eq!(lines(&s.doc), want, "Enter on the empty last line: that line is body text again");
    run(&mut s, "text.insert", json!({"text": "Done"}));
    assert_eq!(lines(&s.doc)[3], ("Done".into(), None, None));
}

#[test]
fn an_empty_line_inside_the_block_stays_in_it() {
    let mut s = Session::new(Document::new());
    run(&mut s, "insert.codeBlock", json!({"language": "rust", "text": "a\n\nb"}));
    run(&mut s, "caret.set", json!({"pos": {"story": "body", "path": [1], "off": 0}}));
    run(&mut s, "text.newParagraph", json!({}));
    assert_eq!(lines(&s.doc).iter().filter(|l| l.1.as_deref() == Some(CODE_STYLE)).count(), 4);
}

#[test]
fn code_is_typed_as_it_is() {
    let mut s = Session::new(Document::new());
    run(&mut s, "insert.codeBlock", json!({"language": "python"}));
    for c in "print(\"hi\") -- teh".chars() {
        run(&mut s, "text.insert", json!({"text": c.to_string()}));
    }
    run(&mut s, "text.insert", json!({"text": " "}));
    run(&mut s, "text.tab", json!({}));
    assert_eq!(lines(&s.doc)[0].0, "print(\"hi\") -- teh \t", "no smart quotes, dashes or AutoCorrect; Tab is a tab");
    run(&mut s, "text.newParagraph", json!({}));
    for c in "---".chars() {
        run(&mut s, "text.insert", json!({"text": c.to_string()}));
    }
    run(&mut s, "text.newParagraph", json!({}));
    assert_eq!(lines(&s.doc)[1], code_line("---", "python"), "no border line AutoFormat");
    assert!(s.doc.body.iter().filter_map(|b| b.as_para()).all(|p| p.props.borders.is_none()));
}

/// Every colour the layout gives the body's text.
fn colours(d: &Document) -> Vec<TextColor> {
    let mut c = wordcraft_layout::LayoutCache::new();
    let l = wordcraft_layout::layout(d, &mut c, &wordcraft_layout::LayoutOptions::default());
    let mut out = Vec::new();
    for page in &l.pages {
        for it in &page.items {
            if let wordcraft_layout::Placed::Lines { story: wordcraft_doc::StoryRef::Body, para, .. } = it {
                out.extend(para.styles.iter().map(|s| s.rc.color));
            }
        }
    }
    out
}

#[test]
fn syntax_colours_are_in_the_layout_and_not_in_the_saved_file() {
    let mut s = with_block();
    let drawn = colours(&s.doc);
    for t in [Token::Keyword, Token::Number, Token::Comment] {
        assert!(drawn.contains(&t.text_color()), "{t:?} drawn: {drawn:?}");
    }
    // The document holds no colour, and the file none either.
    assert!(s.doc.body.iter().filter_map(|b| b.as_para()).all(|p| p.runs.iter().all(|r| r.props.color.is_none())));
    let bytes = wordcraft_docx::write(&s.doc).unwrap();
    let xml = docx_part(&bytes, "word/document.xml");
    assert!(!xml.contains("w:color"), "no colour saved: {xml}");
    // A block without a language is plain.
    run(&mut s, "code.language", json!({"language": null}));
    let drawn = colours(&s.doc);
    assert!(!drawn.contains(&Token::Keyword.text_color()));
}

fn docx_part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).unwrap();
    let mut out = String::new();
    std::io::Read::read_to_string(&mut f, &mut out).unwrap();
    out
}

#[test]
fn a_block_goes_through_docx_as_one_block_with_its_language() {
    let s = with_block();
    let bytes = wordcraft_docx::write(&s.doc).unwrap();
    let styles = docx_part(&bytes, "word/styles.xml");
    assert!(styles.contains("w:val=\"Code (rust)\""), "the language is kept in a style of its own: {styles}");
    let doc = docx_part(&bytes, "word/document.xml");
    assert!(doc.contains("\t") || doc.contains("<w:tab/>"), "the tab is kept");
    let back = wordcraft_docx::read(&bytes).unwrap();
    assert_eq!(lines(&back), rust_block());
    assert!(back.styles.styles.iter().all(|st| !st.name.starts_with("Code (")), "the language styles fold back into Code");
    // And again: saved twice, still one block.
    let again = wordcraft_docx::read(&wordcraft_docx::write(&back).unwrap()).unwrap();
    assert_eq!(lines(&again), rust_block());
    // Two blocks in two languages each keep theirs.
    let mut s = with_block();
    run(&mut s, "text.newParagraph", json!({}));
    run(&mut s, "text.newParagraph", json!({}));
    run(&mut s, "insert.codeBlock", json!({"language": "sql", "text": "SELECT 1;"}));
    let back = wordcraft_docx::read(&wordcraft_docx::write(&s.doc).unwrap()).unwrap();
    // The empty paragraph Enter left became the SQL block's first line.
    let mut want = rust_block();
    want.push(code_line("SELECT 1;", "sql"));
    assert_eq!(lines(&back), want);
}

#[test]
fn a_block_goes_through_markdown_as_a_fenced_block_with_its_language() {
    let s = with_block();
    let md = wordcraft_formats::export("md", &s.doc).unwrap().unwrap();
    let md = String::from_utf8(md).unwrap();
    assert!(md.contains("```rust\nfn main() {\n\tlet n = 42; // the answer\n}\n```"), "{md}");
    let back = wordcraft_formats::import("md", md.as_bytes()).unwrap().unwrap();
    assert_eq!(lines(&back).into_iter().filter(|l| l.1.is_some()).collect::<Vec<_>>(), rust_block());
    let typed = wordcraft_formats::import("md", b"```py title\nprint(1)\n```\n").unwrap().unwrap();
    assert_eq!(lines(&typed)[0], code_line("print(1)", "python"));
}
