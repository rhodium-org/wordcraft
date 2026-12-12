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

fn state_of(src: &str) -> Flow {
    match parse(src) {
        Ok(Diagram::State(f)) => f,
        other => panic!("not a state diagram: {other:?}"),
    }
}

fn class_of(src: &str) -> Flow {
    match parse(src) {
        Ok(Diagram::Class(f)) => f,
        other => panic!("not a class diagram: {other:?}"),
    }
}

fn texts_of(d: &DiagramDrawing) -> Vec<String> {
    d.items.iter().filter_map(|i| if let GraphicItem::Text { text, .. } = i { Some(text.clone()) } else { None }).collect()
}

#[test]
fn a_state_diagram_reads_states_transitions_and_composites() {
    let f = state_of(
        "stateDiagram-v2\n  direction LR\n  [*] --> Still\n  Still --> Moving : push\n  Moving --> Still\n  Moving --> Crash\n  Crash --> [*]\n  state \"Being checked\" as Check\n  Moving --> Check\n  state pick <<choice>>\n  Check --> pick\n  state Active {\n    [*] --> Idle\n    Idle --> Busy\n  }\n  pick --> Active\n  note right of Crash : ouch\n  note left of Still\n    a long note\n  end note\n  state fork1 <<fork>>",
    );
    assert_eq!(f.direction, Direction::Right);
    let shape = |id: &str| f.nodes.iter().find(|n| n.id == id).map(|n| (n.label.clone(), n.shape));
    assert_eq!(shape("Still"), Some(("Still".into(), NodeShape::Round)));
    assert_eq!(shape("Check"), Some(("Being checked".into(), NodeShape::Round)));
    assert_eq!(shape("pick").map(|s| s.1), Some(NodeShape::Diamond));
    assert_eq!(shape("fork1").map(|s| s.1), Some(NodeShape::Bar));
    assert_eq!(f.nodes.iter().filter(|n| n.shape == NodeShape::Start).count(), 2, "one start at the top and one in Active");
    assert_eq!(f.nodes.iter().filter(|n| n.shape == NodeShape::End).count(), 1);
    assert!(shape("Active").is_none(), "a composite is its box, not a state");
    assert_eq!(f.subgraphs.len(), 1);
    assert_eq!(f.subgraphs[0].title, "Active");
    assert_eq!(f.subgraphs[0].nodes.len(), 3);
    assert_eq!(edge(&f, "Still", "Moving").label, "push");
    // A transition to the composite goes to its first state.
    let first = f.nodes.iter().position(|n| n.id == "[*]startActive").unwrap();
    assert!(f.edges.iter().any(|e| f.nodes[e.from].id == "pick" && e.to == first));
}

#[test]
fn a_class_diagram_reads_classes_members_and_relations() {
    let f = class_of(
        "classDiagram\n  class Animal {\n    <<abstract>>\n    +String name\n    +int age\n    +speak() void\n  }\n  Animal <|-- Duck\n  Animal <|-- Fish : is a\n  Pond \"1\" *-- \"many\" Duck : holds\n  Car o-- Wheel\n  Duck --> Pond\n  Duck ..> Food\n  Duck ..|> Swimmer\n  class Swimmer\n  <<interface>> Swimmer\n  Duck : +swim()\n  Duck : +String beak\n  class Box~T~\n  namespace Water {\n    class Lake\n  }\n  Shop<|--Bakery",
    );
    let node = |id: &str| f.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no class {id}"));
    assert_eq!(node("Animal").label, "«abstract»\nAnimal");
    assert_eq!(node("Animal").compartments, vec!["+String name\n+int age".to_string(), "+speak() void".to_string()]);
    assert_eq!(node("Duck").compartments, vec!["+String beak".to_string(), "+swim()".to_string()]);
    assert_eq!(node("Swimmer").label, "«interface»\nSwimmer");
    assert_eq!(node("Box").label, "Box<T>");
    let e = edge(&f, "Animal", "Duck");
    assert_eq!((e.tail, e.stroke, e.head), (Head::Triangle, Stroke::Solid, Head::None));
    assert_eq!(edge(&f, "Animal", "Fish").label, "is a");
    let holds = edge(&f, "Pond", "Duck");
    assert_eq!((holds.tail, holds.tail_label.as_str(), holds.head_label.as_str(), holds.label.as_str()), (Head::Diamond, "1", "many", "holds"));
    assert_eq!(edge(&f, "Car", "Wheel").tail, Head::OpenDiamond);
    assert_eq!(edge(&f, "Duck", "Pond").head, Head::Arrow);
    assert_eq!((edge(&f, "Duck", "Food").stroke, edge(&f, "Duck", "Food").head), (Stroke::Dotted, Head::Arrow));
    assert_eq!(edge(&f, "Duck", "Swimmer").head, Head::Triangle);
    assert_eq!(edge(&f, "Shop", "Bakery").tail, Head::Triangle, "written without spaces");
    assert_eq!(f.subgraphs[0].title, "Water");
}

