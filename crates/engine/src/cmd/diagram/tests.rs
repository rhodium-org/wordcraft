use serde_json::{Value, json};
use wordcraft_doc::para::InlineObject;

use crate::Session;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The body's diagrams: their source and the object's size.
fn diagrams(s: &Session) -> Vec<(String, f32, f32)> {
    s.doc
        .body
        .iter()
        .filter_map(|b| b.as_para())
        .flat_map(|p| p.objects.iter())
        .filter_map(|o| match o {
            InlineObject::Graphic { w, h, graphic, .. } => graphic.mermaid.as_ref().map(|m| (m.source.clone(), *w, *h)),
            _ => None,
        })
        .collect()
}

/// The diagram at the start of the first paragraph, selected.
fn select_diagram(s: &mut Session) {
    let at = |off| wordcraft_doc::Pos { story: wordcraft_doc::StoryRef::Body, path: wordcraft_doc::Path(vec![0]), off };
    s.sel = crate::Selection { anchor: at(0), focus: at(wordcraft_doc::para::OBJ.len_utf8()) };
}

#[test]
fn a_diagram_goes_in_with_its_source_and_is_drawn_from_it() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "insert.diagram", json!({"source": "flowchart LR\nA[Write] --> B[Read]"}));
    assert_eq!(out["type"], "flowchart");
    let d = diagrams(&s);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].0, "flowchart LR\nA[Write] --> B[Read]");
    assert!(d[0].1 > d[0].2, "left to right is wider than tall");
    // Selected after inserting: its source reads back.
    let src = run(&mut s, "diagram.source", json!({}));
    assert_eq!(src["source"], "flowchart LR\nA[Write] --> B[Read]");
    assert_eq!(src["error"], Value::Null);
    // The sample, when no source is given.
    let mut t = Session::new(wordcraft_doc::Document::new());
    run(&mut t, "insert.diagram", json!({}));
    assert_eq!(diagrams(&t)[0].0, super::SAMPLE);
}

#[test]
fn source_that_cant_be_read_is_refused_with_its_line() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let e = s.run("insert.diagram", &json!({"source": "flowchart TD\nA --> B\nB -->"})).unwrap_err().to_string();
    assert!(e.contains("line 3"), "{e}");
    assert!(diagrams(&s).is_empty());
    run(&mut s, "insert.diagram", json!({"source": "graph TD\nA-->B"}));
    let before = s.doc.clone();
    let e = s.run("diagram.setSource", &json!({"source": "graph TD\nA-->B\nsubgraph x"})).unwrap_err().to_string();
    assert!(e.contains("line 3"), "{e}");
    assert_eq!(s.doc, before, "the diagram stays as it was");
    assert!(s.run("diagram.setSource", &json!({})).is_err());
    assert!(s.run("diagram.setSource", &json!({"source": 7})).is_err());
}

#[test]
fn another_kind_of_diagram_is_kept_and_shown_as_unsupported() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "insert.diagram", json!({"source": "pie\n\"A\": 1"}));
    assert_eq!(out["type"], "unsupported");
    assert_eq!(diagrams(&s)[0].0, "pie\n\"A\": 1");
}

#[test]
fn changing_the_source_is_one_undo_step_and_redraws_it() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": "graph TD\nA-->B"}));
    let tall = diagrams(&s)[0].clone();
    select_diagram(&mut s);
    let out = run(&mut s, "diagram.setSource", json!({"source": "sequenceDiagram\nAlice->>Bob: Hi"}));
    assert_eq!(out["type"], "sequence");
    assert_eq!(diagrams(&s)[0].0, "sequenceDiagram\nAlice->>Bob: Hi");
    assert_ne!(diagrams(&s)[0].1, tall.1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(diagrams(&s)[0], tall);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(diagrams(&s)[0].0, "sequenceDiagram\nAlice->>Bob: Hi");
}

#[test]
fn without_a_diagram_selected_the_diagram_commands_are_off() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "text.insert", json!({"text": "words"}));
    assert!(s.run("diagram.source", &json!({})).is_err());
    assert!(s.run("diagram.setSource", &json!({"source": "graph TD\nA-->B"})).is_err());
    run(&mut s, "insert.smartArt", json!({}));
    assert!(s.run("diagram.source", &json!({})).is_err(), "SmartArt is not a diagram");
}

