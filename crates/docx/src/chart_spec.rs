//! Charts WordCraft makes ([`ChartSpec`]) as chart parts (ECMA-376 Part 1 §21.2) and back.
//!
//! [`chart_xml`] writes a `c:chartSpace` whose series refer to the cells of a workbook saved
//! with it ([`crate::chart_workbook`], related as [`WORKBOOK_REL`] through `c:externalData`),
//! with the values cached in the part (`c:strRef`/`c:numRef` with their caches), so Word draws
//! the chart from the part and can edit its data in the workbook. Colours set in the model are
//! solid fills (`c:spPr`, and `c:dPt` per pie or doughnut slice); others are the theme's.
//! [`chart_items`] draws a chart through the same code that draws chart parts read from files.
//! [`spec_of`] turns a chart part back into the model only when writing that model again gives
//! the same markup (as now, or as WordCraft wrote it before charts had workbooks: literals in
//! the part, `c:strLit`/`c:numLit`), so a chart with anything the model leaves out stays as it
//! was read. [`with_workbook`] then takes the values of the chart's workbook when they differ
//! from the part's caches (a workbook changed by a program that didn't update the chart).

use wordcraft_doc::chart::{ChartSeries, ChartSpec, ChartType, LegendPos, MAX_POINTS, MAX_SERIES};
use wordcraft_doc::graphic::GraphicItem;
use wordcraft_doc::props::Rgb;

use crate::xml::{self, El, MAX_DEPTH, Node, W};

const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// Content type of a chart part.
pub(crate) const CHART_CT: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
/// `a:graphicData` URI of a chart.
pub(crate) const CHART_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// Axis ids (any pair of distinct numbers will do; Word keeps them).
const CAT_AX: &str = "500000001";
const VAL_AX: &str = "500000002";
/// The chart part's relationship to its workbook.
pub(crate) const WORKBOOK_REL: &str = "rId1";

/// Where a chart part keeps its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Data<'a> {
    /// Literals in the part (WordCraft's charts before they had workbooks).
    Literal,
    /// Cells of the workbook the relationship with this id names, cached in the part.
    Workbook(&'a str),
}

/// A chart part's markup and its workbook, ready to save.
pub(crate) struct ChartPart {
    pub xml: String,
    /// The `.xlsx` the part names through [`WORKBOOK_REL`]; `None` when the chart has no cells
    /// to put in one (no series or no points), and the part holds literals.
    pub workbook: Option<Vec<u8>>,
    /// Whether the chart limits left series or points of the model out.
    pub cut: bool,
}

/// The chart part for `spec`: a complete XML document, written as [`ChartSpec::sanitize`] leaves
/// it (a value that isn't finite is a gap), naming its workbook through [`WORKBOOK_REL`] when it
/// has cells.
pub fn chart_xml(spec: &ChartSpec) -> String {
    chart_part(spec).xml
}

/// The chart part for `spec`, its workbook, and whether the chart limits left series or points of
/// `spec` out of them.
pub(crate) fn chart_part(spec: &ChartSpec) -> ChartPart {
    let kept = bounded(spec);
    let points = spec.series.iter().map(|s| s.values.len()).max().unwrap_or(0).max(spec.categories.len());
    let cut = kept.series.len() < spec.series.len() || kept.points() < points;
    let data = data_of(&kept, WORKBOOK_REL);
    let workbook = matches!(data, Data::Workbook(_)).then(|| crate::chart_workbook::workbook(&kept));
    ChartPart { xml: write_chart(&kept, data), workbook, cut }
}

/// How `spec` keeps its data: in a workbook related as `rel`, unless it has no cells to keep.
fn data_of<'a>(spec: &ChartSpec, rel: &'a str) -> Data<'a> {
    if spec.series.is_empty() || spec.points() == 0 { Data::Literal } else { Data::Workbook(rel) }
}

fn write_chart(spec: &ChartSpec, data: Data) -> String {
    let mut w = W::new();
    w.open("c:chartSpace", &[("xmlns:c", NS_C), ("xmlns:a", NS_A), ("xmlns:r", NS_R)]);
    w.empty("c:roundedCorners", &[("val", "0")]);
    w.open("c:chart", &[]);
    if let Some(t) = &spec.title {
        w.open("c:title", &[]);
        w.open("c:tx", &[]);
        w.open("c:rich", &[]);
        w.empty("a:bodyPr", &[]);
        w.empty("a:lstStyle", &[]);
        w.open("a:p", &[]);
        w.open("a:r", &[]);
        w.leaf("a:t", &[], t);
        w.close("a:r");
        w.close("a:p");
        w.close("c:rich");
        w.close("c:tx");
        w.empty("c:overlay", &[("val", "0")]);
        w.close("c:title");
    }
    w.empty("c:autoTitleDeleted", &[("val", if spec.title.is_some() { "0" } else { "1" })]);
    w.open("c:plotArea", &[]);
    w.empty("c:layout", &[]);
    plot(&mut w, spec, data);
    w.close("c:plotArea");
    if let Some(pos) = spec.legend {
        w.open("c:legend", &[]);
        let p = match pos {
            LegendPos::Right => "r",
            LegendPos::Left => "l",
            LegendPos::Top => "t",
            LegendPos::Bottom => "b",
        };
        w.empty("c:legendPos", &[("val", p)]);
        w.empty("c:overlay", &[("val", "0")]);
        w.close("c:legend");
    }
    w.empty("c:plotVisOnly", &[("val", "1")]);
    w.empty("c:dispBlanksAs", &[("val", "gap")]);
    w.close("c:chart");
    // A white chart area without a border, in the document's own background colour.
    w.open("c:spPr", &[]);
    w.open("a:solidFill", &[]);
    w.empty("a:schemeClr", &[("val", "bg1")]);
    w.close("a:solidFill");
    w.open("a:ln", &[]);
    w.empty("a:noFill", &[]);
    w.close("a:ln");
    w.close("c:spPr");
    if let Data::Workbook(rel) = data {
        // Word updates the chart from the workbook when its data is edited, not when it opens.
        w.open("c:externalData", &[("r:id", rel)]);
        w.empty("c:autoUpdate", &[("val", "0")]);
        w.close("c:externalData");
    }
    w.close("c:chartSpace");
    w.s
}