#[test]
fn a_mindmap_reads_its_tree_and_outlines() {
    let Ok(Diagram::Mindmap(m)) = parse(
        "mindmap\n  root((Plans))\n    Work\n      id1[Write]\n      Ship\n    Home\n      ::icon(fa fa-home)\n      ))Fix roof((\n      )Garden(\n      {{Cook}}\n      (Rest)",
    ) else {
        panic!("not a mindmap")
    };
    let labels: Vec<(&str, super::mindmap::MindShape, usize)> = m.nodes.iter().map(|n| (n.label.as_str(), n.shape, n.depth)).collect();
    use super::mindmap::MindShape::*;
    assert_eq!(
        labels,
        vec![
            ("Plans", Circle, 0),
            ("Work", Plain, 1),
            ("Write", Square, 2),
            ("Ship", Plain, 2),
            ("Home", Plain, 1),
            ("Fix roof", Bang, 2),
            ("Garden", Cloud, 2),
            ("Cook", Hexagon, 2),
            ("Rest", Round, 2)
        ]
    );
    assert_eq!(m.nodes[0].children, vec![1, 4]);
    assert_eq!(m.nodes[4].children, vec![5, 6, 7, 8]);
}

#[test]
fn lines_that_cant_be_read_name_their_line() {
    for (src, line) in [
        ("stateDiagram\nA --> B\nstate X {\nA", 4),
        ("stateDiagram\n}", 2),
        ("stateDiagram\nstate X <<weird>>", 2),
        ("stateDiagram\nA B --> C", 2),
        ("classDiagram\nA <|-|> B", 2),
        ("classDiagram\nclass A {\n+x", 3),
        ("classDiagram\nnamespace N", 2),
        ("mindmap\n  a\n  b", 3),
    ] {
        match parse(src) {
            Err(e) => assert_eq!(e.line, line, "{src:?}: {e}"),
            Ok(d) => panic!("{src:?} read as {d:?}"),
        }
    }
}

#[test]
fn state_class_and_mindmap_diagrams_are_laid_out_inside_their_frame() {
    for src in [
        "stateDiagram\n[*] --> A\nA --> B : go\nB --> A\nB --> [*]\nstate C {\n[*] --> D\n}\nA --> C\nstate f <<fork>>\nA --> f\nf --> B",
        "stateDiagram-v2\ndirection LR\n[*] --> A\nstate j <<join>>\nA --> j\nj --> [*]",
        "classDiagram\nclass A {\n+x int\n+f() void\n}\nA <|-- B\nA \"1\" *-- \"0..*\" C : has\nC o-- D\nB ..|> E",
        "mindmap\nroot\n  a\n    a1\n    a2\n  b\n  c\n    c1\n      c11\n  d",
        "mindmap\n  only",
        "mindmap",
    ] {
        let d = items(src);
        assert!(d.error.is_none(), "{src}: {:?}", d.error);
        well_placed(&d);
    }
    let class = items("classDiagram\nclass Account {\n+balance\n+deposit()\n}");
    assert!(texts_of(&class).iter().any(|t| t == "+deposit()"));
    let mind = items("mindmap\nroot((Centre))\n  Left one\n  Right one");
    assert!(texts_of(&mind).contains(&"Centre".to_string()));
    assert!(!items("mindmap").items.is_empty(), "an empty mindmap says so");
}

