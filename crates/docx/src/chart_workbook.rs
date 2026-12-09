//! The workbook saved inside a chart part (`word/embeddings/*.xlsx`, named by the chart part's
//! `c:externalData`): one sheet with the chart's categories in column A from row 2, a column per
//! series from B with its name in row 1 and its values below. The chart's series refer to its
//! cells (`c:strRef` / `c:numRef`), so a program that edits chart data in a spreadsheet can
//! open it.
//!
//! [`workbook`] writes it; [`read_cells`] reads the cells of the first sheet of any workbook back,
//! as hostile input: sizes are capped, nothing is allocated from a cell reference, and anything
//! unreadable is `None` (the chart then keeps the values cached in its part).

use std::collections::HashMap;

use wordcraft_doc::chart::{ChartSpec, ChartType, MAX_POINTS, MAX_SERIES};

use crate::package::{Package, rel_is, zip_entries};
use crate::xml::{El, W};

/// The sheet the chart's formulas name.
pub(crate) const SHEET: &str = "Sheet1";
/// Content type of an embedded workbook part.
pub(crate) const XLSX_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const RT_OFFICE_DOCUMENT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const RT_WORKSHEET: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const RT_SHARED_STRINGS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings";

/// Largest workbook part read, bytes, and largest workbook in all.
const MAX_PART: u64 = 8 * 1024 * 1024;
const MAX_TOTAL: u64 = 16 * 1024 * 1024;
/// Most shared strings read.
const MAX_SHARED: usize = 200_000;
/// Most cells looked at in a sheet (any cell, used or not).
const MAX_SCAN: usize = 1_000_000;
/// Last column and row the chart can name: column A plus a column per series; a name row plus a
/// row per point.
const MAX_COL: u32 = MAX_SERIES as u32 + 1;
const MAX_ROW: u32 = MAX_POINTS as u32 + 1;

/// A cell's value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cell {
    Text(String),
    Number(f64),
}

impl Cell {
    /// The value as text (a number as the shortest text that reads back as it).
    pub(crate) fn text(&self) -> String {
        match self {
            Cell::Text(t) => t.clone(),
            Cell::Number(v) => crate::chart_spec::num(*v),
        }
    }

    /// The value as a number, if it is one (or text that reads as one).
    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Cell::Number(v) => Some(*v),
            Cell::Text(t) => t.trim().parse::<f64>().ok(),
        }
        .filter(|v| v.is_finite())
    }
}