/// `spec` held to the chart limits. A model deserialised as is (a `.json` document) never went
/// through [`ChartSpec::sanitize`], and every series repeats every category, so its size would
/// multiply (#3648). Only what the limits keep is copied before sanitizing.
fn bounded(spec: &ChartSpec) -> ChartSpec {
    ChartSpec {
        kind: spec.kind,
        categories: spec.categories.iter().take(MAX_POINTS).cloned().collect(),
        series: spec
            .series
            .iter()
            .take(MAX_SERIES)
            .map(|s| ChartSeries {
                name: s.name.clone(),
                values: s.values.iter().take(MAX_POINTS).copied().collect(),
                color: s.color,
                point_colors: s.point_colors.iter().take(MAX_POINTS).copied().collect(),
            })
            .collect(),
        title: spec.title.clone(),
        legend: spec.legend,
        data_labels: spec.data_labels,
    }
    .sanitized()
}

/// What `spec` draws as, `w` × `h` points, in the colours of `theme` (series take the accents in
/// turn). Empty when the chart has no series.
pub fn chart_items(spec: &ChartSpec, theme: &[Rgb], w: f32, h: f32) -> Vec<GraphicItem> {
    match xml::parse(chart_xml(spec).as_bytes()) {
        Ok(space) => crate::read::chart::chart_items(&space, theme, w, h),
        Err(_) => Vec::new(),
    }
}

/// The chart type element and the series in it, then the axes.
fn plot(w: &mut W, spec: &ChartSpec, data: Data) {
    let k = spec.kind;
    let el = match k {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => "c:barChart",
        ChartType::Line => "c:lineChart",
        ChartType::Area => "c:areaChart",
        ChartType::Pie => "c:pieChart",
        ChartType::Doughnut => "c:doughnutChart",
        ChartType::Scatter => "c:scatterChart",
    };
    let stacked = matches!(k, ChartType::ColumnStacked | ChartType::BarStacked);
    let horizontal = matches!(k, ChartType::Bar | ChartType::BarStacked);
    w.open(el, &[]);
    match k {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => {
            w.empty("c:barDir", &[("val", if horizontal { "bar" } else { "col" })]);
            w.empty("c:grouping", &[("val", if stacked { "stacked" } else { "clustered" })]);
        }
        ChartType::Line | ChartType::Area => w.empty("c:grouping", &[("val", "standard")]),
        ChartType::Scatter => w.empty("c:scatterStyle", &[("val", "lineMarker")]),
        ChartType::Pie | ChartType::Doughnut => {}
    }
    w.empty("c:varyColors", &[("val", if k.is_round() { "1" } else { "0" })]);
    // Pie and doughnut charts show the first series; the others are kept for other types.
    for (i, s) in spec.series.iter().enumerate() {
        series(w, spec, i, s, data);
    }
    if spec.data_labels {
        w.open("c:dLbls", &[]);
        for (name, on) in [
            ("c:showLegendKey", false),
            ("c:showVal", true),
            ("c:showCatName", false),
            ("c:showSerName", false),
            ("c:showPercent", false),
            ("c:showBubbleSize", false),
        ] {
            w.empty(name, &[("val", if on { "1" } else { "0" })]);
        }
        w.close("c:dLbls");
    }
    match k {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => {
            w.empty("c:gapWidth", &[("val", "150")]);
            if stacked {
                w.empty("c:overlap", &[("val", "100")]);
            }
        }
        ChartType::Line => w.empty("c:marker", &[("val", "1")]),
        ChartType::Pie => w.empty("c:firstSliceAng", &[("val", "0")]),
        ChartType::Doughnut => {
            w.empty("c:firstSliceAng", &[("val", "0")]);
            w.empty("c:holeSize", &[("val", "50")]);
        }
        ChartType::Area | ChartType::Scatter => {}
    }
    if !k.is_round() {
        w.empty("c:axId", &[("val", CAT_AX)]);
        w.empty("c:axId", &[("val", VAL_AX)]);
    }
    w.close(el);
    match k {
        ChartType::Pie | ChartType::Doughnut => {}
        ChartType::Scatter => {
            value_axis(w, CAT_AX, VAL_AX, "b", false, "midCat");
            value_axis(w, VAL_AX, CAT_AX, "l", true, "midCat");
        }
        _ => {
            category_axis(w, if horizontal { "l" } else { "b" });
            value_axis(w, VAL_AX, CAT_AX, if horizontal { "b" } else { "l" }, true, "between");
        }
    }
}