#[test]
fn a_huge_diagram_is_fitted_to_the_page() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let src = format!("flowchart LR\n{}", (0..60).map(|i| format!("n{i}[A long label for node {i}] --> n{}", i + 1)).collect::<Vec<_>>().join("\n"));
    run(&mut s, "insert.diagram", json!({"source": src}));
    let (_, w, h) = diagrams(&s)[0].clone();
    assert!(w <= 468.5 && h <= 648.5 && w > 0.0 && h > 0.0, "{w} × {h}");
}

#[test]
fn two_sessions_see_the_same_diagram_after_one_changes_its_source() {
    let mut a = Session::new(wordcraft_doc::Document::new());
    let mut b = Session::new(wordcraft_doc::Document::new());
    run(&mut b, "collab.pull", json!({"site": "b"}));
    run(&mut a, "insert.diagram", json!({"source": "graph TD\nA-->B"}));
    let all = run(&mut a, "collab.pull", json!({"site": "a", "all": true}));
    let mut ops = Vec::new();
    let mut after = Value::Null;
    for entry in all["blocks"].as_array().unwrap() {
        ops.push(json!({"op": "insert", "id": entry["id"], "after": after, "block": entry["block"]}));
        after = entry["id"].clone();
    }
    for id in run(&mut b, "collab.pull", json!({}))["order"].as_array().unwrap() {
        ops.push(json!({"op": "delete", "id": id}));
    }
    run(&mut b, "collab.apply", json!({"ops": ops, "doc": all["doc"], "docAll": true}));
    assert_eq!(diagrams(&b), diagrams(&a));
    select_diagram(&mut a);
    run(&mut a, "diagram.setSource", json!({"source": "graph LR\nA-->B-->C"}));
    let out = run(&mut a, "collab.pull", json!({}));
    assert_eq!(out["ops"].as_array().unwrap().len(), 1, "the block that holds it goes, as one");
    run(&mut b, "collab.apply", json!({"ops": out["ops"], "order": out["order"], "doc": out["doc"]}));
    assert_eq!(diagrams(&b), diagrams(&a));
    assert_eq!(b.doc.body, a.doc.body, "drawn the same");
}

#[test]
fn hostile_params_never_panic() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    for v in [
        json!({"source": "x".repeat(70_000)}),
        json!({"source": null, "width": -1e30}),
        json!({"width": f64::MAX}),
        json!({"source": ["a"]}),
        json!({"source": "flowchart TD\n".to_string() + &"A-->".repeat(5000)}),
    ] {
        let _ = s.run("insert.diagram", &v);
    }
}

#[test]
fn an_agent_can_list_read_and_change_diagrams_by_index() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": "graph TD\nA-->B"}));
    run(&mut s, "caret.docEnd", json!({}));
    run(&mut s, "text.newParagraph", json!({}));
    run(&mut s, "insert.diagram", json!({"source": "sequenceDiagram\nA->>B: x"}));
    run(&mut s, "caret.docEnd", json!({}));
    let all = run(&mut s, "diagram.list", json!({}));
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!(all[1]["type"], "sequence");
    assert_eq!(run(&mut s, "diagram.source", json!({"index": 0}))["source"], "graph TD\nA-->B");
    run(&mut s, "diagram.setSource", json!({"index": 1, "source": "graph LR\nX-->Y"}));
    assert_eq!(diagrams(&s)[1].0, "graph LR\nX-->Y");
    assert!(s.run("diagram.source", &json!({"index": 5})).is_err());
    assert!(s.run("diagram.source", &json!({"index": -1})).is_err());
}