#[test]
fn hostile_state_class_and_mindmap_sources_never_panic() {
    let deep = format!("mindmap\n{}", (0..60).map(|i| format!("{}n{i}", " ".repeat(i + 1))).collect::<Vec<_>>().join("\n"));
    assert!(parse(&deep).is_err(), "too deep");
    let many = format!("classDiagram\n{}", (0..600).map(|i| format!("class C{i}")).collect::<Vec<_>>().join("\n"));
    assert!(parse(&many).is_err(), "too many classes");
    let nested = format!("stateDiagram\n{}", "state S {\n".repeat(40));
    assert!(parse(&nested).is_err());
    for junk in [
        "stateDiagram\n-->",
        "stateDiagram\n[*] --> [*]",
        "stateDiagram\nA : \u{0}",
        "stateDiagram\nnote over x",
        "classDiagram\n<<>>",
        "classDiagram\nA \"1 --> B",
        "classDiagram\nA : ",
        "classDiagram\nclass A[\"x\"]:::y",
        "classDiagram\n\"\" -- \"\"",
        "classDiagram\nclass A { }",
        "mindmap\n\troot\n\t\t))((\n\t\t((\n\t\t[",
        "mindmap\nÄ🦀\n  ü",
    ] {
        let _ = parse(junk);
        well_placed(&items(junk));
    }
}

#[test]
fn a_transition_out_of_a_composite_leaves_its_last_state_and_labels_stay_inside() {
    let f = state_of("stateDiagram\nstate P {\n[*] --> Live\nLive --> Archived\n}\n[*] --> P\nP --> [*]");
    let id = |e: &Edge| (f.nodes[e.from].id.clone(), f.nodes[e.to].id.clone());
    assert!(f.edges.iter().map(id).any(|(a, b)| a == "Archived" && b == "[*]end"), "{:?}", f.edges.iter().map(id).collect::<Vec<_>>());
    // A long label on a link at the drawing's edge is inside its frame.
    well_placed(&items(
        "stateDiagram\n[*] --> A\nA --> B\nB --> D\nB --> C : a rather long label on the right\nC --> D\nD --> A : another long label going back up",
    ));
}

const ARCH: &str = "architecture-beta
    group cloud(cloud)[Cloud]
    group net(network)[Private network] in cloud
    service web(browser)[Web app]
    service api(gateway)[API] in cloud
    service fn(function)[Orders] in net
    service db(database)[Orders DB] in net
    service q(acme:queue-service)[Events] in cloud
    junction hub in net
    web:R --> L:api
    api:B -- T:hub
    hub:L -- R:fn
    hub:B --> T:db
    api:R -[publish]-> L:q";

#[test]
fn an_architecture_diagram_reads_groups_services_junctions_and_links() {
    let Ok(Diagram::Architecture(a)) = parse(ARCH) else { panic!("not read") };
    assert_eq!(a.groups.len(), 2);
    assert_eq!(a.groups[1].parent, Some(0));
    assert_eq!(a.services.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["web", "api", "fn", "db", "q", "hub"]);
    assert_eq!(a.services[4].icon.as_deref(), Some("acme:queue-service"));
    assert!(a.services[5].junction);
    assert_eq!(a.links.len(), 5);
    assert!(a.links[0].head && !a.links[0].tail);
    assert_eq!(a.links[4].label, "publish");
    for (src, line) in [
        ("architecture-beta\nservice a[x] in nowhere", 2),
        ("architecture-beta\nservice a\nservice a", 3),
        ("architecture-beta\nservice a\nservice b\na:X -- L:b", 4),
        ("architecture-beta\nservice a\na:R -- L:b", 3),
        ("architecture-beta\nservice a(db[x]", 2),
    ] {
        assert_eq!(parse(src).err().map(|e| e.line), Some(line), "{src}");
    }
}

#[test]
fn an_architecture_diagram_is_laid_out_by_its_links_with_groups_around_their_services() {
    let looked_up = std::cell::RefCell::new(Vec::new());
    let lookup = |n: &str| {
        looked_up.borrow_mut().push(n.to_string());
        (n == "acme:queue-service").then(|| {
            vec![GraphicItem::Path {
                segs: vec![crate::graphic::PathSeg::Move(0.0, 0.0), crate::graphic::PathSeg::Line(1.0, 1.0)],
                fill: None,
                stroke: Some(crate::props::Rgb(1, 2, 3)),
                stroke_width: 0.1,
            }]
        })
    };
    let d = items_with(ARCH, &lookup);
    well_placed(&d);
    assert!(d.error.is_none());
    assert_eq!(*looked_up.borrow(), ["acme:queue-service"], "only a pack's names are looked up");
    let text_at = |t: &str| {
        d.items
            .iter()
            .find_map(|i| if let GraphicItem::Text { text, rect, .. } = i { (text == t).then_some(*rect) } else { None })
            .unwrap_or_else(|| panic!("no {t}"))
    };
    // web:R --> L:api puts the API right of the web app; hub:B --> T:db the database below.
    assert!(text_at("API")[0] > text_at("Web app")[0]);
    assert!(text_at("Orders DB")[1] > text_at("API")[1]);
    assert!(text_at("Events")[0] > text_at("API")[0]);
    // The pack's icon is drawn, scaled into its place.
    assert!(d.items.iter().any(|i| matches!(i, GraphicItem::Path { stroke: Some(crate::props::Rgb(1, 2, 3)), .. })));
    // Without the pack the same source draws a plain box there instead.
    well_placed(&items(ARCH));
}