/// One `c:ser` (ECMA-376 element order: idx, order, tx, spPr, marker / invertIfNegative, dPt,
/// cat/xVal, val/yVal, smooth).
fn series(w: &mut W, spec: &ChartSpec, i: usize, s: &ChartSeries, data: Data) {
    let k = spec.kind;
    let n = spec.points();
    // Column B onwards: column A holds the categories.
    let col = crate::chart_workbook::column(i + 1);
    let idx = i.to_string();
    w.open("c:ser", &[]);
    w.empty("c:idx", &[("val", &idx)]);
    w.empty("c:order", &[("val", &idx)]);
    if !s.name.is_empty() {
        w.open("c:tx", &[]);
        match data {
            Data::Literal => w.leaf("c:v", &[], &s.name),
            Data::Workbook(_) => {
                w.open("c:strRef", &[]);
                w.leaf("c:f", &[], &format!("{}!${col}$1", crate::chart_workbook::SHEET));
                str_points(w, "c:strCache", std::slice::from_ref(&s.name));
                w.close("c:strRef");
            }
        }
        w.close("c:tx");
    }
    let color = s.color.filter(|_| !k.is_round());
    match k {
        // Markers only: the series has no line; its colour is the markers'.
        ChartType::Scatter => {
            w.open("c:spPr", &[]);
            w.open("a:ln", &[("w", "19050")]);
            w.empty("a:noFill", &[]);
            w.close("a:ln");
            w.close("c:spPr");
            if let Some(c) = color {
                w.open("c:marker", &[]);
                w.open("c:spPr", &[]);
                solid_fill(w, c);
                w.open("a:ln", &[]);
                solid_fill(w, c);
                w.close("a:ln");
                w.close("c:spPr");
                w.close("c:marker");
            }
        }
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => {
            if let Some(c) = color {
                w.open("c:spPr", &[]);
                solid_fill(w, c);
                w.close("c:spPr");
            }
            w.empty("c:invertIfNegative", &[("val", "0")]);
        }
        ChartType::Line => {
            if let Some(c) = color {
                w.open("c:spPr", &[]);
                w.open("a:ln", &[]);
                solid_fill(w, c);
                w.close("a:ln");
                w.close("c:spPr");
            }
            w.open("c:marker", &[]);
            w.empty("c:symbol", &[("val", "none")]);
            w.close("c:marker");
        }
        ChartType::Area => {
            if let Some(c) = color {
                w.open("c:spPr", &[]);
                solid_fill(w, c);
                w.close("c:spPr");
            }
        }
        ChartType::Pie | ChartType::Doughnut => {
            for (p, c) in s.point_colors.iter().enumerate().take(n) {
                let Some(c) = c else { continue };
                w.open("c:dPt", &[]);
                w.empty("c:idx", &[("val", &p.to_string())]);
                w.empty("c:bubble3D", &[("val", "0")]);
                w.open("c:spPr", &[]);
                solid_fill(w, *c);
                w.close("c:spPr");
                w.close("c:dPt");
            }
        }
    }
    let sheet = crate::chart_workbook::SHEET;
    let last = n + 1;
    let cats = format!("{sheet}!$A$2:$A${last}");
    let vals = format!("{sheet}!${col}$2:${col}${last}");
    if k == ChartType::Scatter {
        w.open("c:xVal", &[]);
        match crate::chart_workbook::scatter_xs(spec) {
            Some(xs) => numbers(w, &xs, data, &cats),
            None => texts(w, &spec.categories, data, &cats),
        }
        w.close("c:xVal");
        w.open("c:yVal", &[]);
        numbers(w, &s.values, data, &vals);
        w.close("c:yVal");
    } else {
        w.open("c:cat", &[]);
        texts(w, &spec.categories, data, &cats);
        w.close("c:cat");
        w.open("c:val", &[]);
        numbers(w, &s.values, data, &vals);
        w.close("c:val");
    }
    if matches!(k, ChartType::Line | ChartType::Scatter) {
        w.empty("c:smooth", &[("val", "0")]);
    }
    w.close("c:ser");
}

fn solid_fill(w: &mut W, c: Rgb) {
    w.open("a:solidFill", &[]);
    w.empty("a:srgbClr", &[("val", &c.hex())]);
    w.close("a:solidFill");
}

/// Text points: literals, or a reference to cells `f` with their cache.
fn texts(w: &mut W, items: &[String], data: Data, f: &str) {
    match data {
        Data::Literal => str_points(w, "c:strLit", items),
        Data::Workbook(_) => {
            w.open("c:strRef", &[]);
            w.leaf("c:f", &[], f);
            str_points(w, "c:strCache", items);
            w.close("c:strRef");
        }
    }
}