#[test]
fn saved_as_word_a_diagram_is_a_picture_with_its_source_and_opens_as_a_diagram_again() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": "flowchart LR\nA[Save] --> B[Open]"}));
    // (RTF keeps the picture but not its description: there it stays a picture.)
    for ext in ["docx", "odt"] {
        let name = format!("a.{ext}");
        let bytes = crate::io::save_bytes(&name, &s.doc).unwrap();
        let back = crate::io::open_bytes(&name, &bytes).unwrap();
        let t = Session::new(back);
        let d = diagrams(&t);
        assert_eq!(d.len(), 1, "{ext}: a diagram again");
        assert_eq!(d[0].0, "flowchart LR\nA[Save] --> B[Open]", "{ext}");
        assert!((d[0].1 - diagrams(&s)[0].1).abs() < 1.0, "{ext}: the same size");
    }
    // In the Word file itself, a picture Word shows.
    let doc = wordcraft_docx::read(&crate::io::save_bytes("a.docx", &s.doc).unwrap()).unwrap();
    let pics: Vec<_> = doc
        .body
        .iter()
        .filter_map(|b| b.as_para())
        .flat_map(|p| p.objects.iter())
        .filter_map(|o| if let InlineObject::Image { media, alt, .. } = o { Some((media.clone(), alt.clone())) } else { None })
        .collect();
    assert_eq!(pics.len(), 1);
    // The description is the alternative text only (none here); the source is in the picture.
    assert_eq!(pics[0].1, "");
    let png = doc.media.get(&pics[0].0).unwrap();
    assert!(png.starts_with(b"\x89PNG"), "a PNG picture");
    assert_eq!(wordcraft_doc::mermaid::source_from_png(png).as_deref(), Some("flowchart LR\nA[Save] --> B[Open]"));
    // PDF draws it as it is.
    assert!(crate::io::save_bytes("a.pdf", &s.doc).unwrap().starts_with(b"%PDF"));
}

#[test]
fn a_diagrams_alternative_text_survives_the_round_trip() {
    let d = wordcraft_doc::mermaid::picture_description("graph TD\nA-->B", "Steps\nof the plan");
    assert_eq!(wordcraft_doc::mermaid::from_picture_description(&d), Some(("graph TD\nA-->B".into(), "Steps of the plan".into())));
    assert_eq!(wordcraft_doc::mermaid::from_picture_description("A picture of a cat"), None);
}

#[test]
fn saving_and_opening_again_and_again_keeps_one_picture_and_a_long_source_whole() {
    let mut src = String::from("flowchart TD\n");
    let mut i = 0;
    while src.len() < wordcraft_doc::mermaid::MAX_SOURCE - 40 {
        src.push_str(&format!("n{i}[Step {i}] --> n{}\n", i + 1));
        i += 1;
    }
    assert!(src.len() > wordcraft_doc::para::MAX_ALT_TEXT / 2);
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": src}));
    for ext in ["docx", "odt"] {
        let mut doc = s.doc.clone();
        for _ in 0..3 {
            let name = format!("a.{ext}");
            doc = crate::io::open_bytes(&name, &crate::io::save_bytes(&name, &doc).unwrap()).unwrap();
        }
        let t = Session::new(doc);
        // (ODF keeps a description without its trailing line break.)
        assert_eq!(diagrams(&t)[0].0.trim_end(), src.trim_end(), "{ext}: the whole source");
        assert!(t.doc.media.is_empty(), "{ext}: no stand-in pictures pile up: {:?}", t.doc.media.keys().collect::<Vec<_>>());
    }
}

#[test]
fn reading_a_diagrams_source_changes_nothing() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": "graph TD\nA-->B"}));
    run(&mut s, "caret.docEnd", json!({}));
    let (sel, steps) = (s.sel.clone(), s.undo_depth());
    run(&mut s, "diagram.source", json!({"index": 0}));
    run(&mut s, "diagram.list", json!({}));
    assert_eq!((s.sel.clone(), s.undo_depth()), (sel, steps));
}

/// The files of a zip package.
fn unzip(bytes: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().to_string(), b)
        })
        .collect()
}

fn zip(files: &std::collections::BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    use std::io::Write;
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zw.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(bytes).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

/// The pictures' descriptions in a Word document's `document.xml`, all set to `to` (`None`:
/// removed, as Mark as Decorative and clearing the alt text leave them), and the document with them.
fn with_descriptions(docx: &[u8], to: Option<&str>) -> Vec<u8> {
    let mut files = unzip(docx);
    let xml = String::from_utf8(files.get("word/document.xml").unwrap().clone()).unwrap();
    let mut out = String::new();
    let mut rest = xml.as_str();
    let mut n = 0;
    while let Some(at) = rest.find(" descr=\"") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 8..];
        let end = after.find('"').unwrap();
        if let Some(t) = to {
            out.push_str(&format!(" descr=\"{t}\""));
        }
        rest = &after[end + 1..];
        n += 1;
    }
    out.push_str(rest);
    assert!(n > 0, "the picture has a description to change");
    files.insert("word/document.xml".into(), out.into_bytes());
    zip(&files)
}