/// Accounts in a cloud, each with a network in it, as an AI member wrote them (11 December 2026).
const ACCOUNTS: &str = "architecture
  group aws(cloud)[AWS]
  group common(cloud)[Common] in aws
  service msk(server)[AWS MSK] in common
  group ingress(cloud)[Ingress account] in aws
  service gateway(internet)[Traffic Gateway] in ingress
  group prod(cloud)[Prod account] in aws
  group prodvpc(cloud)[Prod VPC] in prod
  service prodalb(internet)[ALB] in prodvpc
  service prodrds(database)[RDS Postgres] in prodvpc
  group dev(cloud)[Dev account] in aws
  group devvpc(cloud)[Dev VPC] in dev
  service devalb(internet)[ALB] in devvpc
  service devrds(database)[RDS Postgres] in devvpc
  group stg(cloud)[Stg account] in aws
  group stgvpc(cloud)[Stg VPC] in stg
  service stgalb(internet)[ALB] in stgvpc
  service stgrds(database)[RDS Postgres] in stgvpc
  gateway:B --> T:prodalb
  gateway:B --> T:devalb
  gateway:B --> T:stgalb
  prodalb:R --> L:prodrds
  devalb:R --> L:devrds
  stgalb:R --> L:stgrds";

/// Groups nested in groups: each box holds its own members and its title, and two boxes are one
/// inside the other or apart, never across each other; a link that fans out to three groups
/// reaches each without running through another's service.
#[test]
fn nested_architecture_groups_are_boxes_inside_or_apart() {
    let d = items(ACCOUNTS);
    well_placed(&d);
    assert!(d.error.is_none());
    let boxes: Vec<[f32; 4]> = d
        .items
        .iter()
        .filter_map(|i| if let GraphicItem::Shape { rect, fill: Some(crate::props::Rgb(0xFB, 0xFC, 0xFE)), .. } = i { Some(*rect) } else { None })
        // The boxes, not the patches under their titles.
        .filter(|r| r[3] > 40.0)
        .collect();
    assert_eq!(boxes.len(), 9, "a box for each group");
    let inside = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] >= b[0] - 0.01 && a[1] >= b[1] - 0.01 && a[0] + a[2] <= b[0] + b[2] + 0.01 && a[1] + a[3] <= b[1] + b[3] + 0.01
    };
    let apart = |a: &[f32; 4], b: &[f32; 4]| a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1];
    for (k, a) in boxes.iter().enumerate() {
        for b in boxes.iter().skip(k + 1) {
            assert!(inside(a, b) || inside(b, a) || apart(a, b), "{a:?} runs across {b:?}");
        }
    }
    let texts: Vec<(&str, [f32; 4])> =
        d.items.iter().filter_map(|i| if let GraphicItem::Text { text, rect, .. } = i { Some((text.as_str(), *rect)) } else { None }).collect();
    // Every title is in the picture once for each thing it names, and no title is under a box's edge.
    for (title, count) in [
        ("AWS", 1),
        ("Common", 1),
        ("Ingress account", 1),
        ("Prod account", 1),
        ("Prod VPC", 1),
        ("Dev account", 1),
        ("Stg VPC", 1),
        ("ALB", 3),
        ("RDS Postgres", 3),
    ] {
        assert_eq!(texts.iter().filter(|(t, _)| *t == title).count(), count, "{title}");
    }
    for (title, r) in &texts {
        for b in &boxes {
            assert!(inside(r, b) || apart(r, b), "{title} at {r:?} is across the edge of {b:?}");
        }
    }
    // The three accounts are side by side under the ingress account, not one under another.
    let at = |t: &str| texts.iter().find(|(x, _)| *x == t).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {t}"));
    let (prod, dev, stg, ingress) = (at("Prod account"), at("Dev account"), at("Stg account"), at("Ingress account"));
    assert!((prod[1] - dev[1]).abs() < 0.01 && (dev[1] - stg[1]).abs() < 0.01, "the accounts are level");
    assert!(prod[0] < dev[0] && dev[0] < stg[0], "in the order written");
    assert!(prod[1] > ingress[1], "below the ingress account");
    // The same source with its first line as Mermaid writes it draws the same.
    assert_eq!(items(&ACCOUNTS.replacen("architecture", "architecture-beta", 1)).items, d.items);
    dump_svg(&d, "WORDCRAFT_DIAGRAM_SVG");
}