/// Number points: literals, or a reference to cells `f` with their cache.
fn numbers(w: &mut W, values: &[Option<f64>], data: Data, f: &str) {
    match data {
        Data::Literal => num_points(w, "c:numLit", values),
        Data::Workbook(_) => {
            w.open("c:numRef", &[]);
            w.leaf("c:f", &[], f);
            num_points(w, "c:numCache", values);
            w.close("c:numRef");
        }
    }
}

fn str_points(w: &mut W, el: &str, items: &[String]) {
    w.open(el, &[]);
    w.empty("c:ptCount", &[("val", &items.len().to_string())]);
    for (i, s) in items.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        w.open("c:pt", &[("idx", &i.to_string())]);
        w.leaf("c:v", &[], s);
        w.close("c:pt");
    }
    w.close(el);
}

fn num_points(w: &mut W, el: &str, values: &[Option<f64>]) {
    w.open(el, &[]);
    w.leaf("c:formatCode", &[], "General");
    w.empty("c:ptCount", &[("val", &values.len().to_string())]);
    for (i, v) in values.iter().enumerate() {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            w.open("c:pt", &[("idx", &i.to_string())]);
            w.leaf("c:v", &[], &num(v));
            w.close("c:pt");
        }
    }
    w.close(el);
}

/// A value as the shortest text that reads back as the same number.
pub(crate) fn num(v: f64) -> String {
    if v == 0.0 { "0".to_string() } else { format!("{v}") }
}

fn category_axis(w: &mut W, pos: &str) {
    w.open("c:catAx", &[]);
    w.empty("c:axId", &[("val", CAT_AX)]);
    w.open("c:scaling", &[]);
    w.empty("c:orientation", &[("val", "minMax")]);
    w.close("c:scaling");
    w.empty("c:delete", &[("val", "0")]);
    w.empty("c:axPos", &[("val", pos)]);
    w.empty("c:majorTickMark", &[("val", "none")]);
    w.empty("c:minorTickMark", &[("val", "none")]);
    w.empty("c:tickLblPos", &[("val", "nextTo")]);
    w.empty("c:crossAx", &[("val", VAL_AX)]);
    w.empty("c:crosses", &[("val", "autoZero")]);
    w.empty("c:auto", &[("val", "1")]);
    w.empty("c:lblAlgn", &[("val", "ctr")]);
    w.empty("c:lblOffset", &[("val", "100")]);
    w.empty("c:noMultiLvlLbl", &[("val", "0")]);
    w.close("c:catAx");
}

/// A value axis: with gridlines and no axis line (`grid`), else with its line and no gridlines.
fn value_axis(w: &mut W, id: &str, cross: &str, pos: &str, grid: bool, between: &str) {
    w.open("c:valAx", &[]);
    w.empty("c:axId", &[("val", id)]);
    w.open("c:scaling", &[]);
    w.empty("c:orientation", &[("val", "minMax")]);
    w.close("c:scaling");
    w.empty("c:delete", &[("val", "0")]);
    w.empty("c:axPos", &[("val", pos)]);
    if grid {
        w.empty("c:majorGridlines", &[]);
    }
    w.empty("c:majorTickMark", &[("val", "none")]);
    w.empty("c:minorTickMark", &[("val", "none")]);
    w.empty("c:tickLblPos", &[("val", "nextTo")]);
    if grid {
        w.open("c:spPr", &[]);
        w.open("a:ln", &[]);
        w.empty("a:noFill", &[]);
        w.close("a:ln");
        w.close("c:spPr");
    }
    w.empty("c:crossAx", &[("val", cross)]);
    w.empty("c:crosses", &[("val", "autoZero")]);
    w.empty("c:crossBetween", &[("val", between)]);
    w.close("c:valAx");
}