/// The name of column `i` (0 = `A`, 26 = `AA`).
pub(crate) fn column(i: usize) -> String {
    let mut n = i + 1;
    let mut out = Vec::new();
    while n > 0 {
        let r = (n - 1) % 26;
        out.push(b'A' + r as u8);
        n = (n - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Category cells of `spec` as a scatter chart writes them: numbers when every label is one.
pub(crate) fn scatter_xs(spec: &ChartSpec) -> Option<Vec<Option<f64>>> {
    spec.categories.iter().map(|c| if c.is_empty() { Some(None) } else { c.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some) }).collect()
}

/// The `.xlsx` holding `spec`'s data (as [`ChartSpec::sanitize`] leaves it).
pub(crate) fn workbook(spec: &ChartSpec) -> Vec<u8> {
    let entries = vec![
        ("[Content_Types].xml".to_string(), content_types()),
        ("_rels/.rels".to_string(), rels(&[("rId1", RT_OFFICE_DOCUMENT, "xl/workbook.xml")])),
        ("xl/workbook.xml".to_string(), workbook_xml()),
        ("xl/_rels/workbook.xml.rels".to_string(), rels(&[("rId1", RT_WORKSHEET, "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml".to_string(), sheet_xml(spec)),
    ];
    zip_entries(&entries).unwrap_or_default()
}

fn content_types() -> Vec<u8> {
    let mut w = W::new();
    w.open("Types", &[("xmlns", "http://schemas.openxmlformats.org/package/2006/content-types")]);
    w.empty("Default", &[("Extension", "rels"), ("ContentType", "application/vnd.openxmlformats-package.relationships+xml")]);
    w.empty("Default", &[("Extension", "xml"), ("ContentType", "application/xml")]);
    w.empty(
        "Override",
        &[("PartName", "/xl/workbook.xml"), ("ContentType", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml")],
    );
    w.empty(
        "Override",
        &[("PartName", "/xl/worksheets/sheet1.xml"), ("ContentType", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml")],
    );
    w.close("Types");
    w.into_bytes()
}

fn rels(list: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut w = W::new();
    w.open("Relationships", &[("xmlns", NS_PKG_RELS)]);
    for (id, kind, target) in list {
        w.empty("Relationship", &[("Id", id), ("Type", kind), ("Target", target)]);
    }
    w.close("Relationships");
    w.into_bytes()
}

fn workbook_xml() -> Vec<u8> {
    let mut w = W::new();
    w.open("workbook", &[("xmlns", NS_MAIN), ("xmlns:r", NS_R)]);
    w.open("sheets", &[]);
    w.empty("sheet", &[("name", SHEET), ("sheetId", "1"), ("r:id", "rId1")]);
    w.close("sheets");
    w.close("workbook");
    w.into_bytes()
}

fn sheet_xml(spec: &ChartSpec) -> Vec<u8> {
    let xs = if spec.kind == ChartType::Scatter { scatter_xs(spec) } else { None };
    let mut w = W::new();
    w.open("worksheet", &[("xmlns", NS_MAIN)]);
    w.open("sheetData", &[]);
    for row in 0..=spec.points() {
        let r = (row + 1).to_string();
        w.open("row", &[("r", &r)]);
        // Column A: the category (row 1 is the corner, left empty).
        if let Some(i) = row.checked_sub(1) {
            let at = format!("A{r}");
            match xs.as_ref().map(|xs| xs.get(i).copied().flatten()) {
                Some(Some(x)) => number_cell(&mut w, &at, x),
                Some(None) => {}
                None => text_cell(&mut w, &at, spec.categories.get(i).map_or("", String::as_str)),
            }
        }
        for (j, s) in spec.series.iter().enumerate() {
            let at = format!("{}{r}", column(j + 1));
            match row.checked_sub(1) {
                None => text_cell(&mut w, &at, &s.name),
                Some(i) => {
                    if let Some(v) = s.values.get(i).copied().flatten().filter(|v| v.is_finite()) {
                        number_cell(&mut w, &at, v);
                    }
                }
            }
        }
        w.close("row");
    }
    w.close("sheetData");
    w.close("worksheet");
    w.into_bytes()
}

fn text_cell(w: &mut W, at: &str, t: &str) {
    if t.is_empty() {
        return;
    }
    w.open("c", &[("r", at), ("t", "inlineStr")]);
    w.open("is", &[]);
    w.leaf("t", &[("xml:space", "preserve")], t);
    w.close("is");
    w.close("c");
}

fn number_cell(w: &mut W, at: &str, v: f64) {
    w.open("c", &[("r", at)]);
    w.leaf("v", &[], &crate::chart_spec::num(v));
    w.close("c");
}

/// The cells of the first sheet of the workbook `bytes`, by (column, row), both from 1, within the
/// columns and rows a chart can name. `None` when it can't be read as a workbook.
pub(crate) fn read_cells(bytes: &[u8]) -> Option<HashMap<(u32, u32), Cell>> {
    let pkg = Package::open_limited(bytes, MAX_PART, MAX_TOTAL).ok()?;
    let book_path = pkg.rels("").by_type(RT_OFFICE_DOCUMENT).filter(|r| !r.external).map(|r| r.target.clone())?;
    let book = pkg.xml(&book_path).ok()??;
    let first = book.child_local("sheets")?.els().find(|e| e.local() == "sheet")?;
    let id = first.attrs.iter().find(|(k, _)| k == "r:id" || k.ends_with(":id")).map(|(_, v)| v.as_str())?;
    let book_rels = pkg.rels(&book_path);
    let sheet_path = book_rels.by_id(id).filter(|r| !r.external && rel_is(&r.kind, RT_WORKSHEET)).map(|r| r.target.clone())?;
    let shared = book_rels
        .list
        .iter()
        .find(|r| !r.external && rel_is(&r.kind, RT_SHARED_STRINGS))
        .and_then(|r| pkg.xml(&r.target).ok().flatten())
        .map(|sst| shared_strings(&sst))
        .unwrap_or_default();
    let sheet = pkg.xml(&sheet_path).ok()??;
    let data = sheet.child_local("sheetData")?;
    let mut out = HashMap::new();
    let mut scanned = 0usize;
    let mut row_no = 0u32;
    for row in data.els().filter(|e| e.local() == "row") {
        row_no = row.attr("r").and_then(|r| r.trim().parse::<u32>().ok()).unwrap_or(row_no.saturating_add(1));
        let mut col_no = 0u32;
        for c in row.els().filter(|e| e.local() == "c") {
            scanned += 1;
            if scanned > MAX_SCAN {
                return Some(out);
            }
            let (col, r) = match c.attr("r").and_then(cell_ref) {
                Some(at) => at,
                None => (col_no.saturating_add(1), row_no),
            };
            col_no = col;
            if col == 0 || col > MAX_COL || r == 0 || r > MAX_ROW {
                continue;
            }
            if let Some(v) = value(c, &shared) {
                out.insert((col, r), v);
            }
        }
        if row_no > MAX_ROW {
            break;
        }
    }
    Some(out)
}

/// `B12` as (2, 12); `None` for anything else (or past `u32`).
fn cell_ref(r: &str) -> Option<(u32, u32)> {
    let r = r.trim().trim_start_matches('$');
    let split = r.find(|c: char| !c.is_ascii_alphabetic())?;
    let (letters, digits) = r.split_at(split);
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let col = letters.bytes().try_fold(0u32, |n, b| n.checked_mul(26)?.checked_add(u32::from(b.to_ascii_uppercase() - b'A') + 1))?;
    let row = digits.trim_start_matches('$').parse::<u32>().ok()?;
    Some((col, row))
}

/// A cell's value: shared, inline or formula text, a number, a boolean as text; errors and empty
/// cells are none.
fn value(c: &El, shared: &[String]) -> Option<Cell> {
    let v = c.els().find(|e| e.local() == "v").map(|v| v.text());
    match c.attr("t").unwrap_or("n") {
        "s" => v.and_then(|i| i.trim().parse::<usize>().ok()).and_then(|i| shared.get(i)).map(|t| Cell::Text(t.clone())),
        "inlineStr" => c.els().find(|e| e.local() == "is").map(|is| Cell::Text(rich_text(is))),
        "str" => v.map(Cell::Text),
        "b" => v.map(|b| Cell::Text(if b.trim() == "1" { "TRUE".into() } else { "FALSE".into() })),
        "e" => None,
        _ => v.and_then(|t| t.trim().parse::<f64>().ok()).filter(|x| x.is_finite()).map(Cell::Number),
    }
}

/// The text of a shared string or inline string: its `t`, or its runs' `t`s (phonetic runs left out).
fn rich_text(si: &El) -> String {
    let mut s = String::new();
    for e in si.els() {
        match e.local() {
            "t" => s.push_str(&e.text()),
            "r" => {
                if let Some(t) = e.els().find(|t| t.local() == "t") {
                    s.push_str(&t.text());
                }
            }
            _ => {}
        }
    }
    s
}

fn shared_strings(sst: &El) -> Vec<String> {
    sst.els().filter(|e| e.local() == "si").take(MAX_SHARED).map(rich_text).collect()
}

/// Local-name lookups: a workbook may use any prefix for its namespace.
trait LocalChild {
    fn child_local(&self, name: &str) -> Option<&El>;
}

impl LocalChild for El {
    fn child_local(&self, name: &str) -> Option<&El> {
        self.els().find(|e| e.local() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::chart::ChartSeries;

    #[test]
    fn columns_are_named_like_a_spreadsheet() {
        assert_eq!(column(0), "A");
        assert_eq!(column(25), "Z");
        assert_eq!(column(26), "AA");
        assert_eq!(column(255), "IV");
        assert_eq!(cell_ref("IV12"), Some((256, 12)));
        assert_eq!(cell_ref("$B$1"), Some((2, 1)));
        assert_eq!(cell_ref("ZZZZ1"), None);
        assert_eq!(cell_ref("12"), None);
        assert_eq!(cell_ref("A99999999999"), None);
    }

    #[test]
    fn a_workbook_reads_back_as_its_cells() {
        let mut spec = ChartSpec::sample(ChartType::Column);
        spec.series[1].values[2] = None;
        let cells = read_cells(&workbook(&spec)).unwrap();
        assert_eq!(cells.get(&(1, 2)), Some(&Cell::Text("Q1".into())));
        assert_eq!(cells.get(&(2, 1)), Some(&Cell::Text("Series 1".into())));
        assert_eq!(cells.get(&(2, 2)), Some(&Cell::Number(3.2)));
        assert_eq!(cells.get(&(3, 4)), None);
        assert_eq!(cells.get(&(4, 5)), Some(&Cell::Number(3.8)));
        let scatter = ChartSpec::sample(ChartType::Scatter);
        let cells = read_cells(&workbook(&scatter)).unwrap();
        assert_eq!(cells.get(&(1, 3)), Some(&Cell::Number(2.0)));
        let none = ChartSpec { series: vec![ChartSeries::new("", vec![])], ..ChartSpec::default() };
        assert!(read_cells(&workbook(&none)).unwrap().is_empty());
    }

    #[test]
    fn junk_is_not_a_workbook() {
        assert_eq!(read_cells(b"not a zip"), None);
        assert_eq!(read_cells(&[]), None);
        let only_types = zip_entries(&[("[Content_Types].xml".into(), b"<Types/>".to_vec())]).unwrap();
        assert_eq!(read_cells(&only_types), None);
    }
}