/// Writes the drawing as an SVG where the named environment variable gives a path, to look at.
fn dump_svg(d: &DiagramDrawing, var: &str) {
    if let Ok(path) = std::env::var(var) {
        let rgb = |c: &Option<crate::props::Rgb>| c.map_or("none".to_string(), |c| format!("rgb({},{},{})", c.0, c.1, c.2));
        let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{}' height='{}' style='background:white'>", d.w * 2.0, d.h * 2.0);
        svg.push_str("<g transform='scale(2)'>");
        for it in &d.items {
            match it {
                GraphicItem::Shape { rect, fill, stroke, stroke_width, kind } => {
                    if matches!(kind, crate::para::ShapeKind::Ellipse) {
                        svg.push_str(&format!(
                            "<ellipse cx='{}' cy='{}' rx='{}' ry='{}' fill='{}' stroke='{}' stroke-width='{}'/>",
                            rect[0] + rect[2] / 2.0,
                            rect[1] + rect[3] / 2.0,
                            rect[2] / 2.0,
                            rect[3] / 2.0,
                            rgb(fill),
                            rgb(stroke),
                            stroke_width
                        ));
                    } else {
                        svg.push_str(&format!(
                            "<rect x='{}' y='{}' width='{}' height='{}' fill='{}' stroke='{}' stroke-width='{}'/>",
                            rect[0],
                            rect[1],
                            rect[2],
                            rect[3],
                            rgb(fill),
                            rgb(stroke),
                            stroke_width
                        ));
                    }
                }
                GraphicItem::Path { segs, fill, stroke, stroke_width } => {
                    let dd: String = segs
                        .iter()
                        .map(|s| match s {
                            crate::graphic::PathSeg::Move(x, y) => format!("M{x} {y}"),
                            crate::graphic::PathSeg::Line(x, y) => format!("L{x} {y}"),
                            crate::graphic::PathSeg::Cubic(a, b, c, e, f, g) => format!("C{a} {b} {c} {e} {f} {g}"),
                            crate::graphic::PathSeg::Close => "Z".to_string(),
                        })
                        .collect();
                    svg.push_str(&format!("<path d='{dd}' fill='{}' stroke='{}' stroke-width='{}'/>", rgb(fill), rgb(stroke), stroke_width));
                }
                GraphicItem::Text { rect, text, size, bold, align, .. } => {
                    let (x, anchor) =
                        if matches!(align, crate::graphic::TextAlign::Left) { (rect[0], "start") } else { (rect[0] + rect[2] / 2.0, "middle") };
                    svg.push_str(&format!(
                        "<text x='{x}' y='{}' font-size='{size}' font-family='sans-serif' text-anchor='{anchor}' font-weight='{}'>{text}</text>",
                        rect[1] + rect[3] / 2.0 + size * 0.35,
                        if *bold { "bold" } else { "normal" }
                    ));
                }
                GraphicItem::Image { .. } => {}
            }
        }
        svg.push_str("</g></svg>");
        std::fs::write(path, svg).unwrap();
    }
}