/// The chart a chart part holds, when the part is exactly what WordCraft writes for it (so
/// editing and saving it loses nothing): with a workbook, or with literals as before charts had
/// workbooks. `None` for any other chart.
pub(crate) fn spec_of(space: &El) -> Option<ChartSpec> {
    let chart = space.child("c:chart")?;
    let plot = chart.child("c:plotArea")?;
    let ty = plot.els().find(|e| e.name.ends_with("Chart"))?;
    let val = |e: &El, n: &str| e.child(n).and_then(|c| c.attr("val")).map(str::to_string);
    let bar = |stacked_kind, clustered_kind| if val(ty, "c:grouping").as_deref() == Some("stacked") { stacked_kind } else { clustered_kind };
    let kind = match ty.name.as_str() {
        "c:barChart" if val(ty, "c:barDir").as_deref() == Some("bar") => bar(ChartType::BarStacked, ChartType::Bar),
        "c:barChart" => bar(ChartType::ColumnStacked, ChartType::Column),
        "c:lineChart" => ChartType::Line,
        "c:areaChart" => ChartType::Area,
        "c:pieChart" => ChartType::Pie,
        "c:doughnutChart" => ChartType::Doughnut,
        "c:scatterChart" => ChartType::Scatter,
        _ => return None,
    };
    let scatter = kind == ChartType::Scatter;
    let sers: Vec<&El> = ty.children("c:ser").take(wordcraft_doc::chart::MAX_SERIES + 1).collect();
    // More than the model holds can't be the same chart: don't build it to find out.
    let count = |s: &&El| s.find("c:ptCount").and_then(|c| c.attr("val")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let longest = sers.iter().map(count).max().unwrap_or(0);
    if sers.len() > wordcraft_doc::chart::MAX_SERIES
        || longest > wordcraft_doc::chart::MAX_POINTS
        || sers.len().saturating_mul(longest) > wordcraft_doc::chart::MAX_CELLS
    {
        return None;
    }
    let categories = sers.first().and_then(|s| s.child(if scatter { "c:xVal" } else { "c:cat" })).map(literal).unwrap_or_default();
    let n = categories.len();
    let series = sers
        .iter()
        .map(|s| ChartSeries {
            name: s.child("c:tx").and_then(|t| t.find("c:v")).map(|v| v.text()).unwrap_or_default(),
            values: s
                .child(if scatter { "c:yVal" } else { "c:val" })
                .map(literal)
                .unwrap_or_default()
                .iter()
                .map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect(),
            color: series_color(s, kind),
            point_colors: if kind.is_round() { point_colors(s, n) } else { Vec::new() },
        })
        .collect();
    let title = chart.child("c:title").and_then(|t| t.find("a:t")).map(|t| t.text());
    let legend = chart.child("c:legend").map(|l| match val(l, "c:legendPos").as_deref() {
        Some("l") => LegendPos::Left,
        Some("t") => LegendPos::Top,
        Some("b") => LegendPos::Bottom,
        _ => LegendPos::Right,
    });
    let data_labels = ty.child("c:dLbls").and_then(|d| d.child("c:showVal")).and_then(|v| v.attr("val")) == Some("1");
    let spec = ChartSpec { kind, categories, series, title, legend, data_labels }.sanitized();
    // Editable only when nothing would be lost: writing the model again gives the same part.
    let data = match space.child("c:externalData") {
        Some(x) => Data::Workbook(x.attr("r:id")?),
        None => Data::Literal,
    };
    let again = xml::parse(write_chart(&spec, data).as_bytes()).ok()?;
    same(space, &again, 0).then_some(spec)
}

/// The relationship id of the workbook a chart part names, if it names one.
pub(crate) fn workbook_rel(space: &El) -> Option<&str> {
    space.child("c:externalData").and_then(|x| x.attr("r:id"))
}

/// `spec` (as [`spec_of`] read it from a part with a workbook) with the values of the workbook
/// `xlsx` in the cells its series name, where they differ from the part's caches. Whether
/// anything changed; an unreadable workbook changes nothing.
pub(crate) fn with_workbook(spec: &mut ChartSpec, xlsx: &[u8]) -> bool {
    use crate::chart_workbook::Cell;
    if spec.series.is_empty() || spec.points() == 0 {
        return false;
    }
    let Some(cells) = crate::chart_workbook::read_cells(xlsx) else {
        log::warn!("docx: a chart's workbook can't be read; the chart keeps the values saved with it");
        return false;
    };
    let cell = |col: usize, row: usize| -> Option<&Cell> {
        let (c, r) = (u32::try_from(col).ok()?, u32::try_from(row).ok()?);
        cells.get(&(c.checked_add(1)?, r.checked_add(1)?))
    };
    let mut next = spec.clone();
    for (i, c) in next.categories.iter_mut().enumerate() {
        *c = cell(0, i + 1).map(Cell::text).unwrap_or_default();
    }
    for (j, s) in next.series.iter_mut().enumerate() {
        // A series without a name has no reference to its name cell.
        if !s.name.is_empty() {
            s.name = cell(j + 1, 0).map(Cell::text).unwrap_or_default();
        }
        for (i, v) in s.values.iter_mut().enumerate() {
            *v = cell(j + 1, i + 1).and_then(Cell::number);
        }
    }
    next.sanitize();
    if next == *spec {
        return false;
    }
    *spec = next;
    true
}

/// The `a:srgbClr` of the solid fill in `e`.
fn srgb(e: Option<&El>) -> Option<Rgb> {
    e?.child("a:solidFill")?.child("a:srgbClr")?.attr("val").and_then(Rgb::parse)
}

/// A series' own colour where WordCraft writes it for `kind`.
fn series_color(s: &El, kind: ChartType) -> Option<Rgb> {
    let sp = s.child("c:spPr");
    match kind {
        ChartType::Scatter => srgb(s.child("c:marker").and_then(|m| m.child("c:spPr"))),
        ChartType::Line => srgb(sp.and_then(|p| p.child("a:ln"))),
        ChartType::Pie | ChartType::Doughnut => None,
        _ => srgb(sp),
    }
}

/// The colours of a series' first `n` points (`c:dPt`), by index.
fn point_colors(s: &El, n: usize) -> Vec<Option<Rgb>> {
    let mut out: Vec<Option<Rgb>> = Vec::new();
    for d in s.children("c:dPt") {
        let Some(i) = d.child("c:idx").and_then(|e| e.attr("val")).and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < n) else { continue };
        if out.len() <= i {
            out.resize(i + 1, None);
        }
        if let Some(slot) = out.get_mut(i) {
            *slot = srgb(d.child("c:spPr"));
        }
    }
    out
}

