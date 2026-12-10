//! A chart WordCraft saves carries a workbook of its data (so a program that edits chart data in
//! a spreadsheet can edit it after the file is sent on), and a changed workbook opens with its
//! values.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use wordcraft_doc::chart::{ChartSpec, ChartType};
use wordcraft_doc::graphic::{Graphic, GraphicKind};
use wordcraft_doc::para::InlineObject;
use wordcraft_doc::props::Rgb;
use wordcraft_doc::{Document, Pos};

fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        out.insert(f.name().to_string(), b);
    }
    out
}

fn zip(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zw.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(bytes).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

fn text(files: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(files.get(name).unwrap_or_else(|| panic!("{name} is missing")).clone()).unwrap()
}

fn chart_doc(spec: ChartSpec) -> Document {
    let mut d = Document::new();
    d.ensure_nonempty();
    let items = wordcraft_docx::chart_items(&spec, &d.settings.theme_colors, 300.0, 200.0);
    let graphic = Graphic { kind: GraphicKind::Chart, items, w: 300.0, h: 200.0, chart: Some(Arc::new(spec)), ..Default::default() };
    let obj = InlineObject::Graphic { w: 300.0, h: 200.0, alt: String::new(), float: Default::default(), graphic: Arc::new(graphic) };
    d.insert_object(&Pos::body(0, 0), obj, &Default::default()).unwrap();
    d
}

fn first_chart(d: &Document) -> Option<(ChartSpec, Arc<Graphic>)> {
    let p = d.para_at(&Pos::body(0, 0))?;
    p.object_offsets().into_iter().find_map(|o| match p.object_at(o) {
        Some(InlineObject::Graphic { graphic, .. }) => graphic.chart.as_deref().cloned().map(|c| (c, graphic.clone())),
        _ => None,
    })
}

#[test]
fn a_saved_chart_carries_a_workbook_of_its_data() {
    let mut spec = ChartSpec::sample(ChartType::Column);
    spec.series[1].color = Some(Rgb(0x12, 0x34, 0x56));
    let spec = spec.sanitized();
    let bytes = wordcraft_docx::write(&chart_doc(spec.clone())).unwrap();
    let files = unzip(&bytes);
    let chart = text(&files, "word/charts/chart1.xml");
    assert!(chart.contains(r#"<c:externalData r:id="rId1">"#), "{chart}");
    assert!(chart.contains(r#"<a:srgbClr val="123456"/>"#), "the colour is a solid fill");
    let rels = text(&files, "word/charts/_rels/chart1.xml.rels");
    assert!(rels.contains(r#"Id="rId1""#) && rels.contains("relationships/package") && rels.contains("../embeddings/chartData1.xlsx"), "{rels}");
    let types = text(&files, "[Content_Types].xml");
    assert!(
        types.contains(
            r#"PartName="/word/embeddings/chartData1.xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet""#
        ),
        "{types}"
    );
    // The workbook matches the chart: categories in A, a column per series, names in row 1.
    let book = unzip(files.get("word/embeddings/chartData1.xlsx").unwrap());
    let sheet = text(&book, "xl/worksheets/sheet1.xml");
    for cell in [
        r#"<c r="A2" t="inlineStr"><is><t xml:space="preserve">Q1</t></is></c>"#,
        r#"<c r="C1" t="inlineStr"><is><t xml:space="preserve">Series 2</t></is></c>"#,
        r#"<c r="D5"><v>3.8</v></c>"#,
    ] {
        assert!(sheet.contains(cell), "{cell} in {sheet}");
    }
    // It reads back as the same chart, colours included, and saving again writes one workbook.
    let back = wordcraft_docx::read(&bytes).unwrap();
    let (read, _) = first_chart(&back).expect("an editable chart");
    assert_eq!(read, spec);
    let again = unzip(&wordcraft_docx::write(&back).unwrap());
    assert_eq!(again.keys().filter(|k| k.ends_with(".xlsx")).count(), 1, "{:?}", again.keys().collect::<Vec<_>>());
}

#[test]
fn a_changed_workbook_opens_with_its_values() {
    let spec = ChartSpec::sample(ChartType::Column);
    let mut files = unzip(&wordcraft_docx::write(&chart_doc(spec)).unwrap());
    // Change the workbook only, as a program that edits the data and leaves the chart's caches
    // alone would.
    let mut book = unzip(files.get("word/embeddings/chartData1.xlsx").unwrap());
    let sheet = text(&book, "xl/worksheets/sheet1.xml").replace(">Q1<", ">Spring<").replace("<v>3.2</v>", "<v>9.5</v>");
    book.insert("xl/worksheets/sheet1.xml".into(), sheet.into_bytes());
    files.insert("word/embeddings/chartData1.xlsx".into(), zip(&book));
    let back = wordcraft_docx::read(&zip(&files)).unwrap();
    let (read, graphic) = first_chart(&back).expect("an editable chart");
    assert_eq!(read.categories[0], "Spring");
    assert_eq!(read.series[0].values[0], Some(9.5));
    assert_eq!(read.series[0].values[1], Some(4.1), "unchanged cells keep their values");
    // Drawn with the workbook's values: the category axis shows the new label.
    assert!(format!("{:?}", graphic.items).contains("Spring"));
    // Saved again, the chart's caches hold them too.
    let chart = text(&unzip(&wordcraft_docx::write(&back).unwrap()), "word/charts/chart1.xml");
    assert!(chart.contains("<c:v>9.5</c:v>") && chart.contains("<c:v>Spring</c:v>"));

    // A broken workbook leaves the values saved in the chart.
    files.insert("word/embeddings/chartData1.xlsx".into(), b"not a workbook".to_vec());
    let (read, _) = first_chart(&wordcraft_docx::read(&zip(&files)).unwrap()).expect("an editable chart");
    assert_eq!(read, ChartSpec::sample(ChartType::Column));
}