#[test]
fn a_diagram_whose_description_was_changed_or_cleared_still_opens_as_a_diagram() {
    let src = "flowchart LR\nA[Draft] --> B[Review]";
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": src}));
    let at = |off| wordcraft_doc::Pos { story: wordcraft_doc::StoryRef::Body, path: wordcraft_doc::Path(vec![0]), off };
    let para = s.doc.para_mut(wordcraft_doc::StoryRef::Body, &at(0).path).unwrap();
    if let Some(InlineObject::Graphic { alt, .. }) = para.object_at_mut(0) {
        *alt = "How a draft is reviewed".into();
    }
    let saved = crate::io::save_bytes("a.docx", &s.doc).unwrap();
    for (to, alt) in [(None, ""), (Some(""), ""), (Some("A new description"), "A new description")] {
        let back = crate::io::open_bytes("a.docx", &with_descriptions(&saved, to)).unwrap();
        let t = Session::new(back);
        assert_eq!(diagrams(&t).first().map(|d| d.0.as_str()), Some(src), "description {to:?}: a diagram again");
        let alts: Vec<&str> = t
            .doc
            .body
            .iter()
            .filter_map(|b| b.as_para())
            .flat_map(|p| p.objects.iter())
            .filter_map(|o| match o {
                InlineObject::Graphic { alt, .. } => Some(alt.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(alts, [alt], "description {to:?}: its alternative text");
        assert!(t.doc.media.is_empty(), "no stand-in picture is left");
    }
    // Saved, the description is the alternative text alone.
    let xml = String::from_utf8(unzip(&saved).remove("word/document.xml").unwrap()).unwrap();
    assert!(xml.contains(r#"descr="How a draft is reviewed""#) && !xml.contains("wordcraft:mermaid"), "{xml}");
}

#[test]
fn a_file_saved_with_the_source_in_the_description_still_opens_as_a_diagram() {
    // Files saved before the source went into the picture: a plain picture whose description
    // holds the marker, the alternative text and the source.
    let src = "graph TD\nOld --> File";
    let mut s = Session::new(wordcraft_doc::Document::new());
    run(&mut s, "insert.diagram", json!({"source": src}));
    let mut old = crate::cmd::diagram::as_pictures(&s.doc).unwrap();
    for png in old.media.values_mut() {
        // A picture without the source in it.
        let plain = std::sync::Arc::make_mut(png);
        assert!(wordcraft_doc::mermaid::source_from_png(plain).is_some());
        *plain = strip_text_chunks(plain);
        assert!(wordcraft_doc::mermaid::source_from_png(plain).is_none());
    }
    old.objects_mut(&|o| matches!(o, InlineObject::Image { .. }), &mut |o| {
        if let InlineObject::Image { alt, .. } = o {
            *alt = wordcraft_doc::mermaid::picture_description(src, "Old alt");
        }
    });
    let bytes = wordcraft_docx::write(&old).unwrap();
    let t = Session::new(crate::io::open_bytes("a.docx", &bytes).unwrap());
    assert_eq!(diagrams(&t).first().map(|d| d.0.as_str()), Some(src));
    let alt = t.doc.body.iter().filter_map(|b| b.as_para()).flat_map(|p| p.objects.iter()).find_map(|o| match o {
        InlineObject::Graphic { alt, .. } => Some(alt.clone()),
        _ => None,
    });
    assert_eq!(alt.as_deref(), Some("Old alt"));
}

/// `png` without its `iTXt` chunks.
fn strip_text_chunks(png: &[u8]) -> Vec<u8> {
    let mut out = png[..8].to_vec();
    let mut at = 8;
    while at + 12 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        let end = at + 12 + len;
        if &png[at + 4..at + 8] != b"iTXt" {
            out.extend_from_slice(&png[at..end]);
        }
        at = end;
    }
    out
}

#[test]
fn state_class_and_mindmap_diagrams_go_in_say_their_type_and_survive_word() {
    for (src, kind) in [
        ("stateDiagram-v2\n[*] --> Draft\nDraft --> Review : submit\nReview --> Draft : changes\nReview --> [*]", "state"),
        ("classDiagram\nclass Doc {\n+title\n+save()\n}\nDoc <|-- Letter\nDoc \"1\" *-- \"*\" Page", "class"),
        ("mindmap\n  root((Launch))\n    Plan\n      Dates\n    People", "mindmap"),
    ] {
        let mut s = Session::new(wordcraft_doc::Document::new());
        let out = run(&mut s, "insert.diagram", json!({"source": src}));
        assert_eq!(out["type"], kind);
        assert_eq!(run(&mut s, "diagram.source", json!({"index": 0}))["type"], kind);
        let doc = crate::io::open_bytes("a.docx", &crate::io::save_bytes("a.docx", &s.doc).unwrap()).unwrap();
        assert_eq!(diagrams(&Session::new(doc))[0].0, src, "{kind}: editable again from Word");
    }
}

#[test]
fn an_architecture_diagram_draws_an_installed_packs_icons_and_keeps_them() {
    let mut s = Session::new(wordcraft_doc::Document::new());
    let svg = r##"<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="#123456"/></svg>"##;
    let out = run(&mut s, "diagram.installIconPack", json!({"name": "test-vendor", "files": {"Arch_Test-Queue_48.svg": svg}, "save": false}));
    assert_eq!(out["icons"], 1);
    let packs = run(&mut s, "diagram.iconPacks", json!({}));
    assert!(packs.as_array().unwrap().iter().any(|p| p["name"] == "test-vendor"));
    assert_eq!(run(&mut s, "diagram.icons", json!({"pack": "test-vendor"}))["icons"], json!(["test-queue"]));
    assert!(run(&mut s, "diagram.icons", json!({"query": "data"}))["icons"].as_array().unwrap().iter().any(|n| n == "database"));
    let src = "architecture-beta\n group g(cloud)[Cloud]\n service q(test-vendor:queue)[Queue] in g\n service db(database)[DB] in g\n q:R --> L:db";
    let out = run(&mut s, "insert.diagram", json!({"source": src}));
    assert_eq!(out["type"], "architecture");
    let drawn = |s: &Session| {
        s.doc.body.iter().filter_map(|b| b.as_para()).flat_map(|p| p.objects.iter()).any(|o| match o {
            InlineObject::Graphic { graphic, .. } => graphic
                .items
                .iter()
                .any(|i| matches!(i, wordcraft_doc::graphic::GraphicItem::Path { fill: Some(wordcraft_doc::Rgb(0x12, 0x34, 0x56)), .. })),
            _ => false,
        })
    };
    assert!(drawn(&s), "the pack's icon is in the diagram");
    // Without the pack the diagram, already drawn, keeps its icons: as another member is given it.
    run(&mut s, "diagram.removeIconPack", json!({"name": "test-vendor"}));
    assert!(drawn(&s));
    assert!(s.run("diagram.icons", &json!({"pack": "test-vendor"})).is_err());
    assert!(s.run("diagram.installIconPack", &json!({"name": "x"})).is_err());
}

#[test]
fn an_icon_pack_installs_from_a_folder_and_from_a_zip() {
    let dir = std::env::temp_dir().join(format!("wc-icon-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Compute/48")).unwrap();
    let svg = r##"<svg viewBox="0 0 2 2"><rect width="2" height="2" fill="#00aa00"/></svg>"##;
    std::fs::write(dir.join("Compute/48/Arch_Folder-Thing_48.svg"), svg).unwrap();
    std::fs::write(dir.join("readme.txt"), "not an icon").unwrap();
    let mut s = Session::new(wordcraft_doc::Document::new());
    let out = run(&mut s, "diagram.installIconPack", json!({"name": "folder-test", "path": dir.to_string_lossy(), "save": false}));
    assert_eq!(out["icons"], 1);
    // The same as a zip, as vendors hand them out.
    let zip_path = dir.join("icons.zip");
    {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        z.start_file("pack/Arch_Zip-Thing_48.svg", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(svg.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    let out = run(&mut s, "diagram.installIconPack", json!({"name": "zip-test", "path": zip_path.to_string_lossy(), "save": false}));
    assert_eq!(out["icons"], 1);
    assert_eq!(run(&mut s, "diagram.icons", json!({"pack": "zip-test"}))["icons"], json!(["zip-thing"]));
    for name in ["folder-test", "zip-test"] {
        run(&mut s, "diagram.removeIconPack", json!({"name": name}));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
