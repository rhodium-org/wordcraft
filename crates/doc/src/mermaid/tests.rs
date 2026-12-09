use super::sequence::{Arrow, Event, Side};
use super::*;
use crate::graphic::GraphicItem;

fn flow_of(src: &str) -> Flow {
    match parse(src) {
        Ok(Diagram::Flow(f)) => f,
        other => panic!("not a flowchart: {other:?}"),
    }
}

fn edge(f: &Flow, from: &str, to: &str) -> Edge {
    let i = |id: &str| f.nodes.iter().position(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"));
    f.edges.iter().find(|e| e.from == i(from) && e.to == i(to)).cloned().unwrap_or_else(|| panic!("no link {from} → {to}"))
}

#[test]
fn a_flowchart_reads_its_shapes_links_and_labels() {
    let f = flow_of(
        "flowchart LR\n  A[Start] --> B{Ready?}\n  B -->|yes| C([Go])\n  B -- no --> D((Wait))\n  D -.-> A\n  C ==> E[(Store)] & F{{Sort}}\n  %% a comment\n  G[[Call]] --- H>Flag]; H --x A",
    );
    assert_eq!(f.direction, Direction::Right);
    let shape = |id: &str| f.nodes.iter().find(|n| n.id == id).map(|n| (n.label.as_str(), n.shape));
    assert_eq!(shape("A"), Some(("Start", NodeShape::Rect)));
    assert_eq!(shape("B"), Some(("Ready?", NodeShape::Diamond)));
    assert_eq!(shape("C"), Some(("Go", NodeShape::Stadium)));
    assert_eq!(shape("D"), Some(("Wait", NodeShape::Circle)));
    assert_eq!(shape("E"), Some(("Store", NodeShape::Cylinder)));
    assert_eq!(shape("F"), Some(("Sort", NodeShape::Hexagon)));
    assert_eq!(shape("G"), Some(("Call", NodeShape::Subroutine)));
    assert_eq!(shape("H"), Some(("Flag", NodeShape::Flag)));
    assert_eq!(edge(&f, "B", "C").label, "yes");
    assert_eq!(edge(&f, "B", "D").label, "no");
    assert_eq!(edge(&f, "B", "D").head, Head::Arrow);
    assert_eq!(edge(&f, "D", "A").stroke, Stroke::Dotted);
    assert_eq!(edge(&f, "C", "E").stroke, Stroke::Thick);
    assert_eq!(edge(&f, "C", "F").stroke, Stroke::Thick, "`&` links to both");
    assert_eq!(edge(&f, "G", "H").head, Head::None);
    assert_eq!(edge(&f, "H", "A").head, Head::Cross);
    assert_eq!(f.edges.len(), 8);
}

#[test]
fn quoted_labels_and_chains_and_subgraphs() {
    let f = flow_of(
        "graph TD\nsubgraph one [First part]\n  a1[\"Text with ] and ( inside\"] --> a2 --> a3\n  subgraph inner\n    a3\n  end\nend\nx-y --> a1",
    );
    assert_eq!(f.nodes.iter().find(|n| n.id == "a1").map(|n| n.label.as_str()), Some("Text with ] and ( inside"));
    assert_eq!(f.subgraphs.len(), 2);
    assert_eq!(f.subgraphs[0].title, "First part");
    assert_eq!(f.subgraphs[0].nodes.len(), 3);
    assert_eq!(f.subgraphs[1].depth, 1);
    edge(&f, "a2", "a3");
    edge(&f, "x-y", "a1");
}

#[test]
fn a_line_that_cant_be_read_names_its_line() {
    for (src, line) in [
        ("flowchart TD\nA --> B\nA -->", 3),
        ("graph XY", 1),
        ("flowchart TD\nsubgraph s\nA\n", 3),
        ("flowchart TD\nend", 2),
        ("sequenceDiagram\nAlice->>Bob: hi\nloop forever\nBob->>Alice: hi", 4),
        ("sequenceDiagram\nNote above A: x", 2),
        ("flowchart\nA[open", 2),
    ] {
        match parse(src) {
            Err(e) => assert_eq!(e.line, line, "{src:?}: {e}"),
            Ok(d) => panic!("{src:?} read as {d:?}"),
        }
    }
}

#[test]
fn another_kind_of_diagram_is_kept_and_drawn_as_a_box() {
    assert_eq!(parse("pie title Pets\n\"Dogs\" : 3"), Ok(Diagram::Unsupported("pie".into())));
    let d = items("gantt\ntitle Plan");
    assert!(d.error.is_none());
    let words: Vec<&str> = d.items.iter().filter_map(|i| if let GraphicItem::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect();
    assert!(words.iter().any(|t| t.contains("`gantt` diagrams are not supported")), "{words:?}");
    let bad = items("flowchart TD\nA --> ");
    assert_eq!(bad.error.as_ref().map(|e| e.line), Some(2));
}

#[test]
fn a_sequence_diagram_reads_participants_messages_notes_and_boxes() {
    let Ok(Diagram::Sequence(s)) = parse(
        "sequenceDiagram\nautonumber\nparticipant A as Alice\nactor B as Bob\nA->>+B: Hello\nloop Every minute\nB-->>A: Fine\nend\nalt ok\nA-xB: bye\nelse not\nA-)B: later\nend\nNote over A,B: done\nNote left of A: start",
    ) else {
        panic!("not a sequence diagram")
    };
    assert!(s.autonumber);
    assert_eq!(s.participants.iter().map(|p| (p.name.as_str(), p.actor)).collect::<Vec<_>>(), [("Alice", false), ("Bob", true)]);
    assert_eq!(s.events[0], Event::Message { from: 0, to: 1, text: "Hello".into(), dashed: false, arrow: Arrow::Filled });
    assert!(matches!(&s.events[2], Event::Message { dashed: true, arrow: Arrow::Filled, .. }));
    assert!(matches!(&s.events[5], Event::Message { arrow: Arrow::Cross, .. }));
    assert!(matches!(&s.events[7], Event::Message { arrow: Arrow::Open, .. }));
    assert!(matches!(&s.events[9], Event::Note { side: Side::Over, a: 0, b: 1, .. }));
    assert!(matches!(&s.events[10], Event::Note { side: Side::Left, .. }));
}

/// Every number in the items is finite and inside the drawing's size.
fn well_placed(d: &DiagramDrawing) {
    assert!(d.w.is_finite() && d.h.is_finite() && d.w > 0.0 && d.h > 0.0);
    for it in &d.items {
        if let GraphicItem::Shape { rect, .. } | GraphicItem::Text { rect, .. } = it {
            assert!(rect.iter().all(|v| v.is_finite()), "{it:?}");
            assert!(
                rect[0] >= -0.5 && rect[1] >= -0.5 && rect[0] + rect[2] <= d.w + 0.5 && rect[1] + rect[3] <= d.h + 0.5,
                "{it:?} outside {} × {}",
                d.w,
                d.h
            );
        }
    }
}

fn node_rects(d: &DiagramDrawing) -> Vec<[f32; 4]> {
    d.items
        .iter()
        .filter_map(|i| if let GraphicItem::Shape { rect, fill: Some(crate::props::Rgb(0xE8, 0xF0, 0xFE)), .. } = i { Some(*rect) } else { None })
        .collect()
}

#[test]
fn a_flowchart_is_laid_out_in_layers_without_overlaps() {
    let d = items("flowchart TD\nA --> B --> D\nA --> C --> D\nA --> D\nD --> A");
    well_placed(&d);
    let r = node_rects(&d);
    assert_eq!(r.len(), 4);
    // In the order first named: A, B, D, C. A above B and C, which are above D; B and C side
    // by side.
    let (a, b, d, c) = (r[0], r[1], r[2], r[3]);
    assert!(a[1] + a[3] < b[1] && b[1] + b[3] < d[1] && c[1] + c[3] < d[1], "{r:?}");
    assert!((b[1] - c[1]).abs() < 0.5);
    for (i, a) in r.iter().enumerate() {
        for b in r.iter().skip(i + 1) {
            let apart = a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
            assert!(apart, "{a:?} and {b:?} overlap");
        }
    }
    // Left to right turns it on its side.
    let lr = items("flowchart LR\nA --> B");
    let r = node_rects(&lr);
    assert!(r[0][0] + r[0][2] < r[1][0] && (r[0][1] - r[1][1]).abs() < 0.5);
}

#[test]
fn a_sequence_diagram_is_laid_out_in_columns_and_rows() {
    let d = items(
        "sequenceDiagram\nAlice->>Bob: Hello Bob, how are you?\nBob-->>Alice: Fine\nNote left of Alice: first\nloop again\nAlice->>Alice: think\nend",
    );
    well_placed(&d);
    let texts: Vec<(&str, f32)> =
        d.items.iter().filter_map(|i| if let GraphicItem::Text { text, rect, .. } = i { Some((text.as_str(), rect[1])) } else { None }).collect();
    let y = |t: &str| texts.iter().find(|(x, _)| *x == t).map(|(_, y)| *y).unwrap_or_else(|| panic!("no {t}"));
    assert!(y("Hello Bob, how are you?") < y("Fine"));
    assert!(y("Fine") < y("think"));
}

#[test]
fn hostile_sources_never_panic_and_stay_bounded() {
    let mut big = String::from("flowchart TD\n");
    for i in 0..3000 {
        big.push_str(&format!("n{i} --> n{}\n", i + 1));
    }
    assert!(parse(&big).is_err(), "too many nodes");
    let wide = format!("flowchart LR\n{}", (0..400).map(|i| format!("A --> B{i}")).collect::<Vec<_>>().join("\n"));
    well_placed(&items(&wide));
    let deep = format!("flowchart TD\n{}", "subgraph s\n".repeat(40));
    assert!(parse(&deep).is_err());
    for junk in [
        "",
        "%%",
        "flowchart",
        "graph TD\n-->",
        "graph TD\nA-->|x",
        "graph TD\nA((",
        "sequenceDiagram\n->>",
        "sequenceDiagram\nNote over : x",
        "flowchart TD\nA --> B\n\u{0}\u{7f}",
        "flowchart TD\nÄ[ü] --> 🦀{x}",
        "---\ntitle: x\n---\nflowchart TD\nA-->B",
    ] {
        let _ = parse(junk);
        well_placed(&items(junk));
    }
    // A long link through many layers, and a cycle.
    well_placed(&items("graph TD\nA-->B-->C-->D-->E-->F\nA-->F\nF-->A\nC-->C"));
}

#[test]
fn front_matter_is_skipped() {
    assert!(matches!(parse("---\ntitle: x\n---\nflowchart TD\nA-->B"), Ok(Diagram::Flow(_))));
}

#[test]
fn a_box_of_participants_ends_without_a_drawn_box() {
    let Ok(Diagram::Sequence(s)) = parse("sequenceDiagram\nbox Aqua Team\nparticipant A\nparticipant B\nend\nloop again\nA->>B: hi\nend") else {
        panic!("not read")
    };
    assert_eq!(s.events.iter().filter(|e| matches!(e, Event::Close)).count(), 1, "only the loop is drawn");
    assert!(parse("sequenceDiagram\nbox x\nend\nend").is_err());
    assert!(parse("sequenceDiagram\nbox x\nelse y\nend").is_err());
}

#[test]
fn many_long_links_stay_bounded() {
    let mut src = String::from("flowchart TD\n");
    for i in 0..499 {
        src.push_str(&format!("n{i}-->n{}\n", i + 1));
    }
    while src.len() < MAX_SOURCE - 20 {
        src.push_str("n0-.->n499\n");
    }
    let start = std::time::Instant::now();
    let d = items(&src);
    let segs: usize = d.items.iter().map(|i| if let GraphicItem::Path { segs, .. } = i { segs.len() } else { 1 }).sum();
    assert!(segs < 2_000_000, "{segs} segments");
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    well_placed(&d);
}

/// A chunk of `kind` holding `data`, with its CRC.
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finish().to_be_bytes());
    out
}