/// The points of a `c:strLit` / `c:numLit`, or the cache of a `c:strRef` / `c:numRef`, as texts by
/// index, `ptCount` long.
fn literal(e: &El) -> Vec<String> {
    let Some(lit) = e.els().find_map(|c| match c.name.as_str() {
        "c:strLit" | "c:numLit" => Some(c),
        "c:strRef" => c.child("c:strCache"),
        "c:numRef" => c.child("c:numCache"),
        _ => None,
    }) else {
        return Vec::new();
    };
    let n = lit
        .child("c:ptCount")
        .and_then(|c| c.attr("val"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(wordcraft_doc::chart::MAX_POINTS + 1);
    let mut out = vec![String::new(); n];
    for p in lit.children("c:pt") {
        if let Some(slot) = p.attr("idx").and_then(|i| i.parse::<usize>().ok()).and_then(|i| out.get_mut(i)) {
            *slot = p.child("c:v").map(|v| v.text()).unwrap_or_default();
        }
    }
    out
}

/// Whether two elements are the same markup: names, attributes (in any order), child elements in
/// order and text (whitespace-only text between elements ignored).
fn same(a: &El, b: &El, depth: usize) -> bool {
    if depth > MAX_DEPTH || a.name != b.name || a.attrs.len() != b.attrs.len() {
        return false;
    }
    if !a.attrs.iter().all(|(k, v)| b.attr(k) == Some(v.as_str()) && b.attrs.iter().any(|(bk, _)| bk == k)) {
        return false;
    }
    let text = |e: &El| -> String {
        e.kids
            .iter()
            .filter_map(|n| match n {
                Node::Text(t) if !t.trim().is_empty() => Some(t.as_str()),
                _ => None,
            })
            .collect()
    };
    if text(a) != text(b) {
        return false;
    }
    let (mut x, mut y) = (a.els(), b.els());
    loop {
        match (x.next(), y.next()) {
            (None, None) => return true,
            (Some(p), Some(q)) if same(p, q, depth + 1) => {}
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::THEME_COLORS;

    fn parse(spec: &ChartSpec) -> El {
        xml::parse(chart_xml(spec).as_bytes()).unwrap()
    }

    /// Children of `e` by name, in order.
    fn names(e: &El) -> Vec<&str> {
        e.els().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn a_chart_past_the_limits_is_written_within_them() {
        // A model deserialised as is (a `.json` document) never went through `sanitize`, and every
        // series repeats every category: 300 series of 4,500 points wrote 2.7 million points (#3648).
        use wordcraft_doc::chart::MAX_CELLS;
        let spec = ChartSpec {
            kind: ChartType::Column,
            categories: (0..4500).map(|i| i.to_string()).collect(),
            series: (0..300).map(|i| ChartSeries::new(format!("S{i}"), vec![Some(1.0); 4500])).collect(),
            title: None,
            legend: None,
            data_labels: false,
        };
        let x = chart_xml(&spec);
        let series = x.matches("<c:ser>").count();
        let points = x.matches("<c:pt ").count();
        assert!((1..=MAX_SERIES).contains(&series), "{series} series");
        // Every category and value, and each series' name.
        assert!(points <= 2 * MAX_CELLS + MAX_SERIES, "{points} points");
        assert!(!x.contains(&format!("<c:pt idx=\"{MAX_POINTS}\"")), "past the point limit");
    }

    #[test]
    fn every_type_reads_back_as_itself() {
        for kind in ChartType::ALL {
            let mut spec = ChartSpec::sample(kind);
            spec.title = Some("Sales & <costs>".into());
            spec.data_labels = true;
            spec.legend = Some(LegendPos::Right);
            spec.series[0].values[1] = None;
            spec.categories[2] = String::new();
            let spec = spec.sanitized();
            assert_eq!(spec_of(&parse(&spec)).as_ref(), Some(&spec), "{kind:?}");
            assert!(!chart_items(&spec, &THEME_COLORS, 300.0, 200.0).is_empty(), "{kind:?} draws");
        }
        let plain = ChartSpec { legend: None, ..ChartSpec::sample(ChartType::Line) };
        assert_eq!(spec_of(&parse(&plain)), Some(plain));
    }

    #[test]
    fn colours_read_back_with_type_categories_and_values() {
        let (red, teal) = (Some(Rgb(0xC0, 0, 0)), Some(Rgb(0, 0x80, 0x80)));
        for kind in ChartType::ALL {
            let mut spec = ChartSpec::sample(kind);
            spec.title = Some("Coloured".into());
            if kind.is_round() {
                spec.series[0].point_colors = vec![red, None, teal];
            } else {
                spec.series[0].color = red;
                spec.series[1].color = teal;
            }
            let spec = spec.sanitized();
            let back = spec_of(&parse(&spec));
            assert_eq!(back.as_ref(), Some(&spec), "{kind:?}");
            // The drawing shows them: the reader takes the fills the writer wrote.
            let items = chart_items(&spec, &THEME_COLORS, 300.0, 200.0);
            let fills = format!("{items:?}");
            assert!(fills.contains("Rgb(192, 0, 0)"), "{kind:?} draws its colour: {fills}");
        }
        // A slice colour on a column chart is kept in the model, not in the part.
        let mut col = ChartSpec::sample(ChartType::Column);
        col.series[0].point_colors = vec![red];
        assert!(!chart_xml(&col).contains("c:dPt"));
    }

    #[test]
    fn a_chart_saved_with_literals_stays_editable() {
        // WordCraft's charts before workbooks: data as literals, no `c:externalData`.
        for kind in ChartType::ALL {
            let spec = ChartSpec::sample(kind);
            let old = write_chart(&spec, Data::Literal);
            assert!(!old.contains("externalData") && old.contains("c:numLit"));
            assert_eq!(spec_of(&xml::parse(old.as_bytes()).unwrap()).as_ref(), Some(&spec), "{kind:?}");
        }
    }

    #[test]
    fn a_chart_with_data_refers_to_its_workbook() {
        let spec = ChartSpec::sample(ChartType::Column);
        let part = chart_part(&spec);
        assert!(part.xml.contains(r#"<c:externalData r:id="rId1">"#));
        assert!(part.xml.contains("<c:f>Sheet1!$A$2:$A$5</c:f>"));
        assert!(part.xml.contains("<c:f>Sheet1!$C$1</c:f>"));
        assert!(part.xml.contains("<c:f>Sheet1!$D$2:$D$5</c:f>"));
        assert!(part.workbook.is_some());
        // Nothing to put in cells: literals and no workbook.
        let empty = ChartSpec { series: Vec::new(), ..ChartSpec::sample(ChartType::Column) };
        let part = chart_part(&empty);
        assert!(part.workbook.is_none() && !part.xml.contains("externalData"));
        assert!(spec_of(&xml::parse(part.xml.as_bytes()).unwrap()).is_some());
    }

    #[test]
    fn a_changed_workbook_gives_its_values() {
        let spec = ChartSpec::sample(ChartType::Line);
        let mut read = spec_of(&parse(&spec)).unwrap();
        // Its own workbook changes nothing.
        let part = chart_part(&spec);
        assert!(!with_workbook(&mut read, part.workbook.as_deref().unwrap()));
        assert_eq!(read, spec);
        // A workbook with other values (shared strings, as a spreadsheet program writes them).
        let book = test_workbook(&[("A2", "s0"), ("A3", "s2"), ("B1", "s1"), ("B2", "42"), ("B3", ""), ("C4", "7.5")], &["First", "Renamed", "Q2"]);
        assert!(with_workbook(&mut read, &book));
        assert_eq!(read.categories, ["First", "Q2", "", ""]);
        assert_eq!(read.series[0].name, "Renamed");
        assert_eq!(read.series[0].values, [Some(42.0), None, None, None]);
        assert_eq!(read.series[1].values, [None, None, Some(7.5), None]);
        assert_eq!(read.kind, ChartType::Line);
        // Junk is not a workbook: the caches stay.
        let mut again = spec.clone();
        assert!(!with_workbook(&mut again, b"PK junk"));
        assert_eq!(again, spec);
    }

    /// A workbook with `cells` (`s<i>`: shared string i; else a number, or nothing when empty).
    pub(crate) fn test_workbook(cells: &[(&str, &str)], shared: &[&str]) -> Vec<u8> {
        let ns = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;
        let rel = |id: &str, ty: &str, target: &str| {
            format!(r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}" Target="{target}"/>"#)
        };
        let rels =
            |body: String| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#);
        let mut sheet = format!("<worksheet {ns}><sheetData><row r=\"1\">");
        for (at, v) in cells {
            if let Some(i) = v.strip_prefix('s') {
                sheet += &format!(r#"<c r="{at}" t="s"><v>{i}</v></c>"#);
            } else if !v.is_empty() {
                sheet += &format!(r#"<c r="{at}"><v>{v}</v></c>"#);
            }
        }
        sheet += "</row></sheetData></worksheet>";
        let sst: String = shared.iter().map(|t| format!("<si><r><t>{t}</t></r><rPh><t>x</t></rPh></si>")).collect();
        let entries = vec![
            ("[Content_Types].xml".to_string(), b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>".to_vec()),
            ("_rels/.rels".to_string(), rels(rel("rId1", "officeDocument", "xl/workbook.xml")).into_bytes()),
            (
                "xl/workbook.xml".to_string(),
                format!(r#"<x:workbook xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><x:sheets><x:sheet name="Data" sheetId="1" r:id="rId7"/></x:sheets></x:workbook>"#).into_bytes(),
            ),
            ("xl/_rels/workbook.xml.rels".to_string(), rels(rel("rId7", "worksheet", "worksheets/sheet1.xml") + &rel("rId8", "sharedStrings", "sharedStrings.xml")).into_bytes()),
            ("xl/worksheets/sheet1.xml".to_string(), sheet.into_bytes()),
            ("xl/sharedStrings.xml".to_string(), format!("<sst {ns}>{sst}</sst>").into_bytes()),
        ];
        crate::package::zip_entries(&entries).unwrap()
    }

    #[test]
    fn a_chart_with_more_than_the_model_stays_read_only() {
        let spec = ChartSpec::sample(ChartType::Column);
        let x = chart_xml(&spec).replace("<c:roundedCorners val=\"0\"/>", "<c:roundedCorners val=\"0\"/><c:style val=\"2\"/>");
        assert_eq!(spec_of(&xml::parse(x.as_bytes()).unwrap()), None);
        let x = chart_xml(&spec).replace("<c:v>3.2</c:v>", "<c:v>3.20</c:v>");
        assert_eq!(spec_of(&xml::parse(x.as_bytes()).unwrap()), None);
    }

    #[test]
    fn elements_come_in_schema_order() {
        let mut spec = ChartSpec::sample(ChartType::ColumnStacked);
        spec.title = Some("T".into());
        spec.data_labels = true;
        let space = parse(&spec);
        assert_eq!(names(&space), ["c:roundedCorners", "c:chart", "c:spPr", "c:externalData"]);
        let chart = space.child("c:chart").unwrap();
        assert_eq!(names(chart), ["c:title", "c:autoTitleDeleted", "c:plotArea", "c:legend", "c:plotVisOnly", "c:dispBlanksAs"]);
        let plot = chart.child("c:plotArea").unwrap();
        assert_eq!(names(plot), ["c:layout", "c:barChart", "c:catAx", "c:valAx"]);
        let bar = plot.child("c:barChart").unwrap();
        assert_eq!(
            names(bar),
            ["c:barDir", "c:grouping", "c:varyColors", "c:ser", "c:ser", "c:ser", "c:dLbls", "c:gapWidth", "c:overlap", "c:axId", "c:axId"]
        );
        assert_eq!(names(bar.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:invertIfNegative", "c:cat", "c:val"]);
        let val_ax = plot.child("c:valAx").unwrap();
        assert_eq!(
            names(val_ax),
            [
                "c:axId",
                "c:scaling",
                "c:delete",
                "c:axPos",
                "c:majorGridlines",
                "c:majorTickMark",
                "c:minorTickMark",
                "c:tickLblPos",
                "c:spPr",
                "c:crossAx",
                "c:crosses",
                "c:crossBetween"
            ]
        );
        let line = parse(&ChartSpec { data_labels: true, ..ChartSpec::sample(ChartType::Line) });
        let lc = line.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:lineChart").unwrap();
        assert_eq!(names(lc), ["c:grouping", "c:varyColors", "c:ser", "c:ser", "c:ser", "c:dLbls", "c:marker", "c:axId", "c:axId"]);
        assert_eq!(names(lc.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:marker", "c:cat", "c:val", "c:smooth"]);
        let sc = parse(&ChartSpec::sample(ChartType::Scatter));
        let sc = sc.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:scatterChart").unwrap();
        assert_eq!(names(sc.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:spPr", "c:xVal", "c:yVal", "c:smooth"]);
        // With colours: the series' fill before what follows it, a slice's in its `c:dPt`.
        let mut col = ChartSpec::sample(ChartType::Column);
        col.series[0].color = Some(Rgb(1, 2, 3));
        let col = parse(&col);
        let bar = col.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:barChart").unwrap();
        assert_eq!(names(bar.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:spPr", "c:invertIfNegative", "c:cat", "c:val"]);
        let mut line = ChartSpec::sample(ChartType::Line);
        line.series[0].color = Some(Rgb(1, 2, 3));
        let line = parse(&line);
        let lc = line.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:lineChart").unwrap();
        assert_eq!(names(lc.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:spPr", "c:marker", "c:cat", "c:val", "c:smooth"]);
        let mut sc = ChartSpec::sample(ChartType::Scatter);
        sc.series[0].color = Some(Rgb(1, 2, 3));
        let sc = parse(&sc);
        let sc = sc.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:scatterChart").unwrap();
        assert_eq!(names(sc.child("c:ser").unwrap()), ["c:idx", "c:order", "c:tx", "c:spPr", "c:marker", "c:xVal", "c:yVal", "c:smooth"]);
        let mut pie = ChartSpec::sample(ChartType::Pie);
        pie.series[0].point_colors = vec![None, Some(Rgb(1, 2, 3))];
        let pie = parse(&pie);
        let pc = pie.child("c:chart").unwrap().child("c:plotArea").unwrap().child("c:pieChart").unwrap();
        let ser = pc.child("c:ser").unwrap();
        assert_eq!(names(ser), ["c:idx", "c:order", "c:tx", "c:dPt", "c:cat", "c:val"]);
        assert_eq!(names(ser.child("c:dPt").unwrap()), ["c:idx", "c:bubble3D", "c:spPr"]);
        let dn = parse(&ChartSpec::sample(ChartType::Doughnut));
        let dn = dn.child("c:chart").unwrap().child("c:plotArea").unwrap();
        assert_eq!(names(dn), ["c:layout", "c:doughnutChart"]);
        assert_eq!(names(dn.child("c:doughnutChart").unwrap()), ["c:varyColors", "c:ser", "c:firstSliceAng", "c:holeSize"]);
    }
}
