//! Chart Design › Change Colors (`chart.colors`) and colours given with a chart's data.

use serde_json::json;
use wordcraft_doc::chart::ChartType;
use wordcraft_doc::props::Rgb;

use super::{first_chart, run, s};

#[test]
fn series_and_slice_colours_are_set_saved_and_cleared() {
    let mut s = s();
    run(&mut s, "insert.chart", json!({"type": "column"}));
    run(&mut s, "chart.colors", json!({"series": ["#C00000", null, [0, 128, 128]]}));
    let c = first_chart(&s.doc).unwrap();
    let colors: Vec<_> = c.series.iter().map(|x| x.color).collect();
    assert_eq!(colors, [Some(Rgb(0xC0, 0, 0)), None, Some(Rgb(0, 128, 128))]);
    run(&mut s, "chart.colors", json!({"index": 1, "color": "00B050"}));
    assert_eq!(first_chart(&s.doc).unwrap().series[1].color, Some(Rgb(0, 0xB0, 0x50)));
    // Saved and opened again with them.
    let saved = first_chart(&s.doc).unwrap();
    let back = wordcraft_docx::read(&wordcraft_docx::write(&s.doc).unwrap()).unwrap();
    assert_eq!(first_chart(&back), Some(saved));
    // Edit Data keeps the colours of the series it replaces.
    run(&mut s, "chart.editData", json!({"data": {"series": [{"name": "A", "values": [1, 2, 3, 4]}, {"name": "B", "values": [4, 3, 2, 1]}]}}));
    let c = first_chart(&s.doc).unwrap();
    assert_eq!((c.series[0].color, c.series[1].color), (Some(Rgb(0xC0, 0, 0)), Some(Rgb(0, 0xB0, 0x50))));
    // One undo step back; no params: the theme's colours again.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(first_chart(&s.doc).unwrap().series.len(), 3);
    run(&mut s, "chart.colors", json!({}));
    assert!(!first_chart(&s.doc).unwrap().has_colors());

    // Pie slices.
    let mut s = self::s();
    run(&mut s, "insert.chart", json!({"type": "pie"}));
    run(&mut s, "chart.colors", json!({"points": ["FF0000", "auto", "0000FF"]}));
    run(&mut s, "chart.colors", json!({"point": 3, "color": "00FF00"}));
    let c = first_chart(&s.doc).unwrap();
    assert_eq!(c.series[0].point_colors, [Some(Rgb(255, 0, 0)), None, Some(Rgb(0, 0, 255)), Some(Rgb(0, 255, 0))]);
    let back = wordcraft_docx::read(&wordcraft_docx::write(&s.doc).unwrap()).unwrap();
    assert_eq!(first_chart(&back), Some(c));
}

#[test]
fn colours_come_with_inserted_data() {
    let mut s = s();
    let data = json!({"categories": ["a", "b"], "series": [{"name": "x", "values": [1, 2], "color": "336699"}, {"name": "y", "values": [2, 1]}]});
    run(&mut s, "insert.chart", json!({"type": "line", "data": data}));
    let c = first_chart(&s.doc).unwrap();
    assert_eq!((c.kind, c.series[0].color, c.series[1].color), (ChartType::Line, Some(Rgb(0x33, 0x66, 0x99)), None));
}

#[test]
fn bad_colour_params_are_refused() {
    let mut s = s();
    run(&mut s, "insert.chart", json!({"type": "column"}));
    let before = first_chart(&s.doc).unwrap();
    for bad in [
        json!({"series": ["red"]}),
        json!({"series": "FF0000"}),
        json!({"index": 9, "color": "FF0000"}),
        json!({"point": 99, "color": "FF0000"}),
        json!({"index": -1, "color": "FF0000"}),
        json!({"color": "FF0000"}),
        json!({"index": 0}),
        json!({"points": [[1, 2]]}),
    ] {
        assert!(s.run("chart.colors", &bad).is_err(), "{bad}");
    }
    assert_eq!(first_chart(&s.doc).unwrap(), before);
    let data = json!({"series": [{"name": "x", "values": [1], "color": "nope"}]});
    assert!(s.run("insert.chart", &json!({"type": "column", "data": data})).is_err());
}