fn tiny_png() -> Vec<u8> {
    let mut png = PNG_SIGNATURE.to_vec();
    png.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]));
    png.extend(chunk(b"IDAT", &[1, 2, 3]));
    png.extend(chunk(b"IEND", &[]));
    png
}

#[test]
fn a_pictures_source_rides_in_a_png_text_chunk() {
    // The CRC PNG uses: every PNG ends with this end chunk.
    assert!(chunk(b"IEND", &[]).ends_with(&[0xAE, 0x42, 0x60, 0x82]));
    let png = tiny_png();
    assert_eq!(source_from_png(&png), None);
    let src = "flowchart LR\nA[Ünïcode] --> B";
    let with = png_with_source(&png, src).unwrap();
    assert_eq!(source_from_png(&with).as_deref(), Some(src));
    // Right after the header chunk, and the rest of the picture unchanged.
    assert_eq!(with.get(33 + 4..33 + 8), Some(&b"iTXt"[..]));
    assert!(with.ends_with(&png[33..]));
    // Writing it again replaces it.
    let again = png_with_source(&with, "graph TD\nX-->Y").unwrap();
    assert_eq!(source_from_png(&again).as_deref(), Some("graph TD\nX-->Y"));
    assert_eq!(again.windows(4).filter(|w| *w == b"iTXt").count(), 1);
    // A long source is cut as a diagram's source is.
    let long = format!("graph TD\n{}", "%% x\n".repeat(MAX_SOURCE));
    assert_eq!(source_from_png(&png_with_source(&png, &long).unwrap()).map(|s| s.len()), Some(MAX_SOURCE));
}

#[test]
fn hostile_pictures_hold_no_source() {
    assert_eq!(png_with_source(b"GIF89a", "graph TD"), None);
    assert_eq!(source_from_png(b""), None);
    let png = png_with_source(&tiny_png(), "graph TD").unwrap();
    // Cut anywhere, a length past the end, another keyword, compressed text, bad UTF-8.
    for n in 0..png.len() {
        let _ = source_from_png(&png[..n]);
    }
    let mut huge = PNG_SIGNATURE.to_vec();
    huge.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    huge.extend_from_slice(b"iTXt");
    assert_eq!(source_from_png(&huge), None);
    for data in [&b"other:key\0\0\0\0\0graph TD"[..], b"wordcraft:mermaid\0\x01\0\0\0x\x9c", b"wordcraft:mermaid\0\0\0\0\0\xff\xfe"] {
        let mut p = PNG_SIGNATURE.to_vec();
        p.extend(chunk(b"IHDR", &[0; 13]));
        p.extend(chunk(b"iTXt", data));
        p.extend(chunk(b"IEND", &[]));
        assert_eq!(source_from_png(&p), None, "{data:?}");
    }
}