const VPCS: &str = "architecture-beta
  group aws(cloud)[AWS]
  group ingress(cloud)[Ingress account] in aws
  service gateway(internet)[Traffic Gateway] in ingress
  group prod(cloud)[Prod account] in aws
  group prodvpc(cloud)[Prod VPC] in prod
  service prodalb(internet)[ALB] in prodvpc
  service prodpods(server)[Service Pods 1 to n] in prodvpc
  service prodmsk(server)[AWS MSK] in prodvpc
  service prodrds(database)[RDS Postgres] in prodvpc
  group dev(cloud)[Dev account] in aws
  group devvpc(cloud)[Dev VPC] in dev
  service devalb(internet)[ALB] in devvpc
  service devpods(server)[Service Pods 1 to n] in devvpc
  service devmsk(server)[AWS MSK] in devvpc
  service devrds(database)[RDS Postgres] in devvpc
  group stg(cloud)[Stg account] in aws
  group stgvpc(cloud)[Stg VPC] in stg
  service stgalb(internet)[ALB] in stgvpc
  service stgpods(server)[Service Pods 1 to n] in stgvpc
  service stgmsk(server)[AWS MSK] in stgvpc
  service stgrds(database)[RDS Postgres] in stgvpc
  gateway:L --> R:prodalb
  gateway:R --> L:devalb
  gateway:B --> T:stgalb
  prodalb:R --> L:prodpods
  prodpods:R --> L:prodmsk
  prodpods:B --> T:prodrds
  devalb:R --> L:devpods
  devpods:R --> L:devmsk
  devpods:B --> T:devrds
  stgalb:R --> L:stgpods
  stgpods:R --> L:stgmsk
  stgpods:B --> T:stgrds";

/// A link written to enter a service by a side that other services stand in front of goes round
/// them and enters by a side that is clear: no link's line runs through a service's icon.
#[test]
fn an_architecture_link_goes_round_the_services_in_its_way() {
    let d = items(VPCS);
    well_placed(&d);
    assert!(d.error.is_none());
    dump_svg(&d, "WORDCRAFT_DIAGRAM_SVG_VPCS");
    // Each service's icon is the 48-point square over its title.
    let icons: Vec<[f32; 4]> = d
        .items
        .iter()
        .filter_map(|i| if let GraphicItem::Text { text, rect, .. } = i { Some((text.as_str(), *rect)) } else { None })
        .filter(|(t, _)| ["ALB", "Service Pods 1 to n", "AWS MSK", "RDS Postgres", "Traffic Gateway"].contains(t))
        .map(|(_, r)| [r[0] + r[2] / 2.0 - 24.0, r[1] - 4.0 - 48.0, 48.0, 48.0])
        .collect();
    assert_eq!(icons.len(), 13);
    let mut lines = 0;
    for it in &d.items {
        let GraphicItem::Path { segs, fill: None, stroke: Some(crate::props::Rgb(0x4B, 0x55, 0x63)), .. } = it else { continue };
        let pts: Vec<(f32, f32)> = segs
            .iter()
            .filter_map(|s| match s {
                crate::graphic::PathSeg::Move(x, y) | crate::graphic::PathSeg::Line(x, y) => Some((*x, *y)),
                _ => None,
            })
            .collect();
        // A link's line: longer than an icon's strokes.
        if pts.windows(2).all(|w| (w[0].0 - w[1].0).abs() + (w[0].1 - w[1].1).abs() < 30.0) {
            continue;
        }
        lines += 1;
        for w in pts.windows(2) {
            let (x0, x1, y0, y1) = (w[0].0.min(w[1].0), w[0].0.max(w[1].0), w[0].1.min(w[1].1), w[0].1.max(w[1].1));
            for r in &icons {
                assert!(
                    !(x1 > r[0] + 3.0 && x0 < r[0] + r[2] - 3.0 && y1 > r[1] + 3.0 && y0 < r[1] + r[3] - 3.0),
                    "a link from {:?} to {:?} runs through the service at {r:?}",
                    w[0],
                    w[1]
                );
            }
        }
    }
    assert!(lines >= 3, "the links from the gateway are in the picture");
}

#[test]
fn hostile_architecture_sources_stay_bounded() {
    let mut src = String::from("architecture-beta\n");
    for i in 0..MAX_NODES {
        src.push_str(&format!("service s{i}\n"));
    }
    for i in 1..MAX_NODES {
        src.push_str(&format!("s0:{} -- L:s{i}\n", ["R", "B", "L", "T"][i % 4]));
    }
    let d = items(&src);
    well_placed(&d);
    assert!(d.w < 200_000.0 && d.h < 200_000.0, "{} × {}", d.w, d.h);
    let deep = format!("architecture-beta\ngroup g0\n{}", (1..40).map(|i| format!("group g{i} in g{}\n", i - 1)).collect::<String>());
    assert!(parse(&deep).is_err());
    for junk in [
        "architecture-beta\n:",
        "architecture-beta\nservice a\na:R--",
        "architecture-beta\nservice a\na:R <-[ x> L:a",
        "architecture-beta\nservice a(:::)[]",
    ] {
        let _ = parse(junk);
        well_placed(&items(junk));
    }
}
